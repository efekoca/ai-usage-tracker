//! Codex and Claude accounts. Ids are kept only as digests ([`crate::model::account_digest`]).
//! Nothing is guessed: what no evidence ties to an account stays unknown once the archive shows
//! more than one, and the result is derived again from the stored evidence after every scan, so
//! new evidence corrects the past.
//!
//! **Codex** logs the account that started a thread, not the one that sent each request: a
//! desktop account switch or a resume carries a thread over to another account. Every account has
//! its own limit windows, though, and each request reports the window it counted toward, so
//! requests are grouped by window and windows are tied to accounts by evidence:
//! * a live read through `codex app-server` (Codex ≥ 0.163), which names the signed-in account;
//! * the account that started a thread, for the requests it sent right after starting, and while
//!   the thread stays in the same weekly window; not in a week two accounts share (a reset for
//!   everyone can line them up), where a switch changes no window, nor when the evidence puts that
//!   account on another window at the time (a switch before the thread's first request).
//!
//! A window no evidence names belongs to the only account seen, unless the windows show that
//! more than one account was in use; then it stays unknown.
//!
//! **Claude** limits belong to the plan's organisation (a personal plan has its own; a Team seat is
//! another one, even with the same login), and every Claude source names it, so a Claude account
//! is the organisation. Claude Code's logs name none and report no window, so a request is tied
//! to one by evidence, strongest first:
//! * its telemetry event, while the local telemetry receiver is on;
//! * the Claude desktop app's session list, for its Code-tab sessions (the desktop app runs them
//!   with its own sign-in, whatever Claude Code itself is signed in to);
//! * the sign-in of the Claude config folder its log lies in, when the app has only ever seen that
//!   folder signed in to one account (one folder per account, as with `CLAUDE_CONFIG_DIR`), and
//!   saw it without a break from the session's first request to this one. Claude Code keeps the
//!   sign-in it loaded until it next renews it, and logs nothing when a session starts, so after a
//!   change in the same folder no request of a session without telemetry is known for certain.
//!   A backup's folders come in under names of their own, so their sign-ins speak only for the
//!   sessions logged there.
//!
//! Readings: the app's own read names the sign-in it ran with, the desktop history its
//! organisation; any other reading joins the weekly window it shares with a named one.

use crate::analytics::window_minutes;
use crate::model::{Provider, Tool};
use crate::store::Store;
use rusqlite::{params, OptionalExtension, Result};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Readings of one window name reset times this far apart (seconds): Codex rounds differently
/// from one response to the next.
pub const SAME_WINDOW_S: i64 = 120;
/// A reading may describe the window as it was when its request started: a request still running
/// when its window was reset reports the old one.
const STALE_MS: i64 = 10 * 60_000;
/// Below this a window is unused, and Codex reports one starting at the moment of the reading.
const USED_PCT: f64 = 1.0;
/// One account's weekly use never falls inside a window, except by a reset the provider grants,
/// and a reading at most `STALE_MS` old explains a smaller fall.
const FALL_PCT: f64 = 10.0;
/// Faster than any account climbs (this archive's fastest was half of it): back at the earlier
/// level sooner than this after a fall, the readings are of two accounts.
const CLIMB_PCT_PER_H: f64 = 100.0;
/// The limit every Codex account has. Other limits (a model's own pool) run their own windows
/// beside it, so only this one's windows tell accounts apart.
pub const MAIN_LIMIT: &str = "codex";
/// Owner of a reading that names nothing to tell its account by: an unused window read with a
/// Codex that does not name the account. Left out wherever accounts are told apart.
pub const NAMELESS: &str = "?";

/// Starts the name a folder of another computer gets when its sign-in records are imported.
pub const IMPORTED_ROOT: &str = "import:";

/// Codex reports an unused window as one starting at the moment of the reading, so its end moves
/// with every reading until a request starts it.
fn unused(minutes: i64, reset_s: i64, used_pct: Option<f64>, ts_ms: i64) -> bool {
    used_pct.is_some_and(|u| u < USED_PCT) && reset_s.saturating_mul(1000) - ts_ms >= (minutes * 60 - SAME_WINDOW_S) * 1000
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Account {
    pub provider: Provider,
    /// Digest of the account id; `None` for requests no evidence ties to an account.
    pub id: Option<String>,
    pub first_ms: i64,
    pub last_ms: i64,
    pub requests: u64,
    /// The account in use ([`in_use`]).
    pub active: bool,
    /// The plan its newest reading names, as the provider names it (Claude: "pro", "max").
    pub read_plan: Option<String>,
}

/// Which rows of a provider are its requests and its readings.
fn rows_of(provider: Provider) -> (&'static str, &'static str) {
    match provider {
        Provider::Anthropic => ("tool = 'claude_code'", "provider = 'anthropic'"),
        Provider::OpenAI => ("tool = 'codex'", "provider = 'openai' AND tool = 'codex'"),
        Provider::Google => ("tool = 'antigravity'", "provider = 'google'"),
    }
}

/// The providers whose accounts are told apart, in the order the app lists providers.
pub const PROVIDERS: [Provider; 2] = [Provider::Anthropic, Provider::OpenAI];

/// Every provider's accounts: Claude, then Codex, each oldest first. A provider is
/// left out while its archive shows at most one account, so a single account changes nothing in the
/// app.
pub fn accounts(store: &Store) -> Result<Vec<Account>> {
    let mut out = Vec::new();
    for p in PROVIDERS {
        out.extend(provider_accounts(store, p)?);
    }
    Ok(out)
}

fn has_multiple_owners(named: usize, has_null: bool) -> bool {
    named > 0 && named + usize::from(has_null) >= 2
}

/// The providers with more than one account. Uses covering index scans and short-circuits once a
/// provider has proven multiple accounts, avoiding the full `accounts()` aggregation on every view.
pub fn several(store: &Store) -> Result<HashSet<Provider>> {
    let conn = store.conn();
    let mut out = HashSet::new();
    for provider in PROVIDERS {
        let (requests, readings) = rows_of(provider);
        let mut named: HashSet<String> = HashSet::new();
        let mut has_null = false;
        let mut st = conn.prepare_cached(&format!("SELECT DISTINCT owner FROM limit_snapshot WHERE {readings} AND owner IS NOT ?1"))?;
        for row in st.query_map([NAMELESS], |r| r.get::<_, Option<String>>(0))? {
            match row? {
                Some(id) => {
                    named.insert(id);
                }
                None => has_null = true,
            }
        }
        if has_multiple_owners(named.len(), has_null) {
            out.insert(provider);
            continue;
        }
        // Only check distinct candidate owners from the `(tool, owner)` covering index, and stop
        // at the first non-superseded row per unseen owner instead of scanning every event.
        let mut cand_st = conn.prepare_cached(&format!("SELECT DISTINCT owner FROM usage_event WHERE {requests}"))?;
        let candidates: Vec<Option<String>> = cand_st.query_map([], |r| r.get(0))?.collect::<Result<_>>()?;
        let mut exists_st = conn.prepare_cached(&format!(
            "SELECT EXISTS (SELECT 1 FROM usage_event u WHERE {requests} AND u.owner IS ?1 AND {})",
            crate::store::NOT_SUPERSEDED
        ))?;
        for owner in candidates {
            match &owner {
                Some(id) if named.contains(id) => continue,
                None if has_null => continue,
                _ => {}
            }
            if exists_st.query_row([&owner], |r| r.get::<_, bool>(0))? {
                match owner {
                    Some(id) => {
                        named.insert(id);
                    }
                    None => has_null = true,
                }
                if has_multiple_owners(named.len(), has_null) {
                    out.insert(provider);
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn provider_accounts(store: &Store, provider: Provider) -> Result<Vec<Account>> {
    let mut seen: BTreeMap<Option<String>, Account> = BTreeMap::new();
    let mut note = |id: Option<String>, ts: i64, last: i64, n: u64| {
        let a = seen.entry(id.clone()).or_insert(Account { provider, id, first_ms: ts, last_ms: last, requests: 0, active: false, read_plan: None });
        a.first_ms = a.first_ms.min(ts);
        a.last_ms = a.last_ms.max(last);
        a.requests += n;
    };
    let (requests, readings) = rows_of(provider);
    let conn = store.conn();
    let mut st = conn.prepare(&format!(
        "SELECT owner, MIN(ts_ms), MAX(ts_ms), COUNT(*) FROM usage_event u WHERE {requests} AND {} GROUP BY owner",
        crate::store::NOT_SUPERSEDED
    ))?;
    for row in st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)?)))? {
        let (id, first, last, n) = row?;
        note(id, first, last, n as u64);
    }
    let mut st = conn.prepare(&format!("SELECT owner, MIN(ts_ms), MAX(ts_ms) FROM limit_snapshot WHERE {readings} AND owner IS NOT ?1 GROUP BY owner"))?;
    for row in st.query_map([NAMELESS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
        let (id, first, last) = row?;
        note(id, first, last, 0);
    }
    let named = seen.keys().filter(|k| k.is_some()).count();
    if !has_multiple_owners(named, seen.contains_key(&None)) {
        return Ok(Vec::new());
    }
    // SQLite takes the bare `plan` from the row holding the newest reading; rows dated ahead of the clock are ignored
    let mut st = conn.prepare(&format!(
        "SELECT owner, plan, MAX(ts_ms) FROM limit_snapshot WHERE {readings} AND plan IS NOT NULL AND owner IS NOT NULL AND +ts_ms BETWEEN 0 AND ?1 GROUP BY owner"
    ))?;
    for row in st.query_map([crate::store::latest_accepted_ms()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, plan) = row?;
        if let Some(a) = seen.get_mut(&Some(id)) {
            a.read_plan = Some(plan);
        }
    }
    let active = in_use(store, provider, chrono::Utc::now().timestamp_millis())?;
    let mut out: Vec<Account> = seen.into_values().collect();
    for a in &mut out {
        a.active = active.as_ref() == Some(&a.id);
    }
    // named accounts by first use; requests no evidence names last
    out.sort_by_key(|a| (a.id.is_none(), a.first_ms));
    Ok(out)
}

/// Claude's own reads can pause for hours (a long read interval, failures, a throttled service);
/// a newer reading from elsewhere only takes over after this long.
pub(crate) const OWN_READ_LAG_MS: i64 = 24 * 3_600_000;

/// Readings within this span belong to one simultaneous multi-profile poll round so whichever
/// profile happened to finish last does not steal the active-account choice from the profile
/// actually being used.
const POLL_ROUND_MS: i64 = 60_000;

/// Lightweight summary of a provider's latest valid reading, shared between `limits_view` and
/// [`pick_in_use`] to avoid redundant full scans.
pub(crate) struct LatestReading {
    pub ts_ms: i64,
    pub owner: Option<String>,
    pub source: String,
    pub used_pct: Option<f64>,
}

/// All Claude accounts currently signed in to active local config folders that have at least one
/// recorded Anthropic limit snapshot.
fn active_claude_signins(store: &Store, now_ms: i64) -> Result<Vec<String>> {
    // each folder's latest look; an older sign-in no longer counts
    let signed_in: Vec<String> = store
        .conn()
        .prepare_cached(&format!(
            "SELECT DISTINCT s.account FROM signin_span s
             WHERE s.account IS NOT NULL AND s.to_ms BETWEEN ?1 AND ?2 AND s.root NOT LIKE '{IMPORTED_ROOT}%'
               AND s.from_ms = (SELECT max(from_ms) FROM signin_span t WHERE t.root = s.root)"
        ))?
        .query_map(params![now_ms - crate::store::SIGNIN_GAP_MS, now_ms], |r| r.get(0))?
        .collect::<Result<_>>()?;
    let mut out = Vec::new();
    let mut exists = store.conn().prepare_cached("SELECT EXISTS (SELECT 1 FROM limit_snapshot WHERE provider = 'anthropic' AND owner = ?1)")?;
    for account in signed_in {
        if exists.query_row([&account], |r| r.get::<_, bool>(0))? {
            out.push(account);
        }
    }
    Ok(out)
}

/// Same filter as [`rows_of`]'s second element, with unary `+` on `provider`/`tool` so SQLite
/// walks `limit_snapshot_ts` backwards for `ORDER BY ts_ms DESC LIMIT 1` instead of scanning a
/// provider index and temp-sorting every historical reading.
fn readings_for_ts_scan(provider: Provider) -> &'static str {
    match provider {
        Provider::Anthropic => "+provider = 'anthropic'",
        Provider::OpenAI => "+provider = 'openai' AND +tool = 'codex'",
        Provider::Google => "+provider = 'google'",
    }
}

/// Walks `usage_event_ts` backwards from `now_ms` and returns the owner of the newest owned,
/// non-superseded event matching one of `candidates`.
fn newest_event_owner(store: &Store, provider: Provider, now_ms: i64, candidates: &[Option<String>]) -> Result<Option<Option<String>>> {
    let tool = match provider {
        Provider::Anthropic => Tool::ClaudeCode.as_str(),
        Provider::OpenAI => Tool::Codex.as_str(),
        Provider::Google => return Ok(None),
    };
    let named: HashSet<&str> = candidates.iter().filter_map(|o| o.as_deref()).collect();
    if named.is_empty() {
        return Ok(None);
    }
    // `+tool` keeps SQLite on `usage_event_ts` descending, stopping at the very first matching row.
    let mut st = store.conn().prepare_cached(&format!(
        "SELECT u.owner FROM usage_event u
         WHERE +u.tool = ?1 AND u.owner IS NOT NULL AND u.ts_ms <= ?2 AND {}
         ORDER BY u.ts_ms DESC",
        crate::store::NOT_SUPERSEDED
    ))?;
    let mut rows = st.query(params![tool, now_ms])?;
    while let Some(row) = rows.next()? {
        let owner: String = row.get(0)?;
        if named.contains(owner.as_str()) {
            return Ok(Some(Some(owner)));
        }
    }
    Ok(None)
}

/// Newest non-poll live reading (`claude_statusline` or `codex_rollout`) belonging to one of `candidates`.
fn newest_live_reading_owner(store: &Store, provider: Provider, now_ms: i64, candidates: &[Option<String>]) -> Result<Option<Option<String>>> {
    let (readings, source) = match provider {
        Provider::Anthropic => (readings_for_ts_scan(provider), crate::capture::statusline::SOURCE),
        Provider::OpenAI => (readings_for_ts_scan(provider), "codex_rollout"),
        Provider::Google => return Ok(None),
    };
    let wanted: HashSet<Option<&str>> = candidates.iter().map(|o| o.as_deref()).collect();
    let mut st = store.conn().prepare_cached(&format!(
        "SELECT owner FROM limit_snapshot
         WHERE {readings} AND source = ?1 AND owner IS NOT ?2 AND ts_ms <= ?3
           AND NOT (resets_at IS NOT NULL AND resets_at * 1000 + ?4 < ts_ms)
         ORDER BY ts_ms DESC"
    ))?;
    let mut rows = st.query(params![source, NAMELESS, now_ms, crate::model::SHOWN_AFTER_RESET_MS])?;
    while let Some(row) = rows.next()? {
        let owner: Option<String> = row.get(0)?;
        if wanted.contains(&owner.as_deref()) {
            return Ok(Some(owner));
        }
    }
    Ok(None)
}

/// Lookback horizon for detecting which profile's quota rose most recently when a multi-profile
/// poll round has no per-event or live-reading signal.
const ACTIVITY_LOOKBACK_MS: i64 = 14 * 24 * 60 * 60 * 1000;

/// Most recent timestamp within [`ACTIVITY_LOOKBACK_MS`] where `(provider, owner)`'s `used_pct`
/// increased across its snapshots, plus its earliest snapshot timestamp for deterministic
/// default-first fallback.
fn usage_activity_rank(store: &Store, provider: Provider, owner: Option<&str>, now_ms: i64) -> Result<(i64, i64)> {
    let tool_filter = if provider == Provider::OpenAI { "AND +tool = 'codex'" } else { "" };
    let since = now_ms.saturating_sub(ACTIVITY_LOOKBACK_MS);
    let mut prev: HashMap<(String, String), (i64, f64)> = HashMap::new();
    let mut last_increase = i64::MIN;
    let mut scan = |rows: &mut rusqlite::Rows<'_>| -> Result<()> {
        while let Some(row) = rows.next()? {
            let key: (String, String) = (row.get(0)?, row.get(1)?);
            let ts: i64 = row.get(2)?;
            let pct: f64 = row.get(3)?;
            if let Some(&(newer_ts, newer_pct)) = prev.get(&key)
                && pct + 0.05 < newer_pct
            {
                last_increase = last_increase.max(newer_ts);
            }
            prev.insert(key, (ts, pct));
            // Rows arrive in descending `ts_ms` order; once every seen key's latest timestamp and
            // the current cursor are at or below `last_increase`, no older row can improve it.
            if last_increase != i64::MIN && ts <= last_increase && prev.values().all(|&(t, _)| t <= last_increase) {
                break;
            }
        }
        Ok(())
    };
    let first_seen: i64 = if let Some(o) = owner {
        let mut st = store.conn().prepare_cached(&format!(
            "SELECT limit_id, window, ts_ms, used_pct FROM limit_snapshot
             WHERE provider = ?1 AND owner = ?2 {tool_filter} AND used_pct IS NOT NULL AND ts_ms BETWEEN ?3 AND ?4
               AND NOT (resets_at IS NOT NULL AND resets_at * 1000 + ?5 < ts_ms)
             ORDER BY ts_ms DESC"
        ))?;
        let mut rows = st.query(params![provider.as_str(), o, since, now_ms, crate::model::SHOWN_AFTER_RESET_MS])?;
        scan(&mut rows)?;
        store
            .conn()
            .prepare_cached(&format!("SELECT COALESCE(MIN(ts_ms), 0) FROM limit_snapshot WHERE provider = ?1 AND owner = ?2 {tool_filter}"))?
            .query_row(params![provider.as_str(), o], |r| r.get(0))?
    } else {
        let mut st = store.conn().prepare_cached(&format!(
            "SELECT limit_id, window, ts_ms, used_pct FROM limit_snapshot
             WHERE provider = ?1 AND owner IS NULL {tool_filter} AND used_pct IS NOT NULL AND ts_ms BETWEEN ?2 AND ?3
               AND NOT (resets_at IS NOT NULL AND resets_at * 1000 + ?4 < ts_ms)
             ORDER BY ts_ms DESC"
        ))?;
        let mut rows = st.query(params![provider.as_str(), since, now_ms, crate::model::SHOWN_AFTER_RESET_MS])?;
        scan(&mut rows)?;
        store
            .conn()
            .prepare_cached(&format!("SELECT COALESCE(MIN(ts_ms), 0) FROM limit_snapshot WHERE provider = ?1 AND owner IS NULL {tool_filter}"))?
            .query_row([provider.as_str()], |r| r.get(0))?
    };
    Ok((last_increase, first_seen))
}

/// Tie-breaks simultaneous multi-profile poll readings: newest owned usage event, else newest
/// non-poll live reading, else most recently active / highest non-zero usage (default profile first,
/// with deterministic owner tie-break).
fn tie_break_round(store: &Store, provider: Provider, now_ms: i64, round: &[(Option<String>, f64)]) -> Result<Option<String>> {
    let candidates: Vec<Option<String>> = round.iter().map(|(o, _)| o.clone()).collect();
    if let Some(owner) = newest_event_owner(store, provider, now_ms, &candidates)? {
        return Ok(owner);
    }
    if let Some(owner) = newest_live_reading_owner(store, provider, now_ms, &candidates)? {
        return Ok(owner);
    }
    type RoundScore<'a> = (bool, i64, i64, std::cmp::Reverse<i64>, bool, std::cmp::Reverse<&'a str>);
    let mut best: Option<(RoundScore<'_>, Option<String>)> = None;
    for (owner, max_pct) in round {
        let (last_increase, first_seen) = usage_activity_rank(store, provider, owner.as_deref(), now_ms)?;
        let pct_key = (*max_pct * 100.0).round() as i64;
        let score: RoundScore<'_> = (
            *max_pct > 0.05,
            last_increase,
            pct_key,
            std::cmp::Reverse(first_seen),
            owner.is_some(),
            std::cmp::Reverse(owner.as_deref().unwrap_or("")),
        );
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, owner.clone()));
        }
    }
    Ok(best.map(|(_, o)| o).unwrap_or_else(|| round[0].0.clone()))
}

/// Shared implementation of [`in_use`] that optionally reuses already-loaded latest readings from
/// `limits_view_inner` while keeping the exact same selection rules everywhere.
pub(crate) fn pick_in_use(store: &Store, provider: Provider, now_ms: i64, latest_hint: Option<&[LatestReading]>) -> Result<Option<Option<String>>> {
    if provider == Provider::Anthropic {
        let signed_in = active_claude_signins(store, now_ms)?;
        if let [account] = signed_in.as_slice() {
            return Ok(Some(Some(account.clone())));
        }
        if signed_in.len() >= 2 {
            let candidates: Vec<Option<String>> = signed_in.into_iter().map(Some).collect();
            if let Some(owner) = newest_event_owner(store, provider, now_ms, &candidates)? {
                return Ok(Some(owner));
            }
            if let Some(owner) = newest_live_reading_owner(store, provider, now_ms, &candidates)? {
                return Ok(Some(owner));
            }
        }
    }

    let round: Vec<(Option<String>, f64)> = if let Some(hint) = latest_hint {
        let own_src = crate::capture::claude_usage::SOURCE;
        let any_top = hint.iter().filter(|r| r.ts_ms <= now_ms).map(|r| r.ts_ms).max();
        let Some(any_ts) = any_top else { return Ok(None) };
        let own_top = if provider == Provider::Anthropic {
            hint.iter().filter(|r| r.ts_ms <= now_ms && r.source == own_src).map(|r| r.ts_ms).max()
        } else {
            None
        };
        let (use_own, top_ts) = match own_top {
            Some(ts) if ts >= any_ts - OWN_READ_LAG_MS => (true, ts),
            _ => (false, any_ts),
        };
        let cutoff = top_ts - POLL_ROUND_MS;
        let mut by_owner: std::collections::BTreeMap<Option<String>, f64> = std::collections::BTreeMap::new();
        for r in hint.iter().filter(|r| r.ts_ms >= cutoff && r.ts_ms <= top_ts && (!use_own || r.source == own_src)) {
            let pct = r.used_pct.unwrap_or(0.0);
            by_owner.entry(r.owner.clone()).and_modify(|cur| *cur = cur.max(pct)).or_insert(pct);
        }
        by_owner.into_iter().collect()
    } else {
        let readings = readings_for_ts_scan(provider);
        let newest = |extra: &str| -> Result<Option<(i64, Option<String>)>> {
            store
                .conn()
                .prepare_cached(&format!(
                    "SELECT ts_ms, owner FROM limit_snapshot WHERE {readings} {extra} AND owner IS NOT ?1 AND ts_ms <= ?2 AND NOT (resets_at IS NOT NULL AND resets_at * 1000 + ?3 < ts_ms) ORDER BY ts_ms DESC LIMIT 1"
                ))?
                .query_row(params![NAMELESS, now_ms, crate::model::SHOWN_AFTER_RESET_MS], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        };
        let Some(any) = newest("")? else { return Ok(None) };
        let (extra, top_ts, top_owner) = if provider == Provider::Anthropic
            && let Some(own) = newest(&format!("AND source = '{}'", crate::capture::claude_usage::SOURCE))?
            && own.0 >= any.0 - OWN_READ_LAG_MS
        {
            (format!("AND source = '{}'", crate::capture::claude_usage::SOURCE), own.0, own.1)
        } else {
            (String::new(), any.0, any.1)
        };
        let cutoff = top_ts - POLL_ROUND_MS;
        let mut by_owner: std::collections::BTreeMap<Option<String>, f64> = std::collections::BTreeMap::new();
        let mut st = store.conn().prepare_cached(&format!(
            "SELECT owner, used_pct FROM limit_snapshot
             WHERE {readings} {extra} AND owner IS NOT ?1 AND ts_ms BETWEEN ?2 AND ?3
               AND NOT (resets_at IS NOT NULL AND resets_at * 1000 + ?4 < ts_ms)"
        ))?;
        let mut rows = st.query(params![NAMELESS, cutoff, top_ts, crate::model::SHOWN_AFTER_RESET_MS])?;
        while let Some(row) = rows.next()? {
            let owner: Option<String> = row.get(0)?;
            let pct: f64 = row.get::<_, Option<f64>>(1)?.unwrap_or(0.0);
            by_owner.entry(owner).and_modify(|cur| *cur = cur.max(pct)).or_insert(pct);
        }
        if by_owner.len() <= 1 {
            return Ok(Some(top_owner));
        }
        by_owner.into_iter().collect()
    };

    match round.as_slice() {
        [] => Ok(None),
        [(only, _)] => Ok(Some(only.clone())),
        _ => Ok(Some(tie_break_round(store, provider, now_ms, &round)?)),
    }
}

/// The account in use (`None` inside: an unknown account): the one whose reading is newest, with
/// multi-profile poll rounds broken by actual usage events / live readings rather than poll order.
/// For Claude, a single active local sign-in wins once it has readings; when multiple folders are
/// signed in at once, actual requests/status-line readings pick the active one before falling back
/// to the app's own read.
pub fn in_use(store: &Store, provider: Provider, now_ms: i64) -> Result<Option<Option<String>>> {
    pick_in_use(store, provider, now_ms, None)
}

struct Request {
    rowid: i64,
    ts_ms: i64,
    thread: String,
    mark: Option<i64>,
    creator: Option<String>,
    owner: Option<String>,
}

/// One reading: the rows a source stored for one moment and limit. `mark` is when the longest
/// window of the main limit resets and `began` when it started, `pct` how full it is, `short` when
/// its shorter window in use resets.
struct Reading {
    /// Each row and the owner stored for it.
    rows: Vec<(i64, Option<String>)>,
    ts_ms: i64,
    source: String,
    main: bool,
    mark: Option<i64>,
    began: Option<i64>,
    used: bool,
    pct: Option<f64>,
    short: Option<i64>,
    account: Option<String>,
    /// A status line showing a window after it reset: its figures are older than its time.
    replay: bool,
}

#[derive(Default)]
struct Window {
    first_ms: i64,
    last_ms: i64,
    began_ms: i64,
    /// Accounts named by live reads, and by thread creators.
    named: HashMap<String, u32>,
    vouched: HashMap<String, u32>,
    /// When each of them last showed up here.
    seen: HashMap<String, i64>,
}

impl Window {
    fn saw(&mut self, account: &str, ts_ms: i64) {
        let s = self.seen.entry(account.to_owned()).or_insert(ts_ms);
        *s = (*s).max(ts_ms);
    }
}

/// The one account the evidence names; `Err` when it names two, which only happens when two
/// accounts' windows reset at the same time (as a reset the provider grants to everyone can make
/// them).
fn sole(votes: &HashMap<String, u32>) -> std::result::Result<Option<String>, ()> {
    let mut ids = votes.keys();
    match (ids.next(), ids.next()) {
        (Some(_), Some(_)) => Err(()),
        (one, _) => Ok(one.cloned()),
    }
}

/// One account uses one window at a time and never returns to an earlier one: two windows each
/// read well after the other began belong to different accounts. `spans` are (first, last) reads.
fn overlap(mut spans: Vec<(i64, i64)>) -> bool {
    spans.sort_unstable();
    spans.iter().enumerate().any(|(i, &(first, last))| spans[i + 1..].iter().take_while(|(f, _)| last - f > STALE_MS).any(|&(_, l)| l - first > STALE_MS))
}

/// Reset times chained within the tolerance.
fn chain(mut marks: Vec<i64>) -> Vec<(i64, i64)> {
    marks.sort_unstable();
    marks.dedup();
    let mut bounds: Vec<(i64, i64)> = Vec::new();
    for m in marks {
        match bounds.last_mut() {
            Some((_, hi)) if m - *hi <= SAME_WINDOW_S => *hi = m,
            _ => bounds.push((m, m)),
        }
    }
    bounds
}

/// A reading of a window in use: when, how full, and when its shorter window resets.
type Read = (i64, Option<f64>, Option<i64>);

/// Whether one window's readings are of two accounts whose windows happen to reset together:
/// their shorter windows run side by side, or the use falls and climbs back faster than any
/// account uses it.
fn shared(reads: &mut [Read]) -> bool {
    reads.sort_unstable_by_key(|r| r.0);
    let shorts = chain(reads.iter().filter_map(|r| r.2).collect());
    let mut spans: Vec<(i64, i64)> = shorts.iter().map(|_| (i64::MAX, i64::MIN)).collect();
    for &(ts, _, short) in reads.iter() {
        if let Some(reset) = short {
            let i = shorts.partition_point(|(_, hi)| *hi < reset);
            spans[i] = (spans[i].0.min(ts), spans[i].1.max(ts));
        }
    }
    if overlap(spans) {
        return true;
    }
    let (mut high, mut low) = (f64::MIN, None::<(f64, i64)>);
    for &(ts, pct, _) in reads.iter() {
        let Some(u) = pct else { continue };
        match low {
            Some((l, at)) if u >= high - FALL_PCT => {
                let hours = ((ts - at) as f64 / 3.6e6).max(1e-6);
                if (u - l) / hours > CLIMB_PCT_PER_H {
                    return true;
                }
                low = None;
            }
            Some((l, _)) if u < l => low = Some((u, ts)),
            None if u < high - FALL_PCT => low = Some((u, ts)),
            _ => {}
        }
        high = high.max(u);
    }
    false
}

/// Ties every request and reading to its account (see the module notes).
pub fn resolve(store: &mut Store) -> Result<()> {
    resolve_codex(store)?;
    resolve_claude(store)?;
    merge_antigravity_profiles(store)
}

/// Versions 1.10 to 2.0 read Antigravity's limits once per K2/T3 Code profile and named each reading
/// after its folder, though every one was of the CLI's own sign-in. Keeps the first of each round
/// and drops the names.
pub fn merge_antigravity_profiles(store: &mut Store) -> Result<()> {
    apply_resolved(
        store,
        |conn| {
            conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM limit_snapshot WHERE provider = 'google' AND (account <> '' OR owner IS NOT NULL))",
                [],
                |r| r.get::<_, bool>(0),
            )
        },
        |found| found.then_some(()),
        |tx, ()| {
            tx.execute(
                "DELETE FROM limit_snapshot WHERE id IN (
                   SELECT s.id FROM limit_snapshot s
                   WHERE s.provider = 'google' AND s.account <> '' AND EXISTS (
                     SELECT 1 FROM limit_snapshot f
                     WHERE f.source = s.source AND f.limit_id = s.limit_id AND f.window = s.window
                       AND f.ts_ms > s.ts_ms - ?1 AND f.ts_ms <= s.ts_ms AND (f.ts_ms < s.ts_ms OR f.id < s.id)))",
                [POLL_ROUND_MS],
            )?;
            tx.execute("UPDATE OR REPLACE limit_snapshot SET account = '', owner = NULL WHERE provider = 'google' AND (account <> '' OR owner IS NOT NULL)", [])?;
            Ok(())
        },
    )
}

/// Ties every Codex request and reading to its account and stores the result where it changed.
pub fn resolve_codex(store: &mut Store) -> Result<()> {
    apply_resolved(
        store,
        |conn| Ok((load_codex_requests(conn)?, load_readings(conn, "provider = 'openai' AND tool = 'codex'", |limit, _| limit == MAIN_LIMIT, 0)?)),
        |(requests, readings)| compute_codex(&requests, &readings),
        |tx, (event_updates, limit_updates)| apply_row_updates(tx, &event_updates, &limit_updates),
    )
}

type RowUpdates = (Vec<(i64, Option<String>)>, Vec<(i64, Option<String>)>);

fn compute_codex(requests: &[Request], readings: &[Reading]) -> Option<RowUpdates> {
    // a window is known from readings of it in use, as reset times chained within the tolerance;
    // an unused reading and a request's own mark only join a known window
    let bounds = chain(readings.iter().filter(|r| r.used).filter_map(|r| r.mark).collect());
    let find = |mark: i64| {
        let i = bounds.partition_point(|(_, hi)| *hi + SAME_WINDOW_S < mark);
        bounds.get(i).is_some_and(|(lo, _)| mark >= lo - SAME_WINDOW_S).then_some(i)
    };
    let req_win: Vec<Option<usize>> = requests.iter().map(|r| r.mark.and_then(find)).collect();
    let read_win: Vec<Option<usize>> = readings.iter().map(|r| r.mark.and_then(find)).collect();

    let mut windows: Vec<Window> = bounds.iter().map(|_| Window { first_ms: i64::MAX, last_ms: i64::MIN, began_ms: i64::MAX, ..Default::default() }).collect();
    for (r, w) in requests.iter().zip(&req_win) {
        let Some(w) = *w else { continue };
        windows[w].first_ms = windows[w].first_ms.min(r.ts_ms);
        windows[w].last_ms = windows[w].last_ms.max(r.ts_ms);
        if let Some(c) = &r.creator {
            *windows[w].vouched.entry(c.clone()).or_default() += 1;
            windows[w].saw(c, r.ts_ms);
        }
    }
    for (r, w) in readings.iter().zip(&read_win) {
        let Some(w) = *w else { continue };
        windows[w].first_ms = windows[w].first_ms.min(r.ts_ms);
        windows[w].last_ms = windows[w].last_ms.max(r.ts_ms);
        if let Some(a) = &r.account {
            *windows[w].named.entry(a.clone()).or_default() += 1;
            windows[w].saw(a, r.ts_ms);
        }
        if let (true, Some(b)) = (r.used, r.began) {
            windows[w].began_ms = windows[w].began_ms.min(b);
        }
    }
    // one account's windows follow one another, each beginning after its last sign on the one
    // before: a creator the evidence shows on another window at the time switched before its
    // thread's first request, so its word for this one is set aside
    let follow = |w: usize, o: usize, c: &str| {
        windows[w].seen[c] < windows[o].began_ms.saturating_add(STALE_MS) || windows[o].seen[c] < windows[w].began_ms.saturating_add(STALE_MS)
    };
    let mut belied: HashSet<(usize, &str)> = HashSet::new();
    for (w, win) in windows.iter().enumerate() {
        for c in win.vouched.keys().filter(|c| !win.named.contains_key(*c)) {
            if windows.iter().enumerate().any(|(o, other)| o != w && other.seen.contains_key(c) && !follow(w, o, c)) {
                belied.insert((w, c.as_str()));
            }
        }
    }

    let mut reads: Vec<Vec<Read>> = vec![Vec::new(); windows.len()];
    for (r, w) in readings.iter().zip(&read_win) {
        if let (Some(w), true) = (*w, r.main && r.used) {
            reads[w].push((r.ts_ms, r.pct, r.short));
        }
    }
    // a window two accounts share names neither: only its own evidence ties a request or reading
    let mut several = overlap(windows.iter().map(|w| (w.first_ms, w.last_ms)).collect());
    let mut owner: Vec<Option<String>> = Vec::with_capacity(windows.len());
    let mut contested: Vec<bool> = Vec::with_capacity(windows.len());
    for (i, (w, reads)) in windows.iter().zip(reads.iter_mut()).enumerate() {
        let named = if shared(reads) { Err(()) } else { sole(&w.named) };
        let own = match named {
            // a creator set aside names no window, but still shows another account may use it
            Ok(None) => match sole(&w.vouched) {
                Ok(Some(c)) if belied.contains(&(i, c.as_str())) => Ok(None),
                other => other,
            },
            // a thread's creator in a window a live read gives to another account: both use it
            Ok(Some(a)) if w.vouched.keys().any(|v| *v != a) => Err(()),
            other => other,
        };
        several |= own.is_err();
        contested.push(own.is_err());
        owner.push(own.ok().flatten());
    }
    let mut known: HashSet<String> = owner.iter().flatten().cloned().collect();
    known.extend(requests.iter().filter_map(|r| r.creator.clone()));
    known.extend(readings.iter().filter_map(|r| r.account.clone()));
    let only = (known.len() == 1 && !several).then(|| known.iter().next().cloned()).flatten();
    if let Some(id) = &only {
        owner.iter_mut().for_each(|o| *o = Some(id.clone()));
    }

    // the creator is the account picked when the thread started and vouches for it while the weekly
    // window stays the same, which in a week two accounts share proves nothing: a switch can come
    // at any request, even the first ones, and change neither window. A thread's creator speaks
    // for all of its requests or for none.
    let doubted: HashSet<&str> = requests
        .iter()
        .zip(&req_win)
        .filter_map(|(r, w)| Some((r, (*w)?, r.creator.as_deref()?)))
        .filter(|&(_, w, c)| contested[w] || belied.contains(&(w, c)))
        .map(|(r, _, _)| r.thread.as_str())
        .collect();
    let mut by_thread: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, r) in requests.iter().enumerate() {
        by_thread.entry(&r.thread).or_default().push(i);
    }
    // a windowless request before a window its creator stopped vouching for may follow a switch
    let mut switched: HashSet<usize> = HashSet::new();
    for idx in by_thread.values() {
        let mut later = None;
        for &i in idx.iter().rev() {
            match req_win[i] {
                Some(_) => later = Some(requests[i].creator.is_some()),
                None if later == Some(false) => _ = switched.insert(i),
                None => {}
            }
        }
    }
    let creator = |i: usize| requests[i].creator.clone().filter(|_| !doubted.contains(requests[i].thread.as_str()) && !switched.contains(&i));
    let named = |i: usize| creator(i).is_some() || req_win[i].is_some();
    let mut req_owner: Vec<Option<String>> = (0..requests.len()).map(|i| creator(i).or_else(|| req_win[i].and_then(|w| owner[w].clone()))).collect();
    // a request that names no window: from the requests around it in its thread, when both sides
    // agree
    for idx in by_thread.values() {
        let around: Vec<Option<String>> = idx.iter().map(|&i| req_owner[i].clone()).collect();
        for (n, &i) in idx.iter().enumerate() {
            if named(i) {
                continue;
            }
            let before = (0..n).rev().find(|&k| named(idx[k])).map(|k| &around[k]);
            let after = (n + 1..idx.len()).find(|&k| named(idx[k])).map(|k| &around[k]);
            req_owner[i] = match (before, after) {
                (Some(Some(a)), Some(Some(b))) if a == b => Some(a.clone()),
                _ => only.clone(),
            };
        }
    }

    // a reading in no known window belongs with the main limit read at the same moment, or with
    // the request reported in the same line
    let mut at: HashMap<i64, HashSet<Option<&str>>> = HashMap::new();
    for (r, o) in requests.iter().zip(&req_owner) {
        at.entry(r.ts_ms).or_default().insert(o.as_deref());
    }
    let own = |r: &Reading, w: Option<usize>| r.account.clone().or_else(|| w.and_then(|w| owner[w].clone()));
    let mut main_at: HashMap<(i64, &str), HashSet<Option<String>>> = HashMap::new();
    for (r, w) in readings.iter().zip(&read_win).filter(|(r, w)| r.main && (w.is_some() || r.account.is_some())) {
        main_at.entry((r.ts_ms, r.source.as_str())).or_default().insert(own(r, *w));
    }
    let read_owner: Vec<Option<String>> = readings
        .iter()
        .zip(&read_win)
        .map(|(r, w)| {
            if r.account.is_some() || w.is_some() {
                return own(r, *w);
            }
            // two accounts read at the same moment leave it unknown which one this belongs to
            if let Some(set) = main_at.get(&(r.ts_ms, r.source.as_str())) {
                return only_one_of(set);
            }
            match at.get(&r.ts_ms) {
                Some(set) if set.len() == 1 => set.iter().next().copied().flatten().map(str::to_owned),
                _ => Some(only.clone().unwrap_or_else(|| NAMELESS.to_owned())),
            }
        })
        .collect();

    let event_updates: Vec<(i64, Option<String>)> = requests
        .iter()
        .zip(req_owner)
        .filter(|(r, o)| r.owner != *o)
        .map(|(r, o)| (r.rowid, o))
        .collect();
    let mut limit_updates = Vec::new();
    for (r, o) in readings.iter().zip(read_owner) {
        for (id, was) in &r.rows {
            if was != &o {
                limit_updates.push((*id, o.clone()));
            }
        }
    }
    (!event_updates.is_empty() || !limit_updates.is_empty()).then_some((event_updates, limit_updates))
}

fn apply_row_updates(tx: &rusqlite::Transaction<'_>, event_updates: &[(i64, Option<String>)], limit_updates: &[(i64, Option<String>)]) -> Result<()> {
    if !event_updates.is_empty() {
        let mut st = tx.prepare_cached("UPDATE usage_event SET owner = ?2 WHERE rowid = ?1")?;
        for (rowid, owner) in event_updates {
            st.execute(params![rowid, owner])?;
        }
    }
    if !limit_updates.is_empty() {
        let mut st = tx.prepare_cached("UPDATE limit_snapshot SET owner = ?2 WHERE rowid = ?1")?;
        for (rowid, owner) in limit_updates {
            st.execute(params![rowid, owner])?;
        }
    }
    Ok(())
}

/// Claude sessions the desktop app runs with its own sign-in (its Code tab, its local agent,
/// Cowork) and remote ones.
fn desktop_run(client: &str) -> bool {
    matches!(client, "claude-desktop" | "claude-desktop-3p" | "local-agent" | "cowork") || client.starts_with("remote")
}

/// Whether `root` is a K2/T3 Code managed Claude home (`<home>/{userdata,dev}/providers/claudeAgent/*/home`),
/// which has a dedicated `.claude.json` of its own, including one imported from a backup.
fn is_managed_claude_root(root: &str) -> bool {
    let raw = match root.strip_prefix(IMPORTED_ROOT).and_then(|rest| rest.split_once(':')) {
        Some((_, path)) => path,
        None => root,
    };
    let normalized = raw.replace('\\', "/");
    crate::discovery::managed_host_client(std::path::Path::new(&normalized), "claudeAgent", "home").is_some()
}

/// Sessions whose sign-in may not be the folder's: the desktop app's, and the Agent SDK's outside
/// a K2/T3 managed Claude home (where the SDK may carry a key or token of its own).
fn own_sign_in(client: &str, managed_home: bool) -> bool {
    desktop_run(client) || (!managed_home && client.starts_with("sdk"))
}

/// Notes the folder a session's log lies in. A session logged in two folders (continued under
/// another config folder) gets none: `MANY_ROOTS`, which no sign-in names.
pub(crate) fn note_root(roots: &mut HashMap<String, String>, session: String, root: String) {
    roots.entry(session).and_modify(|r| if *r != root { MANY_ROOTS.clone_into(r) }).or_insert(root);
}

/// The folder kept for a session logged in more than one.
pub const MANY_ROOTS: &str = "";

/// One spelling of a folder, as its logs' paths and the sign-in records name it.
pub fn root_key(dir: &std::path::Path) -> String {
    dir.components().collect::<std::path::PathBuf>().to_string_lossy().into_owned()
}

/// Acquires the archive's write lock only when there are rows to update.
fn settling(store: &Store) -> Result<rusqlite::Transaction<'_>> {
    rusqlite::Transaction::new_unchecked(store.conn(), rusqlite::TransactionBehavior::Immediate)
}

fn data_version(conn: &rusqlite::Connection) -> Result<i64> {
    conn.pragma_query_value(None, "data_version", |r| r.get(0))
}

/// Reads and computes resolution outside SQLite's write lock using a short `BEGIN DEFERRED`
/// snapshot, then acquires `BEGIN IMMEDIATE` only if updates are needed. Re-checks
/// `PRAGMA data_version` inside the write transaction and retries once if another writer modified
/// the database in between (falling back to computing inside the held write lock on a second
/// concurrent write), avoiding write-lock contention without risking stale owner updates.
fn apply_resolved<D, P>(
    store: &Store,
    mut load: impl FnMut(&rusqlite::Connection) -> Result<D>,
    mut compute: impl FnMut(D) -> Option<P>,
    mut apply: impl FnMut(&rusqlite::Transaction<'_>, P) -> Result<()>,
) -> Result<()> {
    for attempt in 0..2 {
        let (v1, data) = {
            let read = rusqlite::Transaction::new_unchecked(store.conn(), rusqlite::TransactionBehavior::Deferred)?;
            let data = load(&read)?;
            let v1 = data_version(&read)?;
            (v1, data)
        };
        let Some(planned) = compute(data) else {
            return Ok(());
        };
        let tx = settling(store)?;
        if data_version(&tx)? == v1 {
            apply(&tx, planned)?;
            return tx.commit();
        }
        if attempt == 1 {
            if let Some(fresh) = compute(load(&tx)?) {
                apply(&tx, fresh)?;
            }
            return tx.commit();
        }
    }
    Ok(())
}

fn only_one_of(set: &HashSet<Option<String>>) -> Option<String> {
    (set.len() == 1).then(|| set.iter().next().cloned().flatten()).flatten()
}

/// The one value of a set, if it has exactly one.
fn only_one(set: Option<&HashSet<String>>) -> Option<String> {
    let set = set?;
    (set.len() == 1).then(|| set.iter().next().cloned()).flatten()
}

/// The Claude config folder and session of a Claude Code log: `<root>/projects/<project>/<session>.jsonl`,
/// `<root>/projects/<project>/<session>/subagents/<agent>.jsonl`, or a nested workflow subagent log
/// `<root>/projects/<project>/<session>/subagents/workflows/<run>/<agent>.jsonl`.
pub fn claude_log_session(path: &std::path::Path) -> Option<(String, String)> {
    if let Some(raw) = path.to_str() {
        return claude_log_session_str(raw);
    }
    let mut dirs: Vec<&std::path::Path> = Vec::new();
    let mut projects = None;
    for dir in path.parent()?.ancestors() {
        if dir.file_name().is_some_and(|n| n == "projects") {
            projects = Some(dir);
            break;
        }
        dirs.push(dir);
    }
    let root = projects?.parent()?;
    dirs.reverse();
    let session = match dirs.as_slice() {
        [_project] => {
            let name = path.file_name()?.to_str()?;
            name.split_once(".jsonl").map_or(name, |(stem, _)| stem).to_owned()
        }
        [_project, session_dir, rest @ ..] if rest.iter().any(|d| d.file_name().is_some_and(|n| n == "subagents")) => {
            session_dir.file_name()?.to_str()?.to_owned()
        }
        _ => return None,
    };
    Some((root_key(root), session))
}

fn claude_log_session_str(raw: &str) -> Option<(String, String)> {
    // Split on both `/` and `\` so Windows backup paths resolve on macOS/Linux while preserving
    // the original `root` spelling for lookup against `signin_span.root`.
    let mut segs: Vec<(usize, &str)> = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b'/' || bytes[i] == b'\\') {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && bytes[i] != b'/' && bytes[i] != b'\\' {
            i += 1;
        }
        if start < i {
            segs.push((start, &raw[start..i]));
        }
    }
    let (file_name, parent_segs) = match segs.split_last() {
        Some(((_, name), parents)) => (*name, parents),
        None => return None,
    };
    let projects_idx = parent_segs.iter().rposition(|(_, seg)| *seg == "projects")?;
    let dirs: Vec<&str> = parent_segs[projects_idx + 1..].iter().map(|(_, s)| *s).collect();
    let session = match dirs.as_slice() {
        [_project] => file_name.split_once(".jsonl").map_or(file_name, |(stem, _)| stem).to_owned(),
        [_project, session_dir, rest @ ..] if rest.contains(&"subagents") => (*session_dir).to_owned(),
        _ => return None,
    };
    let prefix = &raw[..parent_segs[projects_idx].0];
    let trimmed = prefix.trim_end_matches(['/', '\\']);
    let root = if trimmed.is_empty() {
        if prefix.is_empty() { "" } else { &prefix[..1] }
    } else if trimmed.len() == 2 && trimmed.as_bytes()[0].is_ascii_alphabetic() && trimmed.as_bytes()[1] == b':' {
        &prefix[..trimmed.len() + 1]
    } else {
        trimmed
    };
    Some((root_key(std::path::Path::new(root)), session))
}

struct ClaudeRequest {
    rowid: i64,
    ts_ms: i64,
    session: Option<String>,
    request_id: Option<String>,
    client: Option<String>,
    creator: Option<String>,
    owner: Option<String>,
}

type OwnerSpan = (i64, i64, Option<String>);

enum ClaudeData {
    Single {
        id: Option<String>,
        needs_events: bool,
        needs_limits: bool,
    },
    Multi {
        readings: Vec<Reading>,
        requests: Vec<ClaudeRequest>,
        listed: HashMap<String, HashSet<String>>,
        root_of: HashMap<String, String>,
        spans: HashMap<String, Vec<OwnerSpan>>,
    },
}

enum ClaudePlan {
    Single { id: Option<String>, needs_events: bool, needs_limits: bool },
    Rows(RowUpdates),
}

fn load_claude_data(conn: &rusqlite::Connection) -> Result<ClaudeData> {
    // Check distinct named accounts BEFORE loading all `limit_snapshot` and `usage_event` rows
    // into memory: 0- or 1-account archives skip the multi-account resolver and full-history reads.
    let distinct = |sql: &str| -> Result<Vec<String>> { conn.prepare_cached(sql)?.query_map([], |r| r.get(0))?.collect() };
    let mut known: HashSet<String> = distinct("SELECT DISTINCT account FROM limit_snapshot WHERE provider = 'anthropic' AND account != ''")?.into_iter().collect();
    known.extend(distinct("SELECT DISTINCT creator FROM usage_event WHERE tool = 'claude_code' AND creator IS NOT NULL")?);
    known.extend(distinct("SELECT DISTINCT account FROM account_session WHERE tool = 'claude_code'")?);
    known.extend(distinct("SELECT DISTINCT account FROM signin_span WHERE account IS NOT NULL")?);
    if known.len() <= 1 {
        let id = known.into_iter().next();
        let needs_events: bool = conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM usage_event WHERE tool = 'claude_code' AND owner IS NOT ?1)")?
            .query_row([&id], |r| r.get(0))?;
        let needs_limits: bool = conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM limit_snapshot WHERE provider = 'anthropic' AND owner IS NOT ?1)")?
            .query_row([&id], |r| r.get(0))?;
        return Ok(ClaudeData::Single { id, needs_events, needs_limits });
    }

    // only a weekly window marks an account's window: a five-hour reading alone (the line Claude
    // Code logs at a five-hour limit) would look like a window of its own
    let readings = load_readings(conn, "provider = 'anthropic'", |limit, window| limit.is_empty() && matches!(window, "five_hour" | "seven_day"), 7 * 24 * 60)?;

    let requests: Vec<ClaudeRequest> = conn
        .prepare("SELECT rowid, ts_ms, session_id, request_id, client, creator, owner FROM usage_event WHERE tool = 'claude_code' ORDER BY ts_ms, rowid")?
        .query_map([], |r| {
            Ok(ClaudeRequest { rowid: r.get(0)?, ts_ms: r.get(1)?, session: r.get(2)?, request_id: r.get(3)?, client: r.get(4)?, creator: r.get(5)?, owner: r.get(6)? })
        })?
        .collect::<Result<_>>()?;
    let mut listed: HashMap<String, HashSet<String>> = HashMap::new();
    for row in conn.prepare("SELECT session_id, account FROM account_session WHERE tool = 'claude_code'")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (session, account): (String, String) = row?;
        listed.entry(session).or_default().insert(account);
    }
    // the folder each session's log lies in (logs read before it was kept: by their checkpoint)
    let mut root_of: HashMap<String, String> = HashMap::new();
    for path in conn.prepare("SELECT path FROM file_checkpoint WHERE parser = 'claude_code_jsonl'")?.query_map([], |r| r.get::<_, String>(0))? {
        if let Some((root, session)) = claude_log_session(std::path::Path::new(&path?)) {
            note_root(&mut root_of, session, root);
        }
    }
    for row in conn.prepare("SELECT session_id, root FROM session_root WHERE tool = 'claude_code'")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (session, root): (String, String) = row?;
        note_root(&mut root_of, session, root);
    }
    let mut spans: HashMap<String, Vec<OwnerSpan>> = HashMap::new();
    for row in conn.prepare("SELECT root, from_ms, to_ms, account FROM signin_span ORDER BY root, from_ms")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))? {
        let (root, from, to, account): (String, i64, i64, Option<String>) = row?;
        spans.entry(root).or_default().push((from, to, account));
    }
    Ok(ClaudeData::Multi { readings, requests, listed, root_of, spans })
}

fn compute_claude(data: ClaudeData) -> Option<ClaudePlan> {
    match data {
        ClaudeData::Single { id, needs_events, needs_limits } => (needs_events || needs_limits).then_some(ClaudePlan::Single { id, needs_events, needs_limits }),
        ClaudeData::Multi { mut readings, requests, listed, root_of, spans } => {
            // a status line showing a window again after it reset: its figures say nothing of the time it was shown
            for r in readings.iter_mut().filter(|r| r.replay) {
                r.used = false;
            }
            let bounds = chain(readings.iter().filter(|r| r.used).filter_map(|r| r.mark).collect());
            let find = |mark: i64| {
                let i = bounds.partition_point(|(_, hi)| *hi + SAME_WINDOW_S < mark);
                bounds.get(i).is_some_and(|(lo, _)| mark >= lo - SAME_WINDOW_S).then_some(i)
            };
            let read_win: Vec<Option<usize>> = readings.iter().map(|r| r.mark.and_then(find)).collect();
            let mut windows: Vec<Window> = bounds.iter().map(|_| Window { first_ms: i64::MAX, last_ms: i64::MIN, ..Default::default() }).collect();
            let mut reads: Vec<Vec<Read>> = vec![Vec::new(); windows.len()];
            for (r, w) in readings.iter().zip(&read_win) {
                let Some(w) = *w else { continue };
                windows[w].first_ms = windows[w].first_ms.min(r.ts_ms);
                windows[w].last_ms = windows[w].last_ms.max(r.ts_ms);
                if let Some(a) = &r.account {
                    *windows[w].named.entry(a.clone()).or_default() += 1;
                }
                if r.used {
                    reads[w].push((r.ts_ms, r.pct, r.short));
                }
            }
            // a shared window names neither; an idle session's old reading must not make one account two
            let mut owner: Vec<Option<String>> = Vec::with_capacity(windows.len());
            for (w, reads) in windows.iter().zip(reads.iter_mut()) {
                owner.push(if shared(reads) { None } else { sole(&w.named).ok().flatten() });
            }

            let req_owner = claude_request_owners(&requests, &listed, &root_of, &spans);
            let event_updates: Vec<(i64, Option<String>)> = req_owner.into_iter().filter(|(_, was, o)| was != o).map(|(rowid, _, o)| (rowid, o)).collect();
            let mut limit_updates = Vec::new();
            for (r, w) in readings.iter().zip(&read_win) {
                let o = r.account.clone().or_else(|| w.and_then(|w| owner[w].clone()));
                for (id, was) in &r.rows {
                    if was != &o {
                        limit_updates.push((*id, o.clone()));
                    }
                }
            }
            (!event_updates.is_empty() || !limit_updates.is_empty()).then_some(ClaudePlan::Rows((event_updates, limit_updates)))
        }
    }
}

/// Ties every Claude request and reading to its account (see the module notes) and stores the
/// result where it changed.
pub fn resolve_claude(store: &mut Store) -> Result<()> {
    apply_resolved(store, load_claude_data, compute_claude, |tx, plan| match plan {
        ClaudePlan::Single { id, needs_events, needs_limits } => {
            if needs_events {
                tx.execute("UPDATE usage_event SET owner = ?1 WHERE tool = 'claude_code' AND owner IS NOT ?1", [&id])?;
            }
            if needs_limits {
                tx.execute("UPDATE limit_snapshot SET owner = ?1 WHERE provider = 'anthropic' AND owner IS NOT ?1", [&id])?;
            }
            Ok(())
        }
        ClaudePlan::Rows((event_updates, limit_updates)) => apply_row_updates(tx, &event_updates, &limit_updates),
    })
}

/// A request's row, the owner stored for it, and the owner its evidence names.
type Owned = (i64, Option<String>, Option<String>);

/// Every Claude request, owned by its own evidence.
fn claude_request_owners(
    requests: &[ClaudeRequest],
    listed: &HashMap<String, HashSet<String>>,
    root_of: &HashMap<String, String>,
    spans: &HashMap<String, Vec<OwnerSpan>>,
) -> Vec<Owned> {
    let mut told: HashMap<&str, HashSet<String>> = HashMap::new();
    // sessions that may not run on their folder's sign-in, and when each one's first request was sent
    let mut desktop: HashSet<&str> = listed.keys().map(String::as_str).collect();
    let mut first: HashMap<&str, i64> = HashMap::new();
    for r in requests {
        if let (Some(rid), Some(c)) = (&r.request_id, &r.creator) {
            told.entry(rid).or_default().insert(c.clone());
        }
        if let Some(s) = &r.session {
            first.entry(s).or_insert(r.ts_ms);
            let managed = root_of.get(s).is_some_and(|root| is_managed_claude_root(root));
            if r.client.as_deref().is_some_and(|c| own_sign_in(c, managed)) {
                desktop.insert(s);
            }
        }
    }
    // folders only ever seen signed in to one account
    let single: HashMap<&str, &str> = spans
        .iter()
        .filter_map(|(root, list)| {
            let ids: HashSet<&str> = list.iter().filter_map(|s| s.2.as_deref()).collect();
            (ids.len() == 1).then(|| ids.into_iter().next().map(|id| (root.as_str(), id))).flatten()
        })
        .collect();
    // telemetry on another account shows the session runs on a token of its own, not the folder's
    for r in requests {
        if let (Some(s), Some(c)) = (&r.session, &r.creator)
            && root_of.get(s).and_then(|root| single.get(root.as_str())).is_some_and(|only| *only != c)
        {
            desktop.insert(s);
        }
    }
    // that account, seen without a break from the session's first request to this one
    let signed_in = |session: &str, ts: i64| -> Option<String> {
        let root = root_of.get(session)?;
        let only = *single.get(root.as_str())?;
        let list = spans.get(root)?;
        let i = list.partition_point(|s| s.0 <= ts).checked_sub(1)?;
        let (from, to, account) = &list[i];
        (ts <= *to && *first.get(session)? >= *from && account.as_deref() == Some(only)).then(|| only.to_owned())
    };

    requests
        .iter()
        .map(|r| {
            let own = r
                .creator
                .clone()
                .or_else(|| only_one(r.request_id.as_deref().and_then(|rid| told.get(rid))))
                // the desktop app's list speaks for the requests it ran, not for a resume elsewhere
                .or_else(|| only_one(r.session.as_ref().filter(|_| r.client.as_deref().is_some_and(desktop_run)).and_then(|s| listed.get(s))))
                .or_else(|| r.session.as_deref().filter(|s| !desktop.contains(s)).and_then(|s| signed_in(s, r.ts_ms)));
            (r.rowid, r.owner.clone(), own)
        })
        .collect()
}

fn load_codex_requests(conn: &rusqlite::Connection) -> Result<Vec<Request>> {
    let mut st = conn.prepare(
        "SELECT rowid, ts_ms, COALESCE(session_id, '') || '/' || COALESCE(thread_id, ''), limit_reset, creator, owner
         FROM usage_event WHERE tool = ?1 ORDER BY ts_ms, rowid",
    )?;
    st.query_map([Tool::Codex.as_str()], |r| {
        Ok(Request { rowid: r.get(0)?, ts_ms: r.get(1)?, thread: r.get(2)?, mark: r.get(3)?, creator: r.get(4)?, owner: r.get(5)? })
    })?
    .collect()
}

/// The readings matching `rows`, one per moment, source, limit and named account. `main` picks
/// the windows that tell accounts apart; a reading marks its window only by one at least
/// `mark_minutes` long.
fn load_readings(conn: &rusqlite::Connection, rows: &str, main: fn(&str, &str) -> bool, mark_minutes: i64) -> Result<Vec<Reading>> {
    let mut st = conn.prepare(&format!(
        "SELECT rowid, ts_ms, source, limit_id, window, resets_at, used_pct, account, owner
         FROM limit_snapshot WHERE {rows} ORDER BY ts_ms, source, limit_id, account"
    ))?;
    let mut readings: Vec<Reading> = Vec::new();
    let mut key: Option<(i64, String, String, String)> = None;
    let mut windows: Vec<(i64, i64, Option<f64>)> = Vec::new();
    for row in st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, Option<f64>>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, Option<String>>(8)?,
        ))
    })? {
        let (rowid, ts, source, limit_id, window, reset, used, account, owner) = row?;
        let is_main = main(&limit_id, &window);
        let k = (ts, source, limit_id, account);
        if key.as_ref() != Some(&k) {
            readings.push(Reading {
                rows: Vec::new(),
                ts_ms: ts,
                source: k.1.clone(),
                main: false,
                mark: None,
                began: None,
                used: false,
                pct: None,
                short: None,
                account: (!k.3.is_empty()).then(|| k.3.clone()),
                replay: false,
            });
            key = Some(k);
            windows.clear();
        }
        let r = readings.last_mut().expect("pushed above");
        r.rows.push((rowid, owner));
        // a reset outside 1970-3000 is a damaged row an older version stored
        let reset = reset.filter(|r| (0..=crate::model::MAX_EPOCH_SECS).contains(r));
        r.replay |= is_main && reset.is_some_and(|reset| reset * 1000 + crate::model::SHOWN_AFTER_RESET_MS < ts);
        r.main |= is_main;
        if let (true, Some(m), Some(reset)) = (is_main, window_minutes(&window), reset) {
            windows.push((m, reset, used));
            windows.sort_unstable_by_key(|w| std::cmp::Reverse(w.0));
            let (m, reset, used) = windows[0];
            if m >= mark_minutes {
                r.mark = Some(reset);
                r.began = Some(reset * 1000 - m * 60_000);
                r.used = !unused(m, reset, used, ts);
                r.pct = used;
            }
            r.short = windows[1..].iter().rev().find(|(m, reset, used)| !unused(*m, *reset, *used, ts)).map(|w| w.1);
        }
    }
    Ok(readings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Accuracy, LimitSnapshot, Tokens, UsageEvent};

    #[test]
    fn no_op_resolve_does_not_block_on_another_connections_write_lock() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("tracker.db");
        let mut a = Store::open(&db).unwrap();
        let b = Store::open(&db).unwrap();
        // shorten busy_timeout so an accidental BEGIN IMMEDIATE would fail fast instead of waiting 5s
        a.conn().busy_timeout(std::time::Duration::from_millis(50)).unwrap();
        let ev = |key: &str, tool: Tool, creator: &str| UsageEvent {
            key: key.into(),
            ts_ms: 1_790_000_000_000,
            tool,
            client: Some("cli".into()),
            model: "claude-sonnet-5".into(),
            project_path: None,
            session_id: Some("s1".into()),
            tokens: Tokens { input: 10, output: 5, ..Default::default() },
            request_input: 10,
            web_search_requests: 0,
            speed: None,
            service_tier: None,
            inference_geo: None,
            request_id: None,
            accuracy: Accuracy::Exact,
            source: "test".into(),
            branch: None,
            agent: None,
            thread_id: None,
            limit_reset: None,
            creator: Some(creator.into()),
            turn: None,
            effort: None,
        };
        let ag_snap = LimitSnapshot {
            ts_ms: 1_790_000_000_000,
            provider: Provider::Google,
            tool: Tool::Antigravity,
            account: Some("aaaa1111bbbb2222".into()),
            limit_id: "gemini".into(),
            window: "five_hour".into(),
            used_pct: Some(25.0),
            resets_at: Some(1_790_018_000),
            status: None,
            plan: None,
            source: "antigravity_cli_usage".into(),
            accuracy: Accuracy::Captured,
        };
        let mut tx = a.transaction().unwrap();
        tx.upsert_events(&[ev("cc:1", Tool::ClaudeCode, "0123456789abcdef"), ev("cx:1", Tool::Codex, "fedcba9876543210")]).unwrap();
        tx.insert_limits(&[ag_snap]).unwrap();
        tx.commit().unwrap();
        resolve(&mut a).unwrap();

        // another connection holds the write lock; a no-op resolve must succeed without acquiring it
        let _writer = settling(&b).unwrap();
        resolve_codex(&mut a).unwrap();
        resolve_claude(&mut a).unwrap();
        merge_antigravity_profiles(&mut a).unwrap();
    }

    #[test]
    fn windows_paths_resolve_managed_roots_and_sessions() {
        let managed_k2 = r"C:\Users\Alice\.k2\userdata\providers\claudeAgent\claudeAgent_1\home";
        let managed_t3 = r"C:\Users\Alice\.t3\dev\providers\claudeAgent\claudeAgent_2\home";
        let regular = r"C:\Users\Alice\.claude";

        assert!(is_managed_claude_root(managed_k2));
        assert!(is_managed_claude_root(managed_t3));
        assert!(is_managed_claude_root(&format!("{IMPORTED_ROOT}1788220800000:{managed_k2}")));
        assert!(!is_managed_claude_root(regular));
        assert!(!is_managed_claude_root(&format!("{IMPORTED_ROOT}1788220800000:{regular}")));

        assert_eq!(
            claude_log_session(std::path::Path::new(r"C:\Users\Alice\.claude\projects\C--work-app\abc.jsonl")),
            Some((regular.into(), "abc".into()))
        );
        assert_eq!(
            claude_log_session(std::path::Path::new(r"C:\Users\Alice\.claude\projects\C--work-app\abc.jsonl.zst")),
            Some((regular.into(), "abc".into()))
        );
        assert_eq!(
            claude_log_session(std::path::Path::new(r"C:\Users\Alice\.claude\projects\C--work-app\abc\subagents\agent-1.jsonl")),
            Some((regular.into(), "abc".into()))
        );
        assert_eq!(
            claude_log_session(std::path::Path::new(r"C:\Users\Alice\.claude\projects\C--work-app\abc\subagents\workflows\run-1\agent-2.jsonl")),
            Some((regular.into(), "abc".into()))
        );
        assert_eq!(
            claude_log_session(std::path::Path::new(r"C:\Users\Alice\.k2\userdata\providers\claudeAgent\claudeAgent_1\home\projects\C--work-app\sess-9.jsonl")),
            Some((managed_k2.into(), "sess-9".into()))
        );
        assert_eq!(
            claude_log_session(std::path::Path::new(r"C:\projects\C--work\abc.jsonl")),
            Some((r"C:\".into(), "abc".into()))
        );
        assert_eq!(claude_log_session(std::path::Path::new(r"C:\Users\Alice\.claude\elsewhere\C--work\abc.jsonl")), None);
        assert_eq!(claude_log_session(std::path::Path::new(r"C:\Users\Alice\.claude\projects\C--work\abc\other\agent-2.jsonl")), None);
    }

    #[test]
    fn apply_resolved_retries_when_another_connection_writes_during_compute() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("tracker.db");
        let a = Store::open(&db).unwrap();
        let b = Store::open(&db).unwrap();
        let mut attempts = 0usize;
        let mut applied_value = 0i64;
        apply_resolved(
            &a,
            |conn| conn.query_row("SELECT COUNT(*) FROM setting", [], |r| r.get::<_, i64>(0)),
            |count| {
                attempts += 1;
                if attempts == 1 {
                    // simulate another connection committing while compute runs outside the write lock
                    b.set_setting("concurrent", "yes").unwrap();
                }
                Some(count + 1)
            },
            |tx, val| {
                applied_value = val;
                tx.execute("INSERT INTO setting(key, value) VALUES('resolved', ?1)", [val.to_string()])?;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(attempts, 2, "stale snapshot detected via PRAGMA data_version and retried");
        assert_eq!(applied_value, 2, "applied against the post-write state");
    }
}
