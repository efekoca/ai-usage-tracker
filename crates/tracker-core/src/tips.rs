//! Suggestions drawn only from the user's own records. Each one names what was measured, how
//! many requests it covers and, where the price list allows, the exact API-equivalent amount
//! involved. Every rule has a fixed threshold, so a tip appears only when the effect is real.

use crate::analytics::{Filter, Range};
use crate::model::{Accuracy, Provider, Tokens, Tool};
use crate::pricing::{CostInput, PriceBook};
use crate::store::{EventRow, Store};
use rusqlite::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

const MIN_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MIN_MS;

/// A cache write this large after a pause is a rebuilt context, not new conversation.
pub const REBUILD_MIN_PROMPT: u64 = 20_000;
pub const LARGE_CONTEXT: u64 = 100_000;
/// Tool error rates are judged on at least this many calls with a known outcome.
pub const TOOL_MIN_CALLS: u64 = 20;
pub const TOOL_ERROR_RATE: f64 = 0.25;
/// A turn is short when the model finished it in at most this many requests and
/// [`SHORT_TURN_CALLS`] tool calls, with no subagent.
pub const SHORT_TURN_REQUESTS: u64 = 5;
pub const SHORT_TURN_CALLS: u64 = 4;
/// A smaller model is suggested from this many conversations of short turns on.
pub const SHORT_MIN_CONVERSATIONS: u64 = 3;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tip {
    /// Claude: context cached before a pause longer than the cache lifetime, written again.
    CacheRebuild { requests: u64, sessions: u64, tokens: u64, extra_usd: f64, cost_share_pct: f64 },
    /// Requests over a model's long-context threshold; `extra_usd` = the tier's surcharge.
    LongContext { requests: u64, extra_usd: f64, cost_share_pct: f64, models: Vec<String> },
    /// Fast mode; `extra_usd` = the cost above the same requests at standard speed.
    FastMode { requests: u64, extra_usd: f64, cost_share_pct: f64 },
    /// Data residency (e.g. US-only inference); `extra_usd` = the regional surcharge.
    Residency { requests: u64, extra_usd: f64, cost_share_pct: f64 },
    LargeContexts { requests: u64, requests_pct: f64, cost_usd: f64, cost_share_pct: f64, threshold: u64 },
    /// `rate_pct` = `failed` ÷ `known`, not ÷ `calls`.
    ToolErrors { tool: Tool, name: String, calls: u64, known: u64, failed: u64, rate_pct: f64 },
    /// Claude Code conversations that began in the period on a model with a smaller one below it
    /// (see [`lower_model`]) and had only short turns (see [`SHORT_TURN_REQUESTS`]); `extra_usd` =
    /// their cost above the same tokens on the smaller model. `of` = the conversations that began
    /// in the period on such a model.
    SmallerModel {
        conversations: u64,
        of: u64,
        turns: u64,
        cost_usd: f64,
        alt_usd: f64,
        extra_usd: f64,
        cost_share_pct: f64,
        /// Largest difference first.
        pairs: Vec<ModelPair>,
        max_requests: u64,
        max_calls: u64,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelPair {
    pub model: String,
    pub alt: String,
    pub conversations: u64,
    pub cost_usd: f64,
    pub alt_usd: f64,
}

impl Tip {
    fn weight(&self) -> f64 {
        match self {
            Tip::CacheRebuild { extra_usd, .. }
            | Tip::LongContext { extra_usd, .. }
            | Tip::FastMode { extra_usd, .. }
            | Tip::Residency { extra_usd, .. }
            | Tip::SmallerModel { extra_usd, .. } => *extra_usd,
            Tip::LargeContexts { .. } | Tip::ToolErrors { .. } => -1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Tips {
    pub tips: Vec<Tip>,
    /// Requests examined (the filter applied).
    pub requests: u64,
    pub cost_usd: f64,
    pub tool_calls: u64,
    /// What the cost findings shown come to together: each request once, against its cost with
    /// none of them, so surcharges that multiply on the same request are not counted twice.
    pub avoidable_usd: f64,
}

fn input_of(e: &EventRow) -> CostInput<'_> {
    CostInput {
        model: &e.model,
        tokens: &e.tokens,
        request_input: e.request_input,
        web_search_requests: e.web_search,
        speed: e.speed.as_deref(),
        inference_geo: e.inference_geo.as_deref(),
        ts_ms: Some(e.ts_ms),
    }
}

fn cost(book: &PriceBook, c: &CostInput) -> Option<f64> {
    book.cost(c).map(|c| c.total())
}

/// An amount is worth a tip when it is at least $0.50 and 1 % of the period's cost.
fn material(extra: f64, total: f64) -> bool {
    extra >= 0.5 && extra >= total * 0.01
}

fn pct(part: f64, whole: f64) -> f64 {
    if whole > 0.0 { part / whole * 100.0 } else { 0.0 }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rebuilds {
    pub requests: u64,
    pub sessions: u64,
    pub tokens: u64,
    pub extra_usd: f64,
    /// The tokens each rebuilt request wrote again, by its place in the events given: another
    /// request logged in the same millisecond can match it in every field.
    pub rewritten: HashMap<usize, u64>,
}

/// A conversation, thread, model and account: one cache.
type ThreadKey<'a> = (&'a str, &'a str, &'a str, Option<&'a str>);

/// Claude requests that wrote their whole context to the cache again after a pause longer
/// than the cache lifetime (5 minutes, or an hour for conversations writing 1-hour entries).
/// Only what the previous request had cached counts, once it is at least 40 % of the prompt
/// (the shared system prompt usually stays cached, the conversation after it does not). Captured
/// telemetry is left out, as in `insights::live_caches`: it names no subagent or cache lifetime.
pub fn cache_rebuilds(events: &[EventRow], book: &PriceBook) -> Rebuilds {
    cache_rebuilds_since(events, i64::MIN, book)
}

/// [`cache_rebuilds`] counting only requests from `from_ms` on; `events` may hold earlier
/// requests of the same conversations, so one that rebuilt the cache first thing in the period
/// is still found.
pub fn cache_rebuilds_since(events: &[EventRow], from_ms: i64, book: &PriceBook) -> Rebuilds {
    // the cache is per model and account, so each one's requests in a conversation are a sequence
    // of their own: a switch to another account writes its cache anew after any pause. An
    // advisor's cache is its own, as in `insights::live_caches`.
    let mut threads: HashMap<ThreadKey, Vec<(usize, &EventRow)>> = HashMap::new();
    for (i, e) in events.iter().enumerate().filter(|(_, e)| e.tool.provider() == Some(Provider::Anthropic) && e.accuracy != Accuracy::Captured && !e.advisor) {
        if let Some(s) = e.session_id.as_deref() {
            threads.entry((s, e.thread_id.as_deref().unwrap_or(""), e.model.as_str(), e.account.as_deref())).or_default().push((i, e));
        }
    }
    let mut r = Rebuilds::default();
    let mut sessions = HashSet::new();
    for (key, mut evs) in threads {
        evs.sort_by_key(|(_, e)| e.ts_ms);
        for w in evs.windows(2) {
            let ((_, prev), (at, cur)) = (w[0], w[1]);
            if cur.ts_ms < from_ms {
                continue;
            }
            let Some(rewritten) = rewritten_after_pause(prev, cur) else { continue };
            let Some(extra) = rewrite_extra_usd(book, cur, rewritten) else { continue };
            r.requests += 1;
            r.tokens += rewritten;
            r.extra_usd += extra;
            r.rewritten.insert(at, rewritten);
            sessions.insert(key.0);
        }
    }
    r.sessions = sessions.len() as u64;
    r
}

/// What `cur` wrote to the cache again when `prev`, the request before it in the same conversation
/// and model, is older than the cache lifetime and the rewrite is a rebuilt context (see
/// [`cache_rebuilds`]).
pub fn rewritten_after_pause(prev: &EventRow, cur: &EventRow) -> Option<u64> {
    let ttl = if prev.tokens.cache_write_1h > 0 || cur.tokens.cache_write_1h > 0 { 60 * MIN_MS } else { 5 * MIN_MS };
    let t = &cur.tokens;
    let prev_cached = (prev.tokens.cache_read + prev.tokens.cache_write).min(prev.request_input);
    let rewritten = prev_cached.min(cur.request_input).saturating_sub(t.cache_read).min(t.cache_write);
    (cur.ts_ms - prev.ts_ms >= ttl && cur.request_input >= REBUILD_MIN_PROMPT && rewritten * 5 >= cur.request_input * 2).then_some(rewritten)
}

/// What `cur` cost above the same request with its `rewritten` tokens still in the cache.
pub fn rewrite_extra_usd(book: &PriceBook, cur: &EventRow, rewritten: u64) -> Option<f64> {
    let t = &cur.tokens;
    let still_written = t.cache_write - rewritten;
    let warm = Tokens { cache_read: t.cache_read + rewritten, cache_write: still_written, cache_write_1h: t.cache_write_1h.min(still_written), ..*t };
    Some(cost(book, &input_of(cur))? - cost(book, &CostInput { tokens: &warm, ..input_of(cur) })?)
}

/// The cost the shown findings add together. Each request is priced once without every surcharge
/// a shown finding names (fast mode, data residency, the long-context tier, a rebuilt cache, the
/// larger model of a quick conversation), so two that multiply on the same request count their
/// overlap once. `events` sit in the list
/// `rebuilds` was found in from `offset` on.
fn avoidable(book: &PriceBook, events: &[EventRow], shown: &[Tip], rebuilds: &Rebuilds, offset: usize, light: &HashSet<String>) -> f64 {
    let has = |f: fn(&Tip) -> bool| shown.iter().any(f);
    let (rebuild, long, fast, geo, smaller) = (
        has(|t| matches!(t, Tip::CacheRebuild { .. })),
        has(|t| matches!(t, Tip::LongContext { .. })),
        has(|t| matches!(t, Tip::FastMode { .. })),
        has(|t| matches!(t, Tip::Residency { .. })),
        has(|t| matches!(t, Tip::SmallerModel { .. })),
    );
    let mut sum = 0.0;
    for (at, e) in events.iter().enumerate() {
        let i = input_of(e);
        let Some(actual) = cost(book, &i) else { continue };
        let warm: Tokens;
        let alt = if smaller && !e.advisor && e.turn.as_ref().is_some_and(|t| light.contains(t)) { lower_model(book, &e.model) } else { None };
        let mut base = CostInput { speed: if fast { None } else { i.speed }, inference_geo: if geo { None } else { i.inference_geo }, ..i };
        if let Some(alt) = &alt {
            base = CostInput { model: alt, ..base };
        }
        if rebuild
            && e.accuracy != Accuracy::Captured
            && let Some(&rw) = rebuilds.rewritten.get(&(offset + at))
        {
            let t = &e.tokens;
            let still_written = t.cache_write.saturating_sub(rw);
            let rw = t.cache_write - still_written;
            warm = Tokens { cache_read: t.cache_read + rw, cache_write: still_written, cache_write_1h: t.cache_write_1h.min(still_written), ..*t };
            base = CostInput { tokens: &warm, ..base };
        }
        let Some(mut standard) = cost(book, &base) else { continue };
        if long {
            standard -= book.long_context_premium(&base).unwrap_or(0.0);
        }
        if actual - standard > 1e-12 {
            sum += actual - standard;
        }
    }
    sum
}

pub fn tips(store: &Store, book: &PriceBook, range: Range, filter: &Filter) -> Result<Tips> {
    let mut events: Vec<EventRow> = Vec::new();
    store.for_each_event_between(range.from_ms, range.to_ms, |e| {
        if filter.matches(&e) {
            events.push(e);
        }
    })?;
    let total: f64 = events.iter().filter_map(|e| cost(book, &input_of(e))).sum();
    let mut out = Vec::new();
    let rebuilds: Rebuilds;
    let offset: usize;

    // Claude caches explicitly, so its cache writes are logged
    {
        // the requests of the same conversations in the week before, so the first one after a
        // night's pause is measured against the one before it
        let sessions: HashSet<&str> = events.iter().filter_map(|e| e.session_id.as_deref()).collect();
        let mut with_before: Vec<EventRow> = Vec::new();
        if !sessions.is_empty() {
            store.for_each_event_between(range.from_ms.saturating_sub(7 * DAY_MS), range.from_ms, |e| {
                if e.session_id.as_deref().is_some_and(|s| sessions.contains(s)) {
                    with_before.push(e);
                }
            })?;
        }
        offset = with_before.len();
        with_before.extend(events.iter().cloned());
        rebuilds = cache_rebuilds_since(&with_before, range.from_ms, book);
        let r = &rebuilds;
        if r.requests >= 3 && material(r.extra_usd, total) {
            out.push(Tip::CacheRebuild { requests: r.requests, sessions: r.sessions, tokens: r.tokens, extra_usd: r.extra_usd, cost_share_pct: pct(r.extra_usd, total) });
        }
    }

    // each surcharge is measured against the same request at the standard rate
    {
        let (mut lc_n, mut lc_extra) = (0u64, 0.0);
        let mut lc_models: BTreeMap<String, f64> = BTreeMap::new();
        let (mut fast_n, mut fast_extra) = (0u64, 0.0);
        let (mut geo_n, mut geo_extra) = (0u64, 0.0);
        for e in &events {
            let i = input_of(e);
            let Some(actual) = cost(book, &i) else { continue };
            if let Some(p) = book.long_context_premium(&i).filter(|p| *p > 0.0) {
                lc_n += 1;
                lc_extra += p;
                *lc_models.entry(e.model.clone()).or_default() += p;
            }
            if e.speed.is_some()
                && let Some(standard) = cost(book, &CostInput { speed: None, ..i })
                && actual - standard > 1e-12
            {
                fast_n += 1;
                fast_extra += actual - standard;
            }
            if e.inference_geo.is_some()
                && let Some(global) = cost(book, &CostInput { inference_geo: None, ..i })
                && actual - global > 1e-12
            {
                geo_n += 1;
                geo_extra += actual - global;
            }
        }
        if lc_n > 0 && material(lc_extra, total) {
            let mut models: Vec<(String, f64)> = lc_models.into_iter().collect();
            models.sort_by(|a, b| b.1.total_cmp(&a.1));
            out.push(Tip::LongContext {
                requests: lc_n,
                extra_usd: lc_extra,
                cost_share_pct: pct(lc_extra, total),
                models: models.into_iter().map(|(m, _)| m).collect(),
            });
        }
        if fast_n > 0 && material(fast_extra, total) {
            out.push(Tip::FastMode { requests: fast_n, extra_usd: fast_extra, cost_share_pct: pct(fast_extra, total) });
        }
        if geo_n > 0 && material(geo_extra, total) {
            out.push(Tip::Residency { requests: geo_n, extra_usd: geo_extra, cost_share_pct: pct(geo_extra, total) });
        }
    }

    // most of the cost of long sessions is re-sending their context
    {
        let priced: Vec<(u64, f64)> = events.iter().filter_map(|e| cost(book, &input_of(e)).map(|c| (e.request_input, c))).collect();
        let large: Vec<&(u64, f64)> = priced.iter().filter(|(size, _)| *size > LARGE_CONTEXT).collect();
        let large_cost: f64 = large.iter().map(|(_, c)| c).sum();
        let share = pct(large_cost, total);
        if large.len() >= 20 && share >= 50.0 && material(large_cost, total) {
            out.push(Tip::LargeContexts {
                requests: large.len() as u64,
                requests_pct: pct(large.len() as f64, priced.len() as f64),
                cost_usd: large_cost,
                cost_share_pct: share,
                threshold: LARGE_CONTEXT,
            });
        }
    }

    // a quick question on the largest model costs what the same tokens would on a smaller one
    let light = {
        let l = light_conversations(store, book, range, filter)?;
        if l.conversations >= SHORT_MIN_CONVERSATIONS && material(l.cost_usd - l.alt_usd, total) {
            let extra = l.cost_usd - l.alt_usd;
            out.push(Tip::SmallerModel {
                conversations: l.conversations,
                of: l.of,
                turns: l.turns,
                cost_usd: l.cost_usd,
                alt_usd: l.alt_usd,
                extra_usd: extra,
                cost_share_pct: pct(extra, total),
                pairs: l.pairs,
                max_requests: SHORT_TURN_REQUESTS,
                max_calls: SHORT_TURN_CALLS,
            });
            l.turn_ids
        } else {
            HashSet::new()
        }
    };

    // each tool error usually costs another request
    let mut tool_calls = 0u64;
    {
        let by_session = !filter.models.is_empty() || !filter.clients.is_empty() || !filter.accounts.is_empty();
        let sessions: HashSet<(&'static str, &str)> = events.iter().filter_map(|e| e.session_id.as_deref().map(|s| (e.tool.as_str(), s))).collect();
        let mut per: BTreeMap<(&'static str, String), (Tool, u64, u64, u64)> = BTreeMap::new();
        for c in store.tool_calls_between(range.from_ms, range.to_ms)? {
            if (!filter.tools.is_empty() && !filter.tools.contains(&c.tool))
                || (!filter.projects.is_empty() && !c.project_id.is_some_and(|p| filter.projects.contains(&p)))
                || (by_session && !c.session_id.as_deref().is_some_and(|s| sessions.contains(&(c.tool.as_str(), s))))
            {
                continue;
            }
            tool_calls += 1;
            let r = per.entry((c.tool.as_str(), c.name.clone())).or_insert((c.tool, 0, 0, 0));
            r.1 += 1;
            if let Some(f) = c.failed {
                r.2 += 1;
                r.3 += u64::from(f);
            }
        }
        let mut flagged: Vec<Tip> = per
            .into_iter()
            .filter(|(_, (_, _, known, failed))| *known >= TOOL_MIN_CALLS && (*failed as f64) / (*known as f64) >= TOOL_ERROR_RATE)
            .map(|((_, name), (tool, calls, known, failed))| Tip::ToolErrors { tool, name, calls, known, failed, rate_pct: pct(failed as f64, known as f64) })
            .collect();
        flagged.sort_by(|a, b| match (a, b) {
            (Tip::ToolErrors { failed: x, .. }, Tip::ToolErrors { failed: y, .. }) => y.cmp(x),
            _ => std::cmp::Ordering::Equal,
        });
        out.extend(flagged.into_iter().take(3));
    }

    // money first (largest amount first), then the facts without an amount, in rule order
    out.sort_by(|a, b| b.weight().total_cmp(&a.weight()));
    let avoidable_usd = avoidable(book, &events, &out, &rebuilds, offset, &light);
    Ok(Tips { tips: out, requests: events.len() as u64, cost_usd: total, tool_calls, avoidable_usd })
}

const FAMILIES: [&str; 5] = ["fable", "mythos", "opus", "sonnet", "haiku"];

/// The model family and version an Anthropic id names: `claude-opus-5-5` is ("opus", [5, 5]),
/// `claude-3-7-sonnet` is ("sonnet", [3, 7]). A dated id is left out.
fn family_of(id: &str) -> Option<(&'static str, Vec<u32>)> {
    let parts: Vec<&str> = id.strip_prefix("claude-")?.split('-').collect();
    let family = FAMILIES.into_iter().find(|f| parts.contains(f))?;
    let version: Option<Vec<u32>> = parts.iter().filter(|p| **p != family).map(|p| p.parse().ok().filter(|n| *n < 100)).collect();
    Some((family, version.filter(|v| !v.is_empty())?))
}

/// The newest model of the family below `model` on the price list (Fable and Mythos have Opus
/// below them, Opus has Sonnet); `None` for the smaller families and models the list does not know.
pub fn lower_model(book: &PriceBook, model: &str) -> Option<String> {
    let p = book.lookup(model).filter(|p| p.provider == "anthropic")?;
    let below = match family_of(&p.id)?.0 {
        "fable" | "mythos" => "opus",
        "opus" => "sonnet",
        _ => return None,
    };
    book.file()
        .models
        .iter()
        .filter(|m| m.provider == "anthropic")
        .filter_map(|m| family_of(&m.id).filter(|(f, _)| *f == below).map(|(_, v)| (v, &m.id)))
        .max()
        .map(|(_, id)| id.clone())
}

#[derive(Debug, Default)]
struct Light {
    conversations: u64,
    of: u64,
    turns: u64,
    cost_usd: f64,
    alt_usd: f64,
    pairs: Vec<ModelPair>,
    turn_ids: HashSet<String>,
}

/// Claude Code conversations that began in the range on a model with a smaller one below it and
/// whose every turn was short. Turns are judged whole, on every request and call of theirs,
/// subagents' and advisors' too; the filter only picks which requests are priced. An advisor keeps
/// its own model.
fn light_conversations(store: &Store, book: &PriceBook, range: Range, filter: &Filter) -> Result<Light> {
    let turns: Vec<_> = store.turns_between(range.from_ms, range.to_ms)?.into_iter().filter(|t| t.tool == Tool::ClaudeCode).collect();
    let claude_turn_ids: HashSet<&str> = turns.iter().map(|t| t.id.as_str()).collect();
    let mut events: HashMap<String, Vec<EventRow>> = HashMap::new();
    if !claude_turn_ids.is_empty() {
        store.for_each_turn_event(range.from_ms, range.to_ms, |e, _| {
            if let Some(t) = e.turn.as_deref()
                && claude_turn_ids.contains(t)
            {
                events.entry(t.to_owned()).or_default().push(e);
            }
        })?;
    }
    let mut calls: HashMap<String, u64> = HashMap::new();
    for c in store.turn_calls(range.from_ms, range.to_ms)? {
        *calls.entry(c.turn).or_default() += 1;
    }
    let short = |id: &str| {
        let es = events.get(id).map_or(&[][..], Vec::as_slice);
        !es.is_empty() && es.len() as u64 <= SHORT_TURN_REQUESTS && calls.get(id).copied().unwrap_or(0) <= SHORT_TURN_CALLS && es.iter().all(|e| e.agent.is_none())
    };
    let mut conversations: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut started = HashSet::new();
    for t in &turns {
        let Some(s) = t.session_id.as_deref() else { continue };
        conversations.entry(s).or_default().push(&t.id);
        if t.ordinal == 1 {
            started.insert(s);
        }
    }
    let mut lower: HashMap<&str, Option<String>> = HashMap::new();
    for e in events.values().flatten() {
        lower.entry(&e.model).or_insert_with(|| lower_model(book, &e.model));
    }
    let mut out = Light::default();
    let mut pairs: BTreeMap<(String, String), (HashSet<&str>, f64, f64)> = BTreeMap::new();
    for (session, ids) in conversations.iter().filter(|(s, _)| started.contains(*s)) {
        let priced: Vec<&EventRow> = ids.iter().flat_map(|id| events.get(*id).into_iter().flatten()).filter(|e| filter.matches(e)).collect();
        if !priced.iter().any(|e| !e.advisor && lower[e.model.as_str()].is_some()) {
            continue;
        }
        out.of += 1;
        if !ids.iter().all(|id| short(id)) {
            continue;
        }
        let (mut now, mut alt) = (0.0, 0.0);
        let mut conv_pairs: BTreeMap<(String, String), (f64, f64)> = BTreeMap::new();
        for e in priced.iter().filter(|e| !e.advisor) {
            let Some(alt_model) = &lower[e.model.as_str()] else { continue };
            let i = input_of(e);
            let (Some(a), Some(b)) = (cost(book, &i), cost(book, &CostInput { model: alt_model, ..i })) else { continue };
            now += a;
            alt += b;
            let p = conv_pairs.entry((book.lookup(&e.model).map_or(e.model.clone(), |p| p.id.clone()), alt_model.clone())).or_default();
            p.0 += a;
            p.1 += b;
        }
        if now <= alt {
            continue;
        }
        for (pair_key, (a, b)) in conv_pairs {
            let p = pairs.entry(pair_key).or_default();
            p.0.insert(session);
            p.1 += a;
            p.2 += b;
        }
        out.conversations += 1;
        out.turns += ids.len() as u64;
        out.cost_usd += now;
        out.alt_usd += alt;
        out.turn_ids.extend(ids.iter().map(|id| (*id).to_owned()));
    }
    let mut pairs: Vec<ModelPair> = pairs
        .into_iter()
        .filter(|(_, (_, now, alt))| now > alt)
        .map(|((model, alt), (sessions, cost_usd, alt_usd))| ModelPair { model, alt, conversations: sessions.len() as u64, cost_usd, alt_usd })
        .collect();
    pairs.sort_by(|a, b| (b.cost_usd - b.alt_usd).total_cmp(&(a.cost_usd - a.alt_usd)));
    out.pairs = pairs;
    Ok(out)
}
