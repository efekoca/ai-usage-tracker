//! Limit history and plan advice. Every five-hour and weekly window the stored readings cover
//! becomes one record (how full it got, whether it filled, whether it was watched to its end),
//! and the plan advice is built only on those records and the ratios providers publish.

use crate::analytics::{counts_toward, of_account, window_minutes};
use crate::model::{LimitSnapshot, Provider};
use crate::plans::PlansFile;
use crate::pricing::{CostInput, PriceBook};
use crate::store::Store;
use rusqlite::Result;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const MIN_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
/// A window at or above this counts as full (providers report whole percentages).
pub const FULL_PCT: f64 = 99.5;
/// Readings whose reset times differ by at most this much name the same window (sources
/// round differently: 12:59:59 and 13:00:00).
const SAME_RESET_MS: i64 = 2 * MIN_MS;
/// Windows that never reached this are unused (Codex reports a moving reset time for them).
const USED_PCT: f64 = 1.0;
pub const ADVICE_DAYS: i64 = 28;

#[derive(Debug, Clone, Serialize)]
pub struct WindowRecord {
    /// Known only when a reading named the reset time.
    pub start_ms: Option<i64>,
    pub resets_at_ms: Option<i64>,
    /// When the window actually ended: its reset, or earlier when a newer window started
    /// before it (the provider reset it early). Known only with a reset time.
    pub end_ms: Option<i64>,
    pub first_ms: i64,
    pub last_ms: i64,
    /// Highest reading. When `complete` is false the window may have gone higher unseen.
    pub peak_pct: f64,
    pub peak_ms: i64,
    pub readings: u32,
    pub full: bool,
    pub full_at_ms: Option<i64>,
    /// How long it stayed full until its reset (until now while it runs).
    pub full_minutes: Option<i64>,
    /// When it was full, as (from, to) stretches.
    #[serde(skip)]
    pub full_spans: Vec<(i64, i64)>,
    /// Watched until (near) its end, so `peak_pct` is how full it got.
    pub complete: bool,
    pub in_progress: bool,
    /// Plan named by the readings (Codex), when any.
    pub plan: Option<String>,
    /// Every plan the readings name; a window read on two listed plans is no evidence for either.
    #[serde(skip)]
    pub plans: Vec<String>,
    /// This computer's logged use of the provider inside the window (see [`add_local_usage`]).
    pub local: LocalUsage,
}

/// Requests in this computer's logs inside a window. Use on other devices, the web or the
/// desktop chat also fills the limit but is not here.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LocalUsage {
    pub requests: u64,
    pub tokens: u64,
    /// API-equivalent cost of the priced requests.
    pub cost_usd: f64,
    pub unpriced_requests: u64,
}

/// What a whole window held in API-equivalent terms, from windows where the local logs
/// explain the reading: `local cost up to the peak reading ÷ peak × 100`, always an estimate.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Capacity {
    pub median_usd: f64,
    pub min_usd: f64,
    pub max_usd: f64,
    pub windows: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowSeries {
    pub provider: Provider,
    /// Codex account, when the archive holds more than one (see [`crate::analytics::LimitView`]).
    pub account: Option<String>,
    /// The provider's account in use; plan advice is built on its windows only.
    pub active: bool,
    /// Accounts are told apart: only `account`'s requests count toward its windows.
    #[serde(skip)]
    pub by_account: bool,
    pub limit_id: String,
    pub window: String,
    pub window_minutes: i64,
    /// Oldest first.
    pub windows: Vec<WindowRecord>,
    /// Filled by [`add_local_usage`].
    pub capacity: Option<Capacity>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LimitHistory {
    pub from_ms: i64,
    pub to_ms: i64,
    pub series: Vec<WindowSeries>,
    /// Days (UTC) in the advice period with at least one reading of the provider's account in
    /// use, the one the advice is built on.
    pub observed_days: BTreeMap<Provider, u32>,
    /// The same days for each of several accounts ([`account_advice`]).
    #[serde(skip)]
    pub account_days: HashMap<(Provider, String), u32>,
}

#[derive(Debug, Clone)]
pub struct Reading {
    pub ts_ms: i64,
    pub used: f64,
    pub resets_ms: Option<i64>,
    pub plan: Option<String>,
}

impl Reading {
    fn of(s: &LimitSnapshot) -> Option<Reading> {
        Some(Reading { ts_ms: s.ts_ms, used: s.used_pct?.clamp(0.0, 100.0), resets_ms: s.resets_at_ms(), plan: s.plan.clone() })
    }
}

/// How close to its end a window must have been read to know how full it got: the last tenth
/// of the window, at least 30 minutes.
fn tail_ms(dur_ms: i64) -> i64 {
    (dur_ms / 10).max(30 * MIN_MS)
}

/// The five-hour and weekly windows of the last `days` days (and the one running now).
pub fn limit_history(store: &Store, now_ms: i64, days: i64) -> Result<LimitHistory> {
    limit_history_with(store, now_ms, days, &crate::accounts::several(store)?)
}

/// [`limit_history`] for a caller that already knows which providers have several accounts.
pub fn limit_history_with(store: &Store, now_ms: i64, days: i64, several: &HashSet<Provider>) -> Result<LimitHistory> {
    let from_ms = now_ms - days * DAY_MS;
    // a weekly window that ends inside the range started up to a week before it
    let snaps = store.owned_limits_between(from_ms - 7 * DAY_MS, now_ms + 1)?;
    let mut groups: BTreeMap<(Provider, Option<String>, String, String), Vec<Reading>> = BTreeMap::new();
    let mut days_seen: HashMap<(Provider, Option<String>), BTreeSet<i64>> = HashMap::new();
    let mut newest: HashMap<Provider, (i64, Option<String>)> = HashMap::new();
    for (s, owner) in &snaps {
        if s.shown_after_reset() {
            continue;
        }
        let owner = owner.clone().filter(|_| several.contains(&s.provider));
        if owner.as_deref() == Some(crate::accounts::NAMELESS) {
            continue;
        }
        // days counted back from now, so the period holds exactly ADVICE_DAYS of them
        if s.ts_ms > now_ms - ADVICE_DAYS * DAY_MS {
            days_seen.entry((s.provider, owner.clone())).or_default().insert((now_ms - s.ts_ms).div_euclid(DAY_MS));
        }
        let n = newest.entry(s.provider).or_insert((s.ts_ms, owner.clone()));
        if s.ts_ms > n.0 {
            *n = (s.ts_ms, owner.clone());
        }
        if s.window != "five_hour" && s.window != "seven_day" {
            continue;
        }
        if let Some(r) = Reading::of(s) {
            groups.entry((s.provider, owner, s.limit_id.clone(), s.window.clone())).or_default().push(r);
        }
    }
    let mut in_use: HashMap<Provider, Option<Option<String>>> = HashMap::new();
    for p in several {
        in_use.insert(*p, crate::accounts::in_use(store, *p, now_ms)?);
    }
    let current = |p: &Provider| match in_use.get(p) {
        Some(o) => o.clone(),
        None => newest.get(p).map(|n| n.1.clone()),
    };
    let series = groups
        .into_iter()
        .filter_map(|((provider, account, limit_id, window), readings)| {
            let minutes = window_minutes(&window)?;
            let windows: Vec<WindowRecord> = build_windows(&readings, minutes * MIN_MS, now_ms)
                .into_iter()
                .filter(|w| w.resets_at_ms.unwrap_or(w.last_ms) >= from_ms)
                .collect();
            let active = current(&provider).is_none_or(|a| a == account);
            let by_account = several.contains(&provider);
            (!windows.is_empty()).then_some(WindowSeries { provider, account, active, by_account, limit_id, window, window_minutes: minutes, windows, capacity: None })
        })
        .collect();
    let observed_days = days_seen.iter().filter(|((p, a), _)| current(p).is_none_or(|c| c == *a)).map(|((p, _), d)| (*p, d.len() as u32)).collect();
    let account_days = days_seen.iter().filter_map(|((p, a), d)| Some(((*p, a.clone()?), d.len() as u32))).collect();
    Ok(LimitHistory { from_ms, to_ms: now_ms, series, observed_days, account_days })
}

/// Splits one limit's readings into windows.
/// 1. Readings that name a reset time are grouped by it.
/// 2. Readings without one (Claude desktop's history) join the known window covering them.
/// 3. The rest are split where the value drops (a reset happened in between) or a window's
///    length has passed; their reset time stays unknown.
///
/// A window ends at its reset, or earlier when a newer window (a later reset) began or was read
/// before it: the provider then reset it early (Codex does this).
pub fn build_windows(readings: &[Reading], dur_ms: i64, now_ms: i64) -> Vec<WindowRecord> {
    struct Known<'a> {
        reset: i64,
        last_reset: i64,
        items: Vec<&'a Reading>,
    }
    let mut named: Vec<&Reading> = readings.iter().filter(|r| r.resets_ms.is_some()).collect();
    named.sort_by_key(|r| (r.resets_ms, r.ts_ms));
    let mut known: Vec<Known> = Vec::new();
    for r in named {
        let reset = r.resets_ms.unwrap_or_default();
        match known.last_mut() {
            Some(k) if reset - k.last_reset <= SAME_RESET_MS => {
                k.last_reset = reset;
                k.reset = k.reset.max(reset);
                k.items.push(r);
            }
            _ => known.push(Known { reset, last_reset: reset, items: vec![r] }),
        }
    }
    // a later window cuts an earlier one short at its first reading, or where it began (its reset
    // less its length) when that is after the earlier one's own readings: a reset moved later by
    // hours is the same window. An unused one is dropped below, so it cuts nothing.
    fn ends_of(known: &[Known], used: &[bool], dur_ms: i64) -> Vec<i64> {
        (0..known.len())
            .map(|i| {
                let own_last = known[i].items.iter().map(|r| r.ts_ms).max().unwrap_or(i64::MIN);
                let later = || known[i + 1..].iter().zip(&used[i + 1..]).filter(|(_, u)| **u).map(|(k, _)| k);
                let read = later().filter_map(|k| k.items.iter().map(|r| r.ts_ms).min());
                let began = later().map(|k| k.reset - dur_ms).filter(|&b| b >= own_last);
                let next = read.chain(began).min();
                // a reading that contradicts the reset times cannot end a window before it starts
                next.map_or(known[i].reset, |n| n.min(known[i].reset)).max(known[i].reset - dur_ms)
            })
            .collect()
    }
    let used_of = |known: &[Known]| -> Vec<bool> { known.iter().map(|k| k.items.iter().any(|r| r.used >= USED_PCT)).collect() };
    let named_used = used_of(&known);
    let ends = ends_of(&known, &named_used, dur_ms);
    let mut loose: Vec<&Reading> = Vec::new();
    let mut unnamed: Vec<&Reading> = readings.iter().filter(|r| r.resets_ms.is_none()).collect();
    unnamed.sort_by_key(|r| r.ts_ms);
    for r in unnamed {
        // use within a window only grows: a reading below what a window read before it is a later window's
        let fits = |k: &Known, end: i64| {
            r.ts_ms >= k.reset - dur_ms && r.ts_ms < end && k.items.iter().filter(|x| x.ts_ms <= r.ts_ms).max_by_key(|x| x.ts_ms).is_none_or(|x| r.used >= x.used - 0.5)
        };
        match known.iter_mut().zip(&ends).find(|(k, end)| fits(k, **end)).map(|(k, _)| k) {
            Some(k) => k.items.push(r),
            None => loose.push(r),
        }
    }
    // a window first used by a reading without a reset now cuts the one before it short too
    let used = used_of(&known);
    let ends = if used == named_used { ends } else { ends_of(&known, &used, dur_ms) };
    loose.sort_by_key(|r| r.ts_ms);
    let mut segments: Vec<Vec<&Reading>> = Vec::new();
    for r in loose {
        let split = match segments.last() {
            Some(seg) => {
                let (first, last) = (seg[0], seg[seg.len() - 1]);
                r.used < last.used - 0.5 || r.ts_ms - first.ts_ms >= dur_ms
            }
            None => true,
        };
        if split {
            segments.push(vec![r]);
        } else if let Some(seg) = segments.last_mut() {
            seg.push(r);
        }
    }

    // a window that began before an earlier one was last read starts where that one ended, so no
    // time belongs to both
    let mut ended = i64::MIN;
    let mut out: Vec<WindowRecord> = Vec::with_capacity(known.len());
    for (k, end) in known.iter().zip(&ends) {
        let w = record(&k.items, Some((k.reset, (k.reset - dur_ms).max(ended).min(*end), *end)), dur_ms, now_ms, None);
        // an unused window is dropped below, so it bounds nothing: the use after it belongs to the next
        if w.peak_pct >= USED_PCT {
            ended = ended.max(*end);
        }
        out.push(w);
    }
    // the first reading after a segment (of any window) bounds when that segment's window reset
    let mut all_ts: Vec<i64> = readings.iter().map(|r| r.ts_ms).collect();
    all_ts.sort_unstable();
    for seg in &segments {
        let last = seg[seg.len() - 1].ts_ms;
        let next = all_ts.get(all_ts.partition_point(|&t| t <= last)).copied();
        out.push(record(seg, None, dur_ms, now_ms, next));
    }
    out.retain(|w| w.peak_pct >= USED_PCT);
    out.sort_by_key(|w| (w.resets_at_ms.unwrap_or(w.last_ms), w.first_ms));
    out
}

/// `reset`: (the named reset time, when the window began, when it actually ended).
fn record(items: &[&Reading], reset: Option<(i64, i64, i64)>, dur_ms: i64, now_ms: i64, next_first: Option<i64>) -> WindowRecord {
    let first = items.iter().map(|r| r.ts_ms).min().unwrap_or(now_ms);
    // a status line can show a window's last values again after it reset, stamped with the time
    // they were shown: such a reading did not watch the window to its end
    let watched = items.iter().map(|r| r.ts_ms).filter(|&t| reset.is_none_or(|(_, _, end)| t <= end + SAME_RESET_MS)).max();
    let last = watched.unwrap_or(first);
    let peak = items.iter().map(|r| r.used).fold(0.0, f64::max);
    let peak_ms = items.iter().filter(|r| r.used >= peak).map(|r| r.ts_ms).min().unwrap_or(first);
    let full_at = items.iter().filter(|r| r.used >= FULL_PCT).map(|r| r.ts_ms).min();
    let mut reads: Vec<(i64, f64)> = items.iter().map(|r| (r.ts_ms, r.used)).collect();
    reads.sort_by_key(|r| r.0);
    let in_progress = match reset {
        Some((_, _, end)) => end > now_ms,
        None => next_first.is_none() && now_ms - first < dur_ms,
    };
    let tail = tail_ms(dur_ms);
    let complete = full_at.is_some()
        || match reset {
            Some((_, _, end)) => !in_progress && watched.is_some_and(|l| l >= end - tail),
            // the reset fell between this window's last reading and the next reading
            None => next_first.is_some_and(|n| n - last <= tail),
        };
    let mut plans: HashMap<&str, u32> = HashMap::new();
    for r in items {
        if let Some(p) = &r.plan {
            *plans.entry(p.as_str()).or_default() += 1;
        }
    }
    let plan = plans.iter().max_by_key(|(p, n)| (**n, std::cmp::Reverse(**p))).map(|(p, _)| (*p).to_owned());
    let mut named: Vec<String> = plans.into_keys().map(str::to_owned).collect();
    named.sort();
    let full_spans = match (full_at, reset) {
        (Some(_), Some((_, _, end))) => full_spans(&reads, end.min(now_ms)),
        _ => Vec::new(),
    };
    WindowRecord {
        start_ms: reset.map(|(_, start, _)| start),
        resets_at_ms: reset.map(|(r, _, _)| r),
        end_ms: reset.map(|(_, _, end)| end),
        first_ms: first,
        last_ms: last,
        peak_pct: peak,
        peak_ms,
        readings: items.len() as u32,
        full: full_at.is_some(),
        full_at_ms: full_at,
        full_minutes: (full_at.is_some() && reset.is_some()).then_some(full_spans.iter().map(|(a, b)| b - a).sum::<i64>() / MIN_MS),
        full_spans,
        complete,
        in_progress,
        plan,
        plans: named,
        local: LocalUsage::default(),
    }
}

/// How long a window's readings (oldest first) stayed full until `end`: a reset the provider
/// granted inside the window ends a full stretch, and use may fill the window again after it.
fn full_spans(reads: &[(i64, f64)], end: i64) -> Vec<(i64, i64)> {
    let mut resets = crate::insights::restarts(reads).into_iter().peekable();
    let (mut spans, mut since) = (Vec::new(), None);
    for (i, &(ts, used)) in reads.iter().enumerate() {
        if used >= FULL_PCT {
            since.get_or_insert(ts);
        }
        if resets.next_if_eq(&i).is_some()
            && let Some(f) = since.take()
        {
            spans.push((f, ts.min(end).max(f)));
        }
    }
    spans.extend(since.map(|f| (f, end.max(f))));
    spans
}

/// How long the stretches cover together.
fn union_ms(mut spans: Vec<(i64, i64)>) -> i64 {
    spans.sort_unstable();
    let (mut total, mut run): (i64, Option<(i64, i64)>) = (0, None);
    for (a, b) in spans {
        match &mut run {
            Some((_, end)) if a <= *end => *end = (*end).max(b),
            _ => {
                total += run.map_or(0, |(s, e)| e - s);
                run = Some((a, b));
            }
        }
    }
    total + run.map_or(0, |(s, e)| e - s)
}

/// Antigravity's pools run side by side: windows of two pools that share more than half a window
/// are one stretch of the plan's room. A window shares that much with at most one window of each
/// other pool, and one pool's windows follow one another, so they never join.
fn side_by_side<'a>(mut ws: Vec<(&'a str, &'a WindowRecord)>, dur_ms: i64) -> Vec<Vec<&'a WindowRecord>> {
    let span = |w: &WindowRecord| (w.start_ms.unwrap_or(w.first_ms), w.end_ms.unwrap_or(w.last_ms));
    ws.sort_by_key(|(_, w)| span(w));
    let mut groups: Vec<Vec<(&str, &WindowRecord)>> = Vec::new();
    for (pool, w) in ws {
        let (a, b) = span(w);
        let shared = |o: &WindowRecord| {
            let (c, d) = span(o);
            b.min(d) - a.max(c) > dur_ms / 2
        };
        match groups.iter_mut().find(|g| g.iter().all(|(p, _)| *p != pool) && g.iter().any(|(_, o)| shared(o))) {
            Some(g) => g.push((pool, w)),
            None => groups.push(vec![(pool, w)]),
        }
    }
    groups.into_iter().map(|g| g.into_iter().map(|(_, w)| w).collect()).collect()
}

/// A window's capacity is estimated only from readings this high: providers report whole
/// percentages, so a low peak would carry a large rounding error.
const CAPACITY_MIN_PEAK: f64 = 10.0;

/// A weekly window that ended a day or more before its reset, from when a window with a later
/// reset was read instead. While one account is known, this is how a second account shows: the
/// limit of an account the logs never name.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EarlyRestart {
    /// When the newer window was first read.
    pub at_ms: i64,
    /// When the older window would have reset.
    pub resets_at_ms: i64,
    pub peak_pct: f64,
}

/// The newest [`EarlyRestart`] of `provider` since `since_ms`, unless its accounts are told apart.
pub fn early_restart(h: &LimitHistory, provider: Provider, since_ms: i64) -> Option<EarlyRestart> {
    let mut found: Option<EarlyRestart> = None;
    for s in h.series.iter().filter(|s| s.provider == provider && s.window == "seven_day" && !s.by_account) {
        for (i, w) in s.windows.iter().enumerate() {
            let (Some(end), Some(reset)) = (w.end_ms, w.resets_at_ms) else { continue };
            let Some(next) = s.windows[i + 1..].iter().min_by_key(|n| n.first_ms) else { continue };
            // the window ends where the newer one began, which may be before it was first read
            let at = next.first_ms.max(end);
            // a reset moved by hours is the same account's window
            if reset - at >= DAY_MS && at >= since_ms && next.resets_at_ms.is_some_and(|r| r - reset >= DAY_MS) && found.as_ref().is_none_or(|f| at > f.at_ms) {
                found = Some(EarlyRestart { at_ms: at, resets_at_ms: reset, peak_pct: w.peak_pct });
            }
        }
    }
    found
}

/// Sums this computer's logged use of each window's provider inside the window (start to its
/// actual end, or first to last reading when the reset time is unknown), and estimates what a
/// whole window holds from the windows watched to their end.
pub fn add_local_usage(h: &mut LimitHistory, store: &Store, book: &PriceBook) -> Result<()> {
    let span = |w: &WindowRecord| (w.start_ms.unwrap_or(w.first_ms), w.end_ms.unwrap_or(w.last_ms + 1));
    let windows = || h.series.iter().flat_map(|s| s.windows.iter().map(span));
    let (Some(from), Some(to)) = (windows().map(|w| w.0).min(), windows().map(|w| w.1).max()) else { return Ok(()) };
    // one read for every series: reading the events is most of the work
    let all = store.events_between(from, to)?;
    for s in &mut h.series {
        let (Some(from), Some(to)) = (s.windows.iter().map(|w| span(w).0).min(), s.windows.iter().map(|w| span(w).1).max()) else { continue };
        let account = s.by_account.then_some(s.account.as_deref());
        let (lo, hi) = (all.partition_point(|e| e.ts_ms < from), all.partition_point(|e| e.ts_ms < to));
        let events: Vec<_> = all[lo..hi.max(lo)].iter().filter(|e| counts_toward(s.provider, &s.limit_id, &s.window, e) && of_account(e, account)).collect();
        // a request counts toward one window of a series at most, even where spans meet or overlap
        let mut spans: Vec<(i64, i64)> = s.windows.iter().map(span).collect();
        let mut order: Vec<usize> = (0..spans.len()).collect();
        order.sort_by_key(|&i| spans[i]);
        let mut covered = i64::MIN;
        for i in order {
            let end = spans[i].1;
            spans[i].0 = spans[i].0.max(covered);
            covered = covered.max(end);
        }
        // the peak reading is compared with the use up to that reading, not with later use
        let mut at_peak: Vec<LocalUsage> = Vec::new();
        for (w, &(a, b)) in s.windows.iter_mut().zip(&spans) {
            let lo = events.partition_point(|e| e.ts_ms < a);
            let hi = events.partition_point(|e| e.ts_ms < b).max(lo);
            let (mut u, mut p) = (LocalUsage::default(), LocalUsage::default());
            for e in &events[lo..hi] {
                let input = CostInput {
                    model: &e.model,
                    tokens: &e.tokens,
                    request_input: e.request_input,
                    web_search_requests: e.web_search,
                    speed: e.speed.as_deref(),
                    inference_geo: e.inference_geo.as_deref(),
                    ts_ms: Some(e.ts_ms),
                };
                let cost = book.cost(&input).map(|c| c.total());
                for x in std::iter::once(&mut u).chain((e.ts_ms <= w.peak_ms).then_some(&mut p)) {
                    x.requests += 1;
                    x.tokens += e.tokens.total();
                    match cost {
                        Some(c) => x.cost_usd += c,
                        None => x.unpriced_requests += 1,
                    }
                }
            }
            w.local = u;
            at_peak.push(p);
        }
        let mut per_window: Vec<f64> = s
            .windows
            .iter()
            .zip(&at_peak)
            .filter(|(w, _)| w.complete && !w.in_progress && w.start_ms.is_some() && w.peak_pct >= CAPACITY_MIN_PEAK)
            .filter(|(_, p)| p.cost_usd > 0.0 && p.unpriced_requests == 0)
            .map(|(w, p)| p.cost_usd / w.peak_pct.min(100.0) * 100.0)
            .collect();
        per_window.sort_by(f64::total_cmp);
        s.capacity = (!per_window.is_empty()).then(|| {
            let n = per_window.len();
            let median = if n % 2 == 1 { per_window[n / 2] } else { (per_window[n / 2 - 1] + per_window[n / 2]) / 2.0 };
            Capacity { median_usd: median, min_usd: per_window[0], max_usd: per_window[n - 1], windows: n as u32 }
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdviceKind {
    /// No plan chosen (and none detected).
    NoPlan,
    /// Team, enterprise, API or an unknown plan: nothing to compare.
    NotApplicable,
    /// Too few days of readings for any recommendation.
    Insufficient,
    /// Limits filled in the period; a larger plan exists.
    Upgrade,
    /// Limits filled, but this is already the largest personal plan.
    AtTop,
    /// The plan below would have covered every five-hour window with room to spare.
    Downgrade,
    /// No limit filled and the plan below would not clearly have been enough.
    Fits,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WindowStats {
    /// Windows that ended in the period or are running now.
    pub windows: u32,
    /// Ended windows watched until their end.
    pub complete: u32,
    pub full: u32,
    pub full_minutes: i64,
    /// Highest reading of the windows watched until their end.
    pub peak_complete: Option<f64>,
    /// Highest reading of any window, watched to its end or not.
    pub peak_seen: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanAdvice {
    pub provider: Provider,
    /// One of several accounts the advice is for; `None` for the provider's account in use.
    pub account: Option<String>,
    /// The plan was taken from the readings, not chosen (set by the caller).
    pub detected: bool,
    pub kind: AdviceKind,
    pub plan: Option<String>,
    pub suggested: Option<String>,
    /// Upgrade only: two or more weekly windows, or six five-hour windows, filled.
    pub strong: bool,
    pub days: i64,
    pub observed_days: u32,
    pub five_hour: WindowStats,
    pub weekly: WindowStats,
    /// Published per-session ratio between the current and the suggested plan (Claude only).
    pub session_ratio: Option<f64>,
    /// The highest five-hour reading scaled by that ratio: where it would have stood.
    pub projected_five_hour: Option<f64>,
    /// The highest weekly reading scaled by the same ratio. The weekly ratio is not published,
    /// so this holds only if the weekly allowance scales like the per-session one.
    pub projected_weekly_if_same_ratio: Option<f64>,
    /// The suggested plan has no five-hour limit at all (published: ChatGPT Pro).
    pub suggested_has_no_five_hour: bool,
    /// List-price difference per month (positive = the suggestion costs more).
    pub monthly_delta_usd: Option<f64>,
}

const MIN_DAYS: u32 = 7;
const DOWNGRADE_DAYS: u32 = 14;
const DOWNGRADE_WEEKLY: u32 = 2;
const DOWNGRADE_FIVE_HOUR: u32 = 5;
/// The plan below must have left at least this much room in every window.
const DOWNGRADE_MAX_PCT: f64 = 80.0;

fn stats(history: &LimitHistory, provider: Provider, pick: &dyn Fn(&WindowSeries) -> bool, window: &str, plan_filter: Option<&str>, plans: &PlansFile, since_ms: i64) -> WindowStats {
    // a name no listed plan has tells no more than a reading without one
    let other = |want: &str, had: &str| !crate::plans::fits(provider, want, had) && plans.plans(provider).iter().any(|d| crate::plans::fits(provider, &d.id, had));
    let mut all = WindowStats::default();
    let mut pools: Vec<(&str, &WindowRecord)> = Vec::new();
    let mut dur_ms = 0;
    // a Codex model's own pool fills beside the main one, which every request and the plan's room are about
    for series in history.series.iter().filter(|x| x.provider == provider && x.window == window && pick(x) && crate::analytics::logs_pool(provider, &x.limit_id)) {
        dur_ms = series.window_minutes * MIN_MS;
        for w in &series.windows {
            if w.resets_at_ms.unwrap_or(w.last_ms) < since_ms {
                continue;
            }
            // a window read on another plan, even in part, says nothing about this one
            if let Some(want) = plan_filter
                && w.plans.iter().any(|had| other(want, had))
            {
                continue;
            }
            if provider == Provider::Google {
                pools.push((&series.limit_id, w));
            } else {
                all.add(&[w]);
            }
        }
    }
    // two full pools in one week are not two full weeks
    for g in side_by_side(pools, dur_ms) {
        all.add(&g);
    }
    all
}

impl WindowStats {
    /// One window, or windows of side-by-side pools counted as one: full when any is, watched to
    /// its end only when all are.
    fn add(&mut self, g: &[&WindowRecord]) {
        let peak = g.iter().map(|w| w.peak_pct).fold(0.0, f64::max);
        self.windows += 1;
        self.peak_seen = max_of(self.peak_seen, Some(peak));
        if g.iter().any(|w| w.full) {
            self.full += 1;
            self.full_minutes += union_ms(g.iter().flat_map(|w| w.full_spans.iter().copied()).collect()) / MIN_MS;
        }
        if g.iter().all(|w| w.complete && !w.in_progress) {
            self.complete += 1;
            self.peak_complete = max_of(self.peak_complete, Some(peak));
        }
    }
}

fn max_of(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// Advice for the provider's account in use.
pub fn plan_advice(history: &LimitHistory, provider: Provider, plan_id: Option<&str>, plans: &PlansFile, now_ms: i64) -> PlanAdvice {
    let days = history.observed_days.get(&provider).copied().unwrap_or(0);
    advise(history, provider, &|s| s.active, days, plan_id, plans, now_ms)
}

/// Advice for one of several accounts, on its own windows and days.
pub fn account_advice(history: &LimitHistory, provider: Provider, account: &str, plan_id: Option<&str>, plans: &PlansFile, now_ms: i64) -> PlanAdvice {
    let days = history.account_days.get(&(provider, account.to_owned())).copied().unwrap_or(0);
    let mut a = advise(history, provider, &|s| s.account.as_deref() == Some(account), days, plan_id, plans, now_ms);
    a.account = Some(account.to_owned());
    a
}

fn advise(history: &LimitHistory, provider: Provider, pick: &dyn Fn(&WindowSeries) -> bool, observed_days: u32, plan_id: Option<&str>, plans: &PlansFile, now_ms: i64) -> PlanAdvice {
    let since = now_ms - ADVICE_DAYS * DAY_MS;
    let mut a = PlanAdvice {
        provider,
        account: None,
        detected: false,
        kind: AdviceKind::NoPlan,
        plan: plan_id.map(str::to_owned),
        suggested: None,
        strong: false,
        days: ADVICE_DAYS,
        observed_days,
        five_hour: stats(history, provider, pick, "five_hour", plan_id, plans, since),
        weekly: stats(history, provider, pick, "seven_day", plan_id, plans, since),
        session_ratio: None,
        projected_five_hour: None,
        projected_weekly_if_same_ratio: None,
        suggested_has_no_five_hour: false,
        monthly_delta_usd: None,
    };
    let Some(id) = plan_id else { return a };
    let Some(current) = plans.find(provider, id).filter(|p| p.ladder.is_some()) else {
        a.kind = AdviceKind::NotApplicable;
        return a;
    };
    let price_delta = |to: &crate::plans::PlanDef| match (current.monthly_usd, to.monthly_usd) {
        (Some(a), Some(b)) => Some(b - a),
        _ => None,
    };

    if a.observed_days < MIN_DAYS {
        a.kind = AdviceKind::Insufficient;
        return a;
    }
    if a.weekly.full >= 1 || a.five_hour.full >= 3 {
        a.strong = a.weekly.full >= 2 || a.five_hour.full >= 6;
        match plans.above(provider, current) {
            Some(up) => {
                a.kind = AdviceKind::Upgrade;
                a.suggested = Some(up.id.clone());
                a.monthly_delta_usd = price_delta(up);
                let five = |p: &crate::plans::PlanDef| p.windows.iter().any(|w| w == "five_hour");
                a.suggested_has_no_five_hour = five(current) && !five(up);
                a.session_ratio = match (current.session_multiple, up.session_multiple) {
                    (Some(c), Some(u)) if c > 0.0 => Some(u / c),
                    _ => None,
                };
            }
            None => a.kind = AdviceKind::AtTop,
        }
        return a;
    }
    a.kind = AdviceKind::Fits;
    let Some(down) = plans.below(provider, current) else { return a };
    let (Some(cur_x), Some(down_x)) = (current.session_multiple, down.session_multiple) else { return a };
    if down_x <= 0.0 {
        return a;
    }
    let ratio = cur_x / down_x;
    a.session_ratio = Some(ratio);
    a.projected_five_hour = a.five_hour.peak_complete.map(|p| p * ratio);
    a.projected_weekly_if_same_ratio = a.weekly.peak_complete.map(|p| p * ratio);
    let enough = a.observed_days >= DOWNGRADE_DAYS && a.weekly.complete >= DOWNGRADE_WEEKLY && a.five_hour.complete >= DOWNGRADE_FIVE_HOUR;
    // every window, including the ones not watched to their end, must fit
    let seen_fits = |s: &WindowStats| s.peak_seen.is_none_or(|p| p * ratio <= DOWNGRADE_MAX_PCT);
    let fits = a.projected_five_hour.is_some_and(|p| p <= DOWNGRADE_MAX_PCT)
        && a.projected_weekly_if_same_ratio.is_some_and(|p| p <= DOWNGRADE_MAX_PCT)
        && seen_fits(&a.five_hour)
        && seen_fits(&a.weekly);
    if enough && fits {
        a.kind = AdviceKind::Downgrade;
        a.suggested = Some(down.id.clone());
        a.monthly_delta_usd = price_delta(down);
    }
    a
}
