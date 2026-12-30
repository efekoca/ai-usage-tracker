mod common;

use chrono::{FixedOffset, TimeZone};
use common::Dst;
use tracker_core::analytics::{account_key, Filter, Range};
use tracker_core::insights::{agents_tools, branches, compare_models, context_stats, day_detail, forecast, plan_value, restarted, session_timeline, sessions, subagent_cache, ForecastKind, PromptShare};
use tracker_core::insights::{cache_misses, experiment, live_caches, starting_loads, working_day, ExtraUnknown, MissCause, StartChange, WorkingDay};
use tracker_core::tips::{cache_rebuilds, tips, Tip, Tips};
use tracker_core::model::{Accuracy, CacheMissReport, LimitSnapshot, Provider, Tokens, Tool, ToolCall, UsageEvent};
use tracker_core::pricing::{CostInput, PriceBook};
use tracker_core::store::Store;

const MIN: i64 = 60_000;
const HOUR: i64 = 3_600_000;

fn ms(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    chrono::Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp_millis()
}

struct Ev {
    key: &'static str,
    ts: i64,
    tool: Tool,
    model: &'static str,
    session: Option<&'static str>,
    project: &'static str,
    tokens: Tokens,
    branch: Option<&'static str>,
    agent: Option<&'static str>,
    thread: Option<&'static str>,
    speed: Option<&'static str>,
    geo: Option<&'static str>,
    accuracy: Accuracy,
}

#[allow(clippy::too_many_arguments)]
fn ev(key: &'static str, ts: i64, tool: Tool, model: &'static str, session: Option<&'static str>, project: &'static str, input: u64, cache_read: u64, output: u64) -> Ev {
    Ev {
        key,
        ts,
        tool,
        model,
        session,
        project,
        tokens: Tokens { input, cache_read, output, ..Default::default() },
        branch: None,
        agent: None,
        thread: None,
        speed: None,
        geo: None,
        accuracy: Accuracy::Exact,
    }
}

impl Ev {
    fn branch(self, b: &'static str) -> Ev {
        Ev { branch: Some(b), ..self }
    }
    fn agent(self, a: &'static str, thread: &'static str) -> Ev {
        Ev { agent: Some(a), thread: Some(thread), ..self }
    }
    fn speed(self, s: &'static str) -> Ev {
        Ev { speed: Some(s), ..self }
    }
    fn geo(self, g: &'static str) -> Ev {
        Ev { geo: Some(g), ..self }
    }
    fn captured(self) -> Ev {
        Ev { accuracy: Accuracy::Captured, ..self }
    }
    fn cache_write(mut self, all: u64, one_hour: u64) -> Ev {
        self.tokens.cache_write = all;
        self.tokens.cache_write_1h = one_hour;
        self
    }
}

fn store_with(evs: &[Ev]) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    let rows: Vec<UsageEvent> = evs
        .iter()
        .map(|e| UsageEvent {
            key: e.key.into(),
            ts_ms: e.ts,
            tool: e.tool,
            client: Some("cli".into()),
            model: e.model.into(),
            project_path: Some(e.project.into()),
            session_id: e.session.map(Into::into),
            request_input: e.tokens.input + e.tokens.cache_read + e.tokens.cache_write,
            tokens: e.tokens,
            web_search_requests: 0,
            speed: e.speed.map(Into::into),
            service_tier: None,
            inference_geo: e.geo.map(Into::into),
            request_id: None,
            accuracy: e.accuracy,
            source: "test".into(),
            branch: e.branch.map(Into::into),
            agent: e.agent.map(Into::into),
            thread_id: e.thread.map(Into::into),
            limit_reset: None,
            creator: None,
            turn: None,
            effort: None,
        })
        .collect();
    let mut tx = store.transaction().unwrap();
    tx.upsert_events(&rows).unwrap();
    tx.commit().unwrap();
    store
}

#[test]
fn each_conversation_keeps_its_own_cache_counted_from_its_last_request() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let store = store_with(&[
        ev("a", t - 2 * HOUR, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "/p", 10, 0, 5).cache_write(1_000, 800),
        ev("b", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "/p", 10, 0, 5).cache_write(1_000, 800),
        ev("c", t + 2 * MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "/p", 10, 900, 5).branch("main"),
        ev("d", t + 3 * MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "/p", 10, 0, 5).agent("Explore", "x").cache_write(500, 0),
        ev("e", t + 3 * MIN, Tool::ClaudeCode, "<synthetic>", Some("s"), "/p", 0, 0, 0),
        ev("f", t + MIN, Tool::ClaudeCode, "claude-sonnet-5-5", Some("h"), "/q", 10, 0, 5).cache_write(2_000, 2_000),
        ev("g", t + MIN, Tool::Codex, "gpt-5.6-terra", Some("x"), "/p", 10, 400, 5),
        ev("i", t + MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("n"), "/p", 10, 0, 5),
    ]);
    let live = live_caches(&store, &book, t + 4 * MIN).unwrap();
    assert_eq!(live.iter().map(|c| c.session_id.as_str()).collect::<Vec<_>>(), ["s", "h"], "soonest first; nothing cached, other tools and subagents left out");
    let s = &live[0];
    assert_eq!((s.expires_ms, s.ttl_ms), (t + 7 * MIN, 5 * MIN), "the read at +2 renews; a failed request and a subagent's do not");
    assert_eq!((s.tokens, s.branch.as_deref(), s.model.as_str()), (900, Some("main"), "claude-opus-5-5"));
    assert_eq!(s.started_ms, t - 2 * HOUR, "the conversation began before the last hour");
    let (read, write) = (s.refresh_usd.unwrap(), s.rewrite_usd.unwrap());
    assert!(read > 0.0 && write > 10.0 * read, "a refresh reads the cache for a fraction of writing it again");
    assert_eq!((live[1].expires_ms, live[1].ttl_ms, live[1].tokens), (t + MIN + HOUR, HOUR, 2_000));
    assert!(live[1].rewrite_usd.unwrap() > book.cost(&CostInput { model: "claude-sonnet-5-5", tokens: &Tokens { cache_write: 2_000, ..Default::default() }, request_input: 2_000, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None }).unwrap().total(), "an hour's cache costs more to write");
    assert_eq!(live_caches(&store, &book, t + 8 * MIN).unwrap().iter().map(|c| c.session_id.as_str()).collect::<Vec<_>>(), ["h"], "run out");
}

#[test]
fn cache_misses_are_told_by_project_and_day_each_when_it_happened() {
    let t = ms(2026, 11, 10, 12, 0);
    let mut store = store_with(&[
        ev("a", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "/p/notes", 10, 100, 5).branch("main"),
        ev("b", t + 20 * MIN, Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "/p/notes", 10, 100, 5).branch("fix"),
        // a subagent's request tells nothing about the main conversation's cache
        ev("c", t + 23 * MIN, Tool::ClaudeCode, "claude-haiku-5-5", Some("s1"), "/p/notes", 10, 100, 5).agent("Explore", "x1"),
        ev("d", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s2"), "/q/site", 10, 100, 5),
        ev("e", t + 50 * MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("s3"), "/q/site", 10, 100, 5),
        ev("f", t, Tool::Codex, "gpt-5.6-terra", Some("x"), "/p/notes", 10, 100, 5),
    ]);
    let range = Range { from_ms: t - HOUR, to_ms: t + HOUR };
    let utc = chrono::Utc;
    assert!(!cache_misses(&store, &PriceBook::default_book(), range, &Filter::default(), &utc).unwrap().reported);

    let report = |s: &str, ts_ms: i64, last: Option<i64>, misses: u64, rebuilds: u64, recached_tokens: u64, causes: &[(&str, u64)]| CacheMissReport {
        session_id: s.into(),
        ts_ms,
        last_miss_ms: last,
        requests: 20,
        misses,
        rebuilds,
        recached_tokens,
        causes: causes.iter().map(|(c, n)| ((*c).into(), *n)).collect(),
    };
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[
        report("s1", t + 5 * MIN, Some(t + 4 * MIN), 1, 0, 100_000, &[("tools_changed", 1)]),
        report("s1", t + 15 * MIN, Some(t + 4 * MIN), 1, 1, 100_000, &[("tools_changed", 1)]),
        report("s1", t + 25 * MIN, Some(t + 24 * MIN), 2, 1, 160_000, &[("tools_changed", 1), ("ttl_expired_5m", 1)]),
        // the same count reported again later changes nothing
        report("s1", t + 26 * MIN, Some(t + 24 * MIN), 2, 1, 160_000, &[("tools_changed", 1), ("ttl_expired_5m", 1)]),
        // the counts start over: a run of its own, with no cause told
        report("s1", t + 40 * MIN, Some(t + 39 * MIN), 1, 0, 40_000, &[]),
        report("s2", t + 10 * MIN, None, 2, 0, 50_000, &[("likely_server_side", 2)]),
        // reported after the period, about a miss inside it
        report("s3", t + HOUR + 5 * MIN, Some(t + 59 * MIN), 1, 0, 30_000, &[("likely_server_side", 1)]),
        // no request of it is known
        report("gone", t + 3 * MIN, None, 9, 0, 1, &[("likely_server_side", 9)]),
    ])
    .unwrap();
    tx.commit().unwrap();

    let m = cache_misses(&store, &PriceBook::default_book(), range, &Filter::default(), &utc).unwrap();
    assert!(m.reported);
    assert_eq!((m.sessions, m.misses, m.rebuilds, m.recached_tokens, m.undetermined), (3, 6, 1, 280_000, 1));
    assert_eq!(m.causes, [MissCause { cause: "likely_server_side".into(), misses: 3 }, MissCause { cause: "tools_changed".into(), misses: 1 }, MissCause { cause: "ttl_expired_5m".into(), misses: 1 }]);
    assert_eq!(m.days.len(), 1);
    assert_eq!((m.days[0].date.as_str(), m.days[0].causes.len(), m.days[0].undetermined), ("2026-11-10", 3, 1));

    let names: Vec<(&str, u64, i64, Option<&str>)> = m.projects.iter().map(|p| (p.project.as_str(), p.misses, p.last_ms - t, p.cause.as_deref())).collect();
    assert_eq!(names, [("site", 3, 59 * MIN, Some("likely_server_side")), ("notes", 3, 39 * MIN, Some("tools_changed"))], "the most misses first, then the latest");
    let notes = &m.projects[1];
    type Row<'a> = (i64, u64, u64, u64, Vec<String>);
    let ev: Vec<Row> = notes.events.iter().map(|e| (e.ts_ms - t, e.misses, e.rebuilds, e.recached_tokens, e.causes.clone())).collect();
    assert_eq!(
        ev,
        [
            (39 * MIN, 1, 0, 40_000, vec![]),
            (24 * MIN, 1, 0, 60_000, vec!["ttl_expired_5m".to_owned()]),
            (15 * MIN, 0, 1, 0, vec![]),
            (4 * MIN, 1, 0, 100_000, vec!["tools_changed".to_owned()]),
        ],
        "the latest first, each when it happened"
    );
    assert_eq!((notes.rebuilds, notes.more), (1, 0));
    assert_eq!((notes.events[3].branch.as_deref(), notes.events[3].model.as_deref()), (Some("main"), Some("claude-opus-5-5")), "the request before the miss");
    assert_eq!((notes.events[1].branch.as_deref(), notes.events[1].model.as_deref()), (Some("fix"), Some("claude-sonnet-5-5")), "not the subagent's");

    let codex = Filter { tools: vec![Tool::Codex], ..Filter::default() };
    assert_eq!(cache_misses(&store, &PriceBook::default_book(), range, &codex, &utc).unwrap().sessions, 0, "another tool's filter keeps none");
    let later = cache_misses(&store, &PriceBook::default_book(), Range { from_ms: t + 30 * MIN, to_ms: t + HOUR }, &Filter::default(), &utc).unwrap();
    assert_eq!((later.misses, later.projects.len()), (2, 2), "only what happened in the period");

    store.wipe_data().unwrap();
    assert!(!store.has_cache_misses().unwrap());
}

#[test]
fn a_cache_rewrite_is_priced_above_a_warm_cache_against_claude_codes_whole_cost() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let opus = "claude-opus-5-5";
    let mut store = store_with(&[
        ev("a", t, Tool::ClaudeCode, opus, Some("s1"), "/p", 10, 0, 5).cache_write(200_000, 200_000),
        ev("b", t + 10 * MIN, Tool::ClaudeCode, opus, Some("s1"), "/p", 10, 0, 5).cache_write(150_000, 150_000),
        // a subagent's five-minute cache is not the main conversation's
        ev("c", t + 11 * MIN, Tool::ClaudeCode, opus, Some("s1"), "/p", 10, 0, 5).agent("Explore", "x1").cache_write(9_000, 0),
        ev("d", t + 20 * MIN, Tool::ClaudeCode, "mystery-model-1", Some("s2"), "/p", 10, 0, 5).cache_write(1_000, 0),
        ev("e", t, Tool::Codex, "gpt-5.6-terra", Some("x"), "/p", 10, 100, 5),
    ]);
    let range = Range { from_ms: t - HOUR, to_ms: t + HOUR };
    let report = |s: &str, ts_ms: i64, recached_tokens: u64| CacheMissReport { session_id: s.into(), ts_ms, last_miss_ms: Some(ts_ms - 30_000), requests: 5, misses: 1, rebuilds: 0, recached_tokens, causes: vec![("ttl_expired_1h".into(), 1)] };
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[report("s1", t + 10 * MIN + 30_000, 100_000)]).unwrap();
    tx.commit().unwrap();

    let price = |model: &str, tokens: Tokens, request_input: u64| book.cost(&CostInput { model, tokens: &tokens, request_input, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None }).unwrap().total();
    let m = cache_misses(&store, &book, range, &Filter::default(), &chrono::Utc).unwrap();
    let extra = price(opus, Tokens { cache_write: 100_000, cache_write_1h: 100_000, ..Default::default() }, 150_010) - price(opus, Tokens { cache_read: 100_000, ..Default::default() }, 150_010);
    assert!((m.extra_usd.unwrap() - extra).abs() < 1e-9, "{:?} {extra}", m.extra_usd);
    let written = |all: u64, one_hour: u64| price(opus, Tokens { input: 10, output: 5, cache_write: all, cache_write_1h: one_hour, ..Default::default() }, 10 + all);
    let claude_code = written(200_000, 200_000) + written(150_000, 150_000) + written(9_000, 0);
    assert!((m.cost_usd - claude_code).abs() < 1e-9, "subagents count, Codex and an unpriced model do not: {} {claude_code}", m.cost_usd);

    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[report("s2", t + 20 * MIN + 30_000, 800)]).unwrap();
    tx.commit().unwrap();
    let m = cache_misses(&store, &book, range, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((m.misses, m.extra_usd, m.extra_unknown), (2, None, Some(ExtraUnknown::Unpriced)), "a rewrite with no price leaves the sum unknown");
}

#[test]
fn a_rewrite_the_requests_around_it_price_differently_has_no_extra_cost() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    // Claude Code names the miss to the second; two models answered within it
    let mut store = store_with(&[
        ev("a", t + 100, Tool::ClaudeCode, "claude-sonnet-5", Some("mixed"), "/p", 10, 0, 5).cache_write(10_000, 0),
        ev("b", t + 900, Tool::ClaudeCode, "claude-opus-5-5", Some("mixed"), "/p", 10, 0, 5).cache_write(10_000, 10_000),
        // the same model and lifetime twice within the second agree on the cost
        ev("c", t + 100, Tool::ClaudeCode, "claude-sonnet-5", Some("same"), "/p", 10, 0, 5).cache_write(10_000, 0),
        ev("d", t + 900, Tool::ClaudeCode, "claude-sonnet-5", Some("same"), "/p", 10, 0, 5).cache_write(10_000, 0),
    ]);
    let report = |s: &str| CacheMissReport { session_id: s.into(), ts_ms: t + 1_200, last_miss_ms: Some(t), requests: 2, misses: 1, rebuilds: 0, recached_tokens: 10_000, causes: vec![] };
    let range = Range { from_ms: t - HOUR, to_ms: t + HOUR };
    let only = |model: &str| Filter { models: vec![model.into()], ..Filter::default() };

    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[report("same")]).unwrap();
    tx.commit().unwrap();
    let price = |tokens: Tokens| book.cost(&CostInput { model: "claude-sonnet-5", tokens: &tokens, request_input: 10_010, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None }).unwrap().total();
    let sonnet = price(Tokens { cache_write: 10_000, ..Default::default() }) - price(Tokens { cache_read: 10_000, ..Default::default() });
    let m = cache_misses(&store, &book, range, &Filter::default(), &chrono::Utc).unwrap();
    assert!((m.extra_usd.unwrap() - sonnet).abs() < 1e-9, "{:?} {sonnet}", m.extra_usd);
    assert_eq!(m.extra_unknown, None);

    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[report("mixed")]).unwrap();
    tx.commit().unwrap();
    let m = cache_misses(&store, &book, range, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((m.misses, m.extra_usd, m.extra_unknown), (2, None, Some(ExtraUnknown::Unsure)), "neither model's price is the rewrite's");
    let opus = cache_misses(&store, &book, range, &only("claude-opus-5-5"), &chrono::Utc).unwrap();
    assert_eq!(opus.misses, 0, "nor is the miss either model's");
    let sonnet_only = cache_misses(&store, &book, range, &only("claude-sonnet-5"), &chrono::Utc).unwrap();
    assert_eq!((sonnet_only.misses, sonnet_only.extra_unknown), (1, None), "the agreeing conversation alone");
}

#[test]
fn a_cache_keeps_the_lifetime_it_was_last_written_with() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let opus = "claude-opus-5-5";
    // a 5-minute cache only read for an hour; its write is older than the hour looked at
    let mut evs = vec![ev("w", t, Tool::ClaudeCode, opus, Some("r"), "/p", 10, 0, 5).cache_write(1_000, 0)];
    evs.extend((1..=15).map(|i| ev(Box::leak(format!("r{i}").into_boxed_str()), t + i * 4 * MIN, Tool::ClaudeCode, opus, Some("r"), "/p", 10, 1_000, 5)));
    evs.extend([
        // a 5-minute cache that ran out, then written again whole for an hour
        ev("x1", t, Tool::ClaudeCode, opus, Some("x"), "/p", 10, 0, 5).cache_write(1_000, 0),
        ev("x2", t + 10 * MIN, Tool::ClaudeCode, opus, Some("x"), "/p", 10, 0, 5).cache_write(2_000, 2_000),
        // the model switched and back: each model has a cache of its own
        ev("m1", t + 55 * MIN, Tool::ClaudeCode, opus, Some("m"), "/p", 10, 0, 5).cache_write(1_000, 0),
        ev("m2", t + 56 * MIN, Tool::ClaudeCode, "claude-sonnet-5-5", Some("m"), "/p", 10, 0, 5).cache_write(2_000, 2_000),
        ev("m3", t + 57 * MIN, Tool::ClaudeCode, opus, Some("m"), "/p", 10, 1_000, 5),
        // a helper request seen only through telemetry, which cannot tell the lifetimes apart
        ev("c1", t + 50 * MIN, Tool::ClaudeCode, opus, Some("c"), "/p", 10, 0, 5).cache_write(3_000, 3_000),
        ev("c2", t + 55 * MIN, Tool::ClaudeCode, "claude-haiku-5-5", Some("c"), "/p", 10, 900, 5).cache_write(500, 0).captured(),
    ]);
    let store = store_with(&evs);
    let live = live_caches(&store, &book, t + 61 * MIN).unwrap();
    let got: Vec<(&str, i64, i64)> = live.iter().map(|c| (c.session_id.as_str(), c.ttl_ms, c.expires_ms)).collect();
    assert_eq!(got, [("m", 5 * MIN, t + 62 * MIN), ("r", 5 * MIN, t + 65 * MIN), ("x", HOUR, t + 70 * MIN), ("c", HOUR, t + 110 * MIN)]);
    assert_eq!((live[0].model.as_str(), live[3].model.as_str()), (opus, opus));
}

#[test]
fn each_account_keeps_its_own_cache_in_one_conversation() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let opus = "claude-opus-5-5";
    let store = store_with(&[
        // A writes for an hour, B for five minutes, then A reads its own cache
        ev("a1", t, Tool::ClaudeCode, opus, Some("aba"), "/p", 10, 0, 5).cache_write(1_000, 1_000),
        ev("b1", t + MIN, Tool::ClaudeCode, opus, Some("aba"), "/p", 10, 0, 5).cache_write(1_000, 0),
        ev("a2", t + 2 * MIN, Tool::ClaudeCode, opus, Some("aba"), "/p", 10, 1_000, 5),
        // B writes for five minutes, A for an hour, then B reads: B's cache runs out five minutes on
        ev("b2", t, Tool::ClaudeCode, opus, Some("bab"), "/p", 10, 0, 5).cache_write(1_000, 0),
        ev("a3", t + MIN, Tool::ClaudeCode, opus, Some("bab"), "/p", 10, 0, 5).cache_write(1_000, 1_000),
        ev("b3", t + 2 * MIN, Tool::ClaudeCode, opus, Some("bab"), "/p", 10, 1_000, 5),
        // both accounts write for an hour: each keeps its own
        ev("a5", t, Tool::ClaudeCode, opus, Some("same"), "/p", 10, 0, 5).cache_write(1_000, 1_000),
        ev("b5", t + MIN, Tool::ClaudeCode, opus, Some("same"), "/p", 10, 0, 5).cache_write(1_000, 1_000),
        ev("a6", t + 2 * MIN, Tool::ClaudeCode, opus, Some("same"), "/p", 10, 1_000, 5),
        // a request no evidence ties to an account borrows no known account's write
        ev("a4", t, Tool::ClaudeCode, opus, Some("unknown"), "/p", 10, 0, 5).cache_write(1_000, 1_000),
        ev("u1", t + 2 * MIN, Tool::ClaudeCode, opus, Some("unknown"), "/p", 10, 1_000, 5),
    ]);
    store
        .conn()
        .execute_batch("UPDATE usage_event SET owner = 'A' WHERE key IN ('a1', 'a2', 'a3', 'a4', 'a5', 'a6'); UPDATE usage_event SET owner = 'B' WHERE key IN ('b1', 'b2', 'b3', 'b5');")
        .unwrap();
    let at = |now: i64| -> Vec<(String, i64, i64)> { live_caches(&store, &book, now).unwrap().into_iter().map(|c| (c.session_id, c.ttl_ms, c.expires_ms)).collect() };
    assert_eq!(at(t + 3 * MIN), [("bab".to_owned(), 5 * MIN, t + 7 * MIN), ("aba".to_owned(), HOUR, t + 62 * MIN), ("same".to_owned(), HOUR, t + 62 * MIN)]);
    assert_eq!(at(t + 8 * MIN), [("aba".to_owned(), HOUR, t + 62 * MIN), ("same".to_owned(), HOUR, t + 62 * MIN)], "B's five minutes ran out");
    let five = live_caches(&store, &book, t + 3 * MIN).unwrap().into_iter().find(|c| c.session_id == "bab").unwrap();
    let price = |tokens: Tokens| book.cost(&CostInput { model: opus, tokens: &tokens, request_input: 1_000, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None }).unwrap().total();
    assert!(close(five.rewrite_usd.unwrap(), price(Tokens { cache_write: 1_000, ..Default::default() })), "priced as B's five-minute cache");
}

#[test]
fn a_cache_is_followed_only_while_the_conversation_is_on_the_account_that_wrote_it() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let opus = "claude-opus-5-5";
    let hour = |e: Ev| e.cache_write(60_000, 60_000);
    let store = store_with(&[
        // A writes an hour's cache, then B answers without one: the next request is B's
        hour(ev("a1", t, Tool::ClaudeCode, opus, Some("switched"), "/p", 10, 0, 5)),
        ev("b1", t + MIN, Tool::ClaudeCode, opus, Some("switched"), "/p", 10, 0, 5),
        // B's first request writes a cache of its own
        hour(ev("a2", t, Tool::ClaudeCode, opus, Some("own"), "/p", 10, 0, 5)),
        ev("b2", t + MIN, Tool::ClaudeCode, opus, Some("own"), "/p", 10, 0, 5).cache_write(1_000, 1_000),
        // a failed request logs nothing and leaves the cache as it was
        hour(ev("a3", t, Tool::ClaudeCode, opus, Some("failed"), "/p", 10, 0, 5)),
        ev("b3", t + MIN, Tool::ClaudeCode, opus, Some("failed"), "/p", 0, 0, 0),
        // back on A, which reads its own cache again
        hour(ev("a4", t, Tool::ClaudeCode, opus, Some("back"), "/p", 10, 0, 5)),
        ev("b4", t + MIN, Tool::ClaudeCode, opus, Some("back"), "/p", 10, 0, 5),
        ev("a5", t + 2 * MIN, Tool::ClaudeCode, opus, Some("back"), "/p", 10, 60_000, 5),
        // a newer request no evidence ties to an account may be another's
        hour(ev("a6", t, Tool::ClaudeCode, opus, Some("unsure"), "/p", 10, 0, 5)),
        ev("u6", t + MIN, Tool::ClaudeCode, opus, Some("unsure"), "/p", 10, 0, 5),
        // no account is known at all: nothing to tell apart
        hour(ev("n1", t, Tool::ClaudeCode, opus, Some("single"), "/p", 10, 0, 5)),
        ev("n2", t + MIN, Tool::ClaudeCode, opus, Some("single"), "/p", 10, 0, 5),
    ]);
    store
        .conn()
        .execute_batch("UPDATE usage_event SET owner = 'A' WHERE key IN ('a1', 'a2', 'a3', 'a4', 'a5', 'a6'); UPDATE usage_event SET owner = 'B' WHERE key IN ('b1', 'b2', 'b3', 'b4');")
        .unwrap();
    let live: Vec<(String, i64, u64)> = live_caches(&store, &book, t + 59 * MIN).unwrap().into_iter().map(|c| (c.session_id, c.expires_ms, c.tokens)).collect();
    assert_eq!(live, [("failed".to_owned(), t + HOUR, 60_000), ("single".to_owned(), t + HOUR, 60_000), ("own".to_owned(), t + MIN + HOUR, 1_000), ("back".to_owned(), t + 2 * MIN + HOUR, 60_000)]);
}

#[test]
fn a_cache_rewrite_is_priced_at_its_own_accounts_lifetime() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let opus = "claude-opus-5-5";
    let mut store = store_with(&[
        ev("a1", t, Tool::ClaudeCode, opus, Some("s"), "/p", 10, 0, 5).cache_write(150_000, 150_000),
        // the other account writes for five minutes in between
        ev("b1", t + MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 10, 0, 5).cache_write(150_000, 0),
        // the request that missed logs no write of its own
        ev("a2", t + 2 * MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 150_000, 0, 5),
    ]);
    store.conn().execute_batch("UPDATE usage_event SET owner = 'A' WHERE key IN ('a1', 'a2'); UPDATE usage_event SET owner = 'B' WHERE key = 'b1';").unwrap();
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[CacheMissReport { session_id: "s".into(), ts_ms: t + 2 * MIN + 30_000, last_miss_ms: Some(t + 2 * MIN), requests: 3, misses: 1, rebuilds: 0, recached_tokens: 100_000, causes: vec![] }]).unwrap();
    tx.commit().unwrap();

    let m = cache_misses(&store, &book, Range { from_ms: t - HOUR, to_ms: t + HOUR }, &Filter::default(), &chrono::Utc).unwrap();
    let price = |tokens: Tokens| book.cost(&CostInput { model: opus, tokens: &tokens, request_input: 150_000, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None }).unwrap().total();
    let hour = price(Tokens { cache_write: 100_000, cache_write_1h: 100_000, ..Default::default() }) - price(Tokens { cache_read: 100_000, ..Default::default() });
    assert!(close(m.extra_usd.unwrap(), hour), "{:?} {hour}", m.extra_usd);
}

#[test]
fn a_switch_to_another_account_is_no_rewrite_after_a_pause() {
    let t = ms(2026, 11, 10, 12, 0);
    let opus = "claude-opus-5-5";
    let store = store_with(&[
        ev("a1", t, Tool::ClaudeCode, opus, Some("s"), "/p", 1, 0, 10).cache_write(60_000, 0),
        // another account writes the same context after a pause: its cache was never warm
        ev("b1", t + 10 * MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 1, 0, 10).cache_write(60_000, 0),
        // the first account back after its five minutes ran out: its own cache written again
        ev("a2", t + 20 * MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 1, 0, 10).cache_write(60_000, 0),
    ]);
    store.conn().execute_batch("UPDATE usage_event SET owner = 'A' WHERE key IN ('a1', 'a2'); UPDATE usage_event SET owner = 'B' WHERE key = 'b1';").unwrap();
    let book = PriceBook::default_book();
    let r = cache_rebuilds(&store.events_between(0, i64::MAX / 2).unwrap(), &book);
    assert_eq!((r.requests, r.tokens), (1, 60_000));
    let tl = session_timeline(&store, &book, Tool::ClaudeCode, "s", 0, i64::MAX / 2, &Filter::default()).unwrap();
    let rewrites: Vec<(u64, Option<i64>)> = tl.requests.iter().map(|q| (q.rewritten, q.pause_ms)).collect();
    assert_eq!(rewrites, [(0, None), (0, None), (60_000, Some(20 * MIN))]);
}

#[test]
fn a_working_day_is_the_middle_of_the_days_first_and_last_requests() {
    let tz = FixedOffset::east_opt(3 * 3600).unwrap();
    let at = |d: u32, h: u32, m: u32| tz.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap().timestamp_millis();
    // Monday 16 November, then four weeks back
    let now = at(16, 10, 0);
    let mut evs = Vec::new();
    let day = |evs: &mut Vec<Ev>, d: u32, from: (u32, u32), to: (u32, u32), n: u32| {
        let (a, b) = (at(d, from.0, from.1), at(d, to.0, to.1));
        for i in 0..n {
            let key: &'static str = Box::leak(format!("d{d}-{i}").into_boxed_str());
            evs.push(ev(key, a + (b - a) * i64::from(i) / i64::from(n - 1), Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "/p", 10, 0, 5));
        }
    };
    // weekdays from about nine to six
    for (d, from, to) in [(2, (9, 5), (18, 0)), (3, (8, 50), (17, 40)), (4, (9, 10), (18, 30)), (5, (9, 0), (18, 10)), (6, (9, 20), (17, 50)), (9, (9, 0), (18, 0))] {
        day(&mut evs, d, from, to, 12);
    }
    // a Saturday, a day with a quick question, and today, which is not over
    day(&mut evs, 7, (13, 0), (23, 0), 20);
    day(&mut evs, 10, (6, 0), (6, 5), 3);
    day(&mut evs, 16, (7, 0), (9, 50), 15);
    // Codex is not Claude's window
    evs.push(ev("x", at(11, 4, 0), Tool::Codex, "gpt-5.6-terra", Some("x"), "/p", 10, 0, 5));
    let store = store_with(&evs);

    let weekdays = [1, 2, 3, 4, 5];
    let w = working_day(&store, now, &tz, &weekdays).unwrap().unwrap();
    // 09:05 to 18:00 spans three windows: 06:00, 11:00 and 16:00, with about three hours in the first and two in the last
    assert_eq!(w, WorkingDay { first_minute: 9 * 60 + 5, last_minute: 18 * 60, days: 6, open_minute: Some(6 * 60), windows: 3 });
    assert_eq!(working_day(&store, now, &tz, &[6, 7]).unwrap(), None, "one Saturday is too few");

    let of = |from: (u32, u32), to: (u32, u32)| {
        let evs: Vec<Ev> = [2, 3, 4, 5, 6].into_iter().flat_map(|d| {
            let mut v = Vec::new();
            day(&mut v, d, from, to, 12);
            v
        }).collect();
        let w = working_day(&store_with(&evs), now, &tz, &weekdays).unwrap().unwrap();
        (w.open_minute, w.windows)
    };
    // a short day is split in two, its reset in the middle
    assert_eq!(of((9, 0), (12, 0)), (Some(5 * 60 + 30), 2));
    // seven hours fit a whole window between an hour at each end
    assert_eq!(of((9, 0), (16, 0)), (Some(5 * 60), 3));
    // a little less does not, as an end would get under an hour
    assert_eq!(of((9, 0), (15, 50)), (Some(7 * 60 + 30), 2));
    // a day that starts just after midnight would open on the day before
    assert_eq!(of((0, 30), (8, 0)), (None, 3));
    // a day under two hours cannot give two windows an hour each, so opening early gains nothing
    for to in [(9, 0), (9, 9), (9, 59), (10, 59)] {
        assert_eq!(of((9, 0), to), (None, 1), "09:00 to {to:?}");
    }
    assert_eq!(of((9, 0), (11, 0)), (Some(5 * 60), 2));
    // a minute off the quarter hour still gives each end an hour
    for (from, to) in [((9, 1), (11, 1)), ((9, 1), (16, 1)), ((9, 7), (11, 7))] {
        let (open, windows) = of(from, to);
        let (first, last) = (i64::from(from.0 * 60 + from.1), i64::from(to.0 * 60 + to.1));
        let open = i64::from(open.unwrap());
        assert!(open + 300 - first >= 60 && last - (open + (i64::from(windows) - 1) * 300) >= 60, "{from:?} to {to:?}: opens at {open}");
    }
}

fn all() -> Range {
    Range { from_ms: 0, to_ms: i64::MAX / 2 }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_fast_window_fills_before_the_reset() {
    let now = ms(2026, 10, 2, 12, 0);
    // 5-hour window, 2 h in, 60 % used = 30 %/h; 40 points left = 80 min < 3 h to the reset
    let f = forecast(now, 60.0, now + 3 * HOUR, 5 * HOUR, None);
    assert_eq!(f.kind, ForecastKind::Fills);
    assert!(close(f.rate_per_hour.unwrap(), 30.0));
    assert_eq!(f.fills_at_ms, Some(now + 80 * MIN));
    assert_eq!(f.basis_minutes, 120);
}

#[test]
fn a_slow_window_is_safe_and_says_where_it_ends() {
    let now = ms(2026, 10, 2, 12, 0);
    // 2 h in, 20 % = 10 %/h; 3 h left → 50 % at the reset
    let f = forecast(now, 20.0, now + 3 * HOUR, 5 * HOUR, None);
    assert_eq!(f.kind, ForecastKind::Safe);
    assert!(close(f.at_reset_pct.unwrap(), 50.0));
}

#[test]
fn the_weekly_pace_includes_idle_hours() {
    let now = ms(2026, 10, 2, 12, 0);
    let week = 7 * 24 * HOUR;
    // 4 days in, 37 % used: 9.25 %/day, 3 days left → 64.75 % at the reset (a burst today does
    // not make it fill tomorrow)
    let f = forecast(now, 37.0, now + 3 * 24 * HOUR, week, None);
    assert_eq!(f.kind, ForecastKind::Safe);
    assert!(close(f.at_reset_pct.unwrap(), 37.0 + 37.0 / 4.0 * 3.0));
}

#[test]
fn an_early_or_unused_window_is_not_extrapolated() {
    let now = ms(2026, 10, 2, 12, 0);
    // 20 minutes into a 5-hour window: under a tenth of it
    assert_eq!(forecast(now, 15.0, now + 4 * HOUR + 40 * MIN, 5 * HOUR, None).kind, ForecastKind::Insufficient);
    let idle = forecast(now, 0.0, now + 2 * HOUR, 5 * HOUR, None);
    assert_eq!(idle.kind, ForecastKind::Idle);
    assert!(close(idle.at_reset_pct.unwrap(), 0.0));
}

#[test]
fn a_reset_the_provider_grants_inside_a_window_restarts_the_pace() {
    let t = ms(2026, 10, 2, 9, 0);
    // 40 % and 45 %, then a reset to 2 % that every later reading confirms
    let reads = [(t, 40.0), (t + 30 * MIN, 45.0), (t + 40 * MIN, 2.0), (t + 55 * MIN, 5.0), (t + 70 * MIN, 6.0)];
    assert_eq!(restarted(&reads), Some(t + 30 * MIN));
    let now = t + 2 * HOUR + 30 * MIN;
    // 2 h since the last reading before the reset, 12 % used: 6 %/h; without it the window's
    // 5 h start would give 2.4 %/h
    let f = forecast(now, 12.0, t + 3 * HOUR, 5 * HOUR, restarted(&reads));
    assert!(close(f.rate_per_hour.unwrap(), 6.0));
    assert_eq!(f.basis_minutes, 120);
    // a pace measured over too short a time since the reset is not trusted either
    assert_eq!(forecast(t + 50 * MIN, 3.0, t + 3 * HOUR, 5 * HOUR, Some(t + 30 * MIN)).kind, ForecastKind::Insufficient);
}

#[test]
fn a_granted_reset_stays_a_reset_when_use_fills_the_window_again() {
    let t = ms(2026, 10, 2, 9, 0);
    let reads = [(t, 100.0), (t + 10 * MIN, 100.0), (t + 30 * MIN, 1.0), (t + 50 * MIN, 2.0), (t + 80 * MIN, 100.0)];
    assert_eq!(restarted(&reads), Some(t + 10 * MIN));
}

#[test]
fn a_delayed_reading_is_not_a_reset() {
    let t = ms(2026, 10, 2, 9, 0);
    // a request that ran for a while reports the limit as it was when it began
    assert_eq!(restarted(&[(t, 40.0), (t + 5 * MIN, 52.0), (t + 6 * MIN, 38.0), (t + 7 * MIN, 53.0), (t + 30 * MIN, 58.0)]), None);
    // a fall seen only in the newest few minutes waits for confirmation
    assert_eq!(restarted(&[(t, 40.0), (t + 30 * MIN, 45.0), (t + 32 * MIN, 1.0), (t + 35 * MIN, 2.0)]), None);
    assert_eq!(restarted(&[(t, 10.0), (t + HOUR, 30.0)]), None);
    assert_eq!(restarted(&[]), None);
}

#[test]
fn sessions_group_by_tool_and_id_and_keep_their_largest_prompt() {
    let t = ms(2026, 9, 10, 9, 0);
    let s = store_with(&[
        ev("a1", t, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", 100, 50_000, 10),
        ev("a2", t + 10 * MIN, Tool::ClaudeCode, "claude-haiku-4-5", Some("s1"), "C:/w/app", 10, 120_000, 5),
        ev("a3", t + 12 * MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/other", 1, 0, 1),
        // same id string from another tool is another session
        ev("b1", t + HOUR, Tool::Codex, "gpt-5.6-terra", Some("s1"), "C:/w/app", 1000, 0, 100),
        ev("c1", t + 2 * HOUR, Tool::Codex, "gpt-5.6-terra", None, "C:/w/app", 5, 0, 5),
    ]);
    let r = sessions(&s, &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    assert_eq!(r.events_without_session, 1);
    assert_eq!(r.sessions.len(), 2);
    let codex = &r.sessions[0]; // newest first
    assert_eq!((codex.tool, codex.totals.events), (Tool::Codex, 1));
    let cl = &r.sessions[1];
    assert_eq!((cl.session_id.as_str(), cl.totals.events), ("s1", 3));
    assert_eq!((cl.started_ms, cl.ended_ms), (t, t + 12 * MIN));
    assert_eq!(cl.project, "app", "the project most requests belong to");
    assert_eq!(cl.max_context, 120_010);
    assert_eq!(cl.models.len(), 2);
    assert!(close(cl.models.iter().map(|m| m.cost_usd).sum::<f64>(), cl.totals.cost_usd));
}

#[test]
fn every_priced_model_is_compared_on_the_same_requests() {
    let t = ms(2026, 9, 10, 9, 0);
    let s = store_with(&[
        // Sonnet 5: 1M input × $2 + 100K output × $10 = $3.00
        ev("p1", t, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 1_000_000, 0, 100_000),
        // no price: left out of the comparison
        ev("u1", t + MIN, Tool::Codex, "codex-auto-review", Some("x"), "C:/w/app", 500, 0, 5),
    ]);
    let c = compare_models(&s, &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    assert_eq!((c.basis_events, c.excluded_events), (1, 1));
    assert!(close(c.actual_cost_usd, 3.0));
    let opus = c.targets.iter().find(|x| x.model == "claude-opus-5").unwrap();
    // Opus 5: 1M × $5 + 100K × $25 = $7.50
    assert!(close(opus.cost_usd, 7.5));
    assert!(close(opus.delta_usd, 4.5));
    let same = c.targets.iter().find(|x| x.model == "claude-sonnet-5").unwrap();
    assert!(close(same.delta_usd, 0.0));
    assert!(c.targets.windows(2).all(|w| w[0].cost_usd <= w[1].cost_usd), "cheapest first");
    // the plan providers' models; other vendors are not offered in the comparison
    let plan_models = PriceBook::default_book().file().models.iter().filter(|m| Provider::parse(&m.provider).is_some()).count();
    assert_eq!(c.targets.len(), plan_models);
    assert!(c.targets.iter().all(|x| x.model != "deepseek-flash"));
}

#[test]
fn context_sizes_are_bucketed_and_long_context_premiums_counted() {
    let t = ms(2026, 9, 10, 9, 0);
    let s = store_with(&[
        ev("k1", t, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 5_000, 0, 1),
        ev("k2", t + MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 1_000, 60_000, 1),
        // over gpt-5.5's 272K threshold
        ev("k3", t + 2 * MIN, Tool::Codex, "gpt-5.5", Some("x"), "C:/w/app", 300_000, 0, 1_000),
    ]);
    let book = PriceBook::default_book();
    let tz = FixedOffset::east_opt(3 * 3600).unwrap();
    let c = context_stats(&s, &book, all(), &Filter::default(), &tz).unwrap();
    assert_eq!(c.requests, 3);
    assert_eq!(c.max, 300_000);
    assert_eq!(c.median, 61_000);
    let counts: Vec<u64> = c.buckets.iter().map(|b| b.requests).collect();
    assert_eq!(counts, vec![1, 0, 1, 0, 0, 1, 0, 0]);
    assert_eq!(c.long_context_requests, 1);
    // gpt-5.5 long tier: input $10 vs $5, output $45 vs $30
    let expected = 300_000.0 * 5.0 / 1e6 + 1_000.0 * 15.0 / 1e6;
    assert!(close(c.long_context_extra_usd, expected), "{}", c.long_context_extra_usd);
    let g = c.by_model.iter().find(|m| m.model == "gpt-5.5").unwrap();
    assert_eq!((g.threshold, g.over_threshold), (Some(272_000), 1));
    assert_eq!(c.daily.len(), 1);
}

#[test]
fn long_context_premium_is_zero_at_the_threshold() {
    let book = PriceBook::default_book();
    let tokens = Tokens { input: 272_000, output: 10, ..Default::default() };
    let at = CostInput { model: "gpt-5.5", tokens: &tokens, request_input: 272_000, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None };
    assert!(!book.is_long_context(&at));
    assert_eq!(book.long_context_premium(&at), Some(0.0));
    assert_eq!(book.long_context_premium(&CostInput { model: "no-such-model", ..at }), None);
}

#[test]
fn context_stats_reports_effective_later_long_context_threshold() {
    let mut file = tracker_core::pricing::bundled();
    file.models.iter_mut().find(|m| m.id == "gpt-5.4").unwrap().later = serde_json::from_value(serde_json::json!([
        { "from": "2026-06-01", "input": 4, "output": 20, "long_context": { "threshold": 400000, "input": 8, "output": 30 } }
    ]))
    .unwrap();
    let book = PriceBook::from_file(file).unwrap();
    let tz = FixedOffset::east_opt(0).unwrap();
    let before = ms(2026, 5, 15, 10, 0);
    let after = ms(2026, 6, 15, 10, 0);
    let s = store_with(&[
        ev("b1", before, Tool::Codex, "gpt-5.4", Some("s1"), "/w", 300_000, 0, 100),
        ev("a1", after, Tool::Codex, "gpt-5.4", Some("s2"), "/w", 300_000, 0, 100),
    ]);

    let c_before = context_stats(&s, &book, Range { from_ms: before - HOUR, to_ms: before + HOUR }, &Filter::default(), &tz).unwrap();
    assert_eq!(c_before.by_model[0].threshold, Some(272_000));
    assert_eq!(c_before.by_model[0].over_threshold, 1);

    let c_after = context_stats(&s, &book, Range { from_ms: after - HOUR, to_ms: after + HOUR }, &Filter::default(), &tz).unwrap();
    assert_eq!(c_after.by_model[0].threshold, Some(400_000));
    assert_eq!(c_after.by_model[0].over_threshold, 0);
}

#[test]
fn plan_value_runs_a_daily_total_per_provider() {
    let tz = FixedOffset::east_opt(3 * 3600).unwrap();
    let d1 = tz.with_ymd_and_hms(2026, 9, 10, 10, 0, 0).unwrap().timestamp_millis();
    let d3 = tz.with_ymd_and_hms(2026, 9, 12, 10, 0, 0).unwrap().timestamp_millis();
    let s = store_with(&[
        ev("v1", d1, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 1_000_000, 0, 0),
        ev("v2", d3, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 500_000, 0, 0),
        // under the 272K long-context threshold: 200K × $2
        ev("v3", d3, Tool::Codex, "gpt-5.6-terra", Some("x"), "C:/w/app", 200_000, 0, 0),
        // Claude Code sent to another vendor's model goes through no Claude plan
        ev("v4", d1, Tool::ClaudeCode, "glm-5.1", Some("g"), "C:/w/app", 1_000_000, 0, 0),
    ]);
    let from = tz.with_ymd_and_hms(2026, 9, 10, 0, 0, 0).unwrap().timestamp_millis();
    let to = tz.with_ymd_and_hms(2026, 9, 13, 0, 0, 0).unwrap().timestamp_millis();
    let v = plan_value(&s, &PriceBook::default_book(), Range { from_ms: from, to_ms: to }, &tz).unwrap();
    assert_eq!(v.dates, vec!["2026-09-10", "2026-09-11", "2026-09-12"]);
    let a = v.providers.iter().find(|p| p.provider == Provider::Anthropic).unwrap();
    assert!(close(a.cost_usd, 3.0));
    assert_eq!(a.cumulative.len(), 3);
    assert!(close(a.cumulative[0], 2.0) && close(a.cumulative[1], 2.0) && close(a.cumulative[2], 3.0));
    let o = v.providers.iter().find(|p| p.provider == Provider::OpenAI).unwrap();
    assert!(close(o.cost_usd, 0.4));
    assert!(a.accounts.is_empty() && o.accounts.is_empty(), "one account each: no split");
}

#[test]
fn a_long_plan_value_range_keeps_its_newest_days_and_the_whole_total() {
    let tz = FixedOffset::east_opt(3 * 3600).unwrap();
    let from = tz.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap().timestamp_millis();
    let to = tz.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap().timestamp_millis();
    let s = store_with(&[
        // before the days shown: part of the first day's running total
        ev("o1", from + HOUR, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 1_000_000, 0, 0),
        ev("o2", to - HOUR, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 500_000, 0, 0),
    ]);
    let v = plan_value(&s, &PriceBook::default_book(), Range { from_ms: from, to_ms: to }, &tz).unwrap();
    assert_eq!(v.dates.len(), 401);
    assert_eq!(v.dates.last().map(String::as_str), Some("2026-05-31"));
    let a = &v.providers[0];
    assert!(close(a.cost_usd, 3.0));
    assert!(close(a.cumulative[0], 2.0) && close(*a.cumulative.last().unwrap(), a.cost_usd));
}

#[test]
fn branches_are_per_project_and_requests_without_one_are_kept_apart() {
    let t = ms(2026, 9, 10, 9, 0);
    let s = store_with(&[
        ev("b1", t, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", 1_000_000, 0, 0).branch("main"),
        ev("b2", t + MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", 500_000, 0, 0).branch("main"),
        ev("b3", t + 2 * MIN, Tool::Codex, "gpt-5.6-terra", Some("x1"), "C:/w/app", 100_000, 0, 0).branch("feature/login"),
        // the same branch name in another project is another branch
        ev("b4", t + 3 * MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s2"), "C:/w/site", 10, 0, 0).branch("main"),
        ev("b5", t + 4 * MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s3"), "C:/w/app", 10, 0, 0),
    ]);
    let b = branches(&s, &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    assert_eq!((b.events_with_branch, b.events_without_branch), (4, 1));
    assert_eq!(b.rows.len(), 4);
    let main = &b.rows[0]; // most expensive first: 1.5M Sonnet input = $3
    assert_eq!((main.project.as_str(), main.branch.as_deref(), main.totals.events, main.sessions), ("app", Some("main"), 2, 1));
    assert!(close(main.totals.cost_usd, 3.0));
    assert_eq!((main.first_ms, main.last_ms), (t, t + MIN));
    assert!(b.rows.iter().any(|r| r.project == "site" && r.branch.as_deref() == Some("main")));
    assert!(b.rows.iter().any(|r| r.project == "app" && r.branch.is_none()));
    let codex = b.rows.iter().find(|r| r.branch.as_deref() == Some("feature/login")).unwrap();
    assert_eq!(codex.tools, vec![Tool::Codex]);
}

/// (key, time, tool, name, subagent, failed)
type Call<'a> = (&'a str, i64, Tool, &'a str, Option<&'a str>, Option<bool>);

fn add_calls(store: &mut Store, calls: &[Call]) {
    let rows: Vec<ToolCall> = calls
        .iter()
        .map(|(key, ts, tool, name, agent, failed)| ToolCall {
            key: (*key).into(),
            ts_ms: *ts,
            tool: *tool,
            session_id: Some("s1".into()),
            project_path: Some("C:/w/app".into()),
            agent: agent.map(Into::into),
            name: (*name).into(),
            failed: *failed,
            turn: None,
            request: None,
        })
        .collect();
    let mut tx = store.transaction().unwrap();
    tx.upsert_tool_calls(&rows).unwrap();
    tx.commit().unwrap();
}

#[test]
fn subagent_share_and_tool_calls_are_counted() {
    let t = ms(2026, 9, 10, 9, 0);
    let mut s = store_with(&[
        ev("m1", t, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", 1_000_000, 0, 0),
        ev("a1", t + MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", 500_000, 0, 0).agent("Explore", "agent-1"),
        ev("a2", t + 2 * MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", 500_000, 0, 0).agent("Explore", "agent-2"),
        ev("g1", t + 3 * MIN, Tool::Codex, "codex-auto-review", Some("x1"), "C:/w/app", 100, 0, 0).agent("guardian", "x2"),
    ]);
    add_calls(
        &mut s,
        &[
            ("c1", t, Tool::ClaudeCode, "Bash", None, Some(true)),
            ("c2", t, Tool::ClaudeCode, "Bash", None, Some(false)),
            ("c3", t, Tool::ClaudeCode, "Bash", None, None),
            ("c4", t + MIN, Tool::ClaudeCode, "Grep", Some("Explore"), Some(false)),
            ("c5", t + 3 * MIN, Tool::Codex, "shell", None, Some(false)),
        ],
    );
    let r = agents_tools(&s, &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    let main = &r.agents[0];
    assert_eq!((main.tool, main.agent.as_deref(), main.totals.events, main.runs), (Tool::ClaudeCode, None, 1, 0));
    let explore = &r.agents[1];
    assert_eq!((explore.agent.as_deref(), explore.totals.events, explore.runs, explore.sessions), (Some("Explore"), 2, 2, 1));
    assert!(close(explore.totals.cost_usd, 2.0));
    assert!(r.agents.iter().any(|a| a.tool == Tool::Codex && a.agent.as_deref() == Some("guardian")));
    assert_eq!(r.tool_calls, 5);
    let bash = &r.tools[0];
    assert_eq!((bash.name.as_str(), bash.calls, bash.known, bash.failed, bash.by_subagents), ("Bash", 3, 2, 1, 0));
    let grep = r.tools.iter().find(|x| x.name == "Grep").unwrap();
    assert_eq!(grep.by_subagents, 1);

    // a model filter keeps the calls of the sessions that used the model
    let f = Filter { models: vec!["gpt-5.6-terra".into()], ..Default::default() };
    let r = agents_tools(&s, &PriceBook::default_book(), all(), &f).unwrap();
    assert_eq!((r.tool_calls, r.filtered_by_session), (0, true));
    let f = Filter { tools: vec![Tool::Codex], ..Default::default() };
    assert_eq!(agents_tools(&s, &PriceBook::default_book(), all(), &f).unwrap().tool_calls, 1);
}

#[test]
fn subagent_cache_separates_runs_and_the_main_request_after_each_run() {
    let t = ms(2026, 9, 10, 9, 0);
    let cc = |key, at, input, read, write| ev(key, at, Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", input, read, 10).cache_write(write, 0);
    let s = store_with(&[
        cc("m1", t, 1000, 0, 0),
        cc("a1", t + MIN, 0, 600, 400).agent("Explore", "agent-1"),
        cc("a2", t + 2 * MIN, 0, 900, 100).agent("Explore", "agent-1"),
        cc("m2", t + 3 * MIN, 950, 50, 0),
        cc("m3", t + 4 * MIN, 0, 1000, 0),
        cc("b1", t + 5 * MIN, 0, 0, 3000).agent("general-purpose", "agent-2"),
        ev("m4", t, Tool::ClaudeCode, "claude-sonnet-5", Some("s2"), "C:/w/app", 0, 500, 10),
        ev("p1", ms(2026, 9, 9, 12, 0), Tool::ClaudeCode, "claude-sonnet-5", Some("s0"), "C:/w/app", 100, 300, 10).agent("Explore", "agent-0"),
    ]);
    let day = Range { from_ms: ms(2026, 9, 10, 0, 0), to_ms: ms(2026, 9, 11, 0, 0) };
    let r = subagent_cache(&s, &PriceBook::default_book(), day, &Filter::default(), &FixedOffset::east_opt(0).unwrap()).unwrap();
    assert_eq!((r.runs, r.sessions), (2, 1));
    assert_eq!((r.main.events, r.subagents.events), (4, 3));
    assert_eq!(r.first, PromptShare { requests: 2, prompt: 4000, cache_read: 600 });
    assert_eq!(r.main_after_run, PromptShare { requests: 1, prompt: 1000, cache_read: 50 });
    assert_eq!(r.main_other, PromptShare { requests: 2, prompt: 2000, cache_read: 1000 });
    assert_eq!(r.previous_subagents, PromptShare { requests: 1, prompt: 400, cache_read: 300 });
    assert_eq!(r.previous_main.requests, 0);
    let rows: Vec<_> = r.rows.iter().map(|x| (x.agent.as_deref(), x.runs, x.totals.events)).collect();
    assert_eq!(rows, vec![(None, 0, 4), (Some("general-purpose"), 1, 1), (Some("Explore"), 1, 2)]);
    assert!(r.subagents.cost.cache_write > 0.0);
}

fn tip_kinds(t: &Tips) -> Vec<String> {
    t.tips.iter().map(|x| serde_json::to_value(x).unwrap()["kind"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_context_rewritten_after_the_cache_expired_is_priced_against_a_warm_read() {
    let t = ms(2026, 9, 10, 9, 0);
    // Opus 5.5: 1-hour write $8, read $0.20 per 1M
    let rebuild = |key, at| ev(key, at, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 20_000, 10).cache_write(80_000, 80_000);
    let s = store_with(&[
        ev("r0", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 0, 10).cache_write(100_000, 100_000),
        rebuild("r1", t + 2 * HOUR),
        ev("r2", t + 2 * HOUR + 5 * MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 100_000, 10).cache_write(500, 500),
        rebuild("r3", t + 4 * HOUR),
        rebuild("r4", t + 6 * HOUR),
        // 20 minutes: the 1-hour cache was still there, whatever caused this write
        rebuild("r5", t + 6 * HOUR + 20 * MIN),
        // another model has its own cache
        ev("r6", t + 9 * HOUR, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 1, 20_000, 10).cache_write(80_000, 80_000),
    ]);
    let book = PriceBook::default_book();
    let evs = s.events_between(0, i64::MAX / 2).unwrap();
    let r = cache_rebuilds(&evs, &book);
    assert_eq!((r.requests, r.sessions, r.tokens), (3, 1, 240_000));
    assert!(close(r.extra_usd, 3.0 * 80_000.0 * (8.0 - 0.2) / 1e6), "{}", r.extra_usd);
    // a period that begins with a rebuild still measures it against the request before the period
    let later = Range { from_ms: t + 2 * HOUR, to_ms: t + 7 * HOUR };
    let t = tips(&s, &book, all(), &Filter::default()).unwrap();
    assert_eq!(tip_kinds(&t), vec!["cache_rebuild"]);
    assert_eq!(tip_kinds(&tips(&s, &book, later, &Filter::default()).unwrap()), vec!["cache_rebuild"]);
}

#[test]
fn only_the_context_cached_before_counts_as_rebuilt() {
    let t = ms(2026, 9, 10, 9, 0);
    let s = store_with(&[
        // 100K cached (1-hour writes)
        ev("p0", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 0, 10).cache_write(100_000, 100_000),
        // an advisor on another model in between has its own cache
        ev("p0a", t + MIN, Tool::ClaudeCode, "claude-fable-5-1", Some("s"), "C:/w/app", 30_000, 0, 1_000),
        // two hours later 200K, all written: only the earlier 100K was warm
        ev("p1", t + 2 * HOUR, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 0, 10).cache_write(200_000, 200_000),
        // a pasted 150K document on top of a 10K cached prompt is new content, not a rebuild
        ev("q0", t, Tool::ClaudeCode, "claude-opus-5-5", Some("q"), "C:/w/app", 1, 0, 10).cache_write(10_000, 10_000),
        ev("q1", t + 2 * HOUR, Tool::ClaudeCode, "claude-opus-5-5", Some("q"), "C:/w/app", 1, 0, 10).cache_write(160_000, 160_000),
    ]);
    let evs = s.events_between(0, i64::MAX / 2).unwrap();
    let r = cache_rebuilds(&evs, &PriceBook::default_book());
    assert_eq!((r.requests, r.sessions, r.tokens), (1, 1, 100_000));
    // Opus 5.5: 1-hour write $8, read $0.20 per 1M
    assert!(close(r.extra_usd, 100_000.0 * (8.0 - 0.2) / 1e6), "{}", r.extra_usd);
}

#[test]
fn price_tier_surcharges_are_measured_against_the_standard_rate() {
    let t = ms(2026, 9, 10, 9, 0);
    let s = store_with(&[
        // gpt-5.5 over 272K: +$1.515 (see the context test)
        ev("l1", t, Tool::Codex, "gpt-5.5", Some("x"), "C:/w/app", 300_000, 0, 1_000),
        // Opus 5.5 fast mode doubles the price: 1M input $8 instead of $4
        ev("f1", t + MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1_000_000, 0, 0).speed("fast"),
        ev("f2", t + 2 * MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 10, 0, 0).speed("standard"),
    ]);
    let r = tips(&s, &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    assert_eq!(tip_kinds(&r), vec!["fast_mode", "long_context"], "largest amount first");
    match &r.tips[0] {
        Tip::FastMode { requests, extra_usd, .. } => assert!(*requests == 1 && close(*extra_usd, 4.0)),
        other => panic!("{other:?}"),
    }
    match &r.tips[1] {
        Tip::LongContext { requests, extra_usd, models, .. } => {
            assert_eq!((*requests, models.as_slice()), (1, ["gpt-5.5".to_string()].as_slice()));
            assert!(close(*extra_usd, 300_000.0 * 5.0 / 1e6 + 1_000.0 * 15.0 / 1e6));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn surcharges_on_the_same_request_add_up_once() {
    let t = ms(2026, 9, 10, 9, 0);
    // 1M input on Opus 5.5: $4 standard, x2 in fast mode, x1.1 kept in the US: $8.80
    let s = store_with(&[ev("fg", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1_000_000, 0, 0).speed("fast").geo("us")]);
    let r = tips(&s, &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    let extra = |k: &str| r.tips.iter().map(|x| serde_json::to_value(x).unwrap()).find(|v| v["kind"] == k).map(|v| v["extra_usd"].as_f64().unwrap()).unwrap();
    // each alone: $4.40 without fast mode, $0.80 without the US
    assert!(close(extra("fast_mode"), 4.4) && close(extra("residency"), 0.8), "{:?}", r.tips);
    // together the request would have cost $4, so $4.80 was avoidable, not $5.20
    assert!(close(r.avoidable_usd, 4.8), "{}", r.avoidable_usd);
}

#[test]
fn a_rebuild_is_not_taken_off_another_request_logged_in_the_same_millisecond() {
    let t = ms(2026, 9, 10, 9, 0);
    let mut evs = vec![ev("m0", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 0, 10).cache_write(100_000, 100_000)];
    for (i, (main, sub, advisor)) in [("m1", "m1s", "cc:m1:claude-opus-5-5"), ("m2", "m2s", "cc:m2:claude-opus-5-5"), ("m3", "m3s", "cc:m3:claude-opus-5-5")].into_iter().enumerate() {
        let at = t + 2 * (i as i64 + 1) * HOUR;
        evs.push(ev(main, at, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 20_000, 10).cache_write(80_000, 80_000));
        // a subagent and a same-model advisor at the same moment wrote nothing to the cache
        evs.push(ev(sub, at, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 5_000, 0, 10).agent("Explore", "x"));
        evs.push(ev(advisor, at, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 30_000, 0, 1_000));
    }
    let r = tips(&store_with(&evs), &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    assert_eq!(tip_kinds(&r), vec!["cache_rebuild"]);
    // Opus 5.5: 1-hour write $8, read $0.20 per 1M; only the main requests rebuilt
    assert!(close(r.avoidable_usd, 3.0 * 80_000.0 * (8.0 - 0.2) / 1e6), "{}", r.avoidable_usd);
}

#[test]
fn a_rebuild_is_not_taken_off_a_request_of_the_same_thread_in_the_same_millisecond() {
    let t = ms(2026, 9, 10, 9, 0);
    let mut evs = vec![ev("m0", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 0, 10).cache_write(100_000, 100_000)];
    for (i, key) in ["m1", "m2", "m3"].into_iter().enumerate() {
        evs.push(ev(key, t + 2 * (i as i64 + 1) * HOUR, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 20_000, 10).cache_write(80_000, 80_000));
    }
    // another request of the same conversation, model and thread, logged in the same millisecond
    evs.push(ev("m3b", t + 6 * HOUR, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 20_000, 10).cache_write(80_000, 80_000));
    let r = tips(&store_with(&evs), &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    assert_eq!(tip_kinds(&r), vec!["cache_rebuild"]);
    assert!(close(r.avoidable_usd, 3.0 * 80_000.0 * (8.0 - 0.2) / 1e6), "{}", r.avoidable_usd);
}

#[test]
fn small_amounts_and_rare_tool_errors_make_no_tip() {
    let t = ms(2026, 9, 10, 9, 0);
    let mut evs = vec![
        // fast mode worth $0.000004: real but not worth a tip
        ev("f1", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 1, 0, 0).speed("fast"),
    ];
    // $40 of ordinary use
    evs.push(ev("n1", t + MIN, Tool::ClaudeCode, "claude-opus-5-5", Some("s"), "C:/w/app", 10_000_000, 0, 0));
    let mut s = store_with(&evs);
    let mut calls = Vec::new();
    let names = ["Read", "Bash", "Odd"];
    for i in 0..40 {
        // Read: 2 of 20 fail (10 %); Bash: 6 of 20 fail (30 %); Odd: 5 of 5 fail (too few calls)
        let (name, failed) = if i < 20 { (names[0], i < 2) } else { (names[1], i < 26) };
        calls.push((format!("k{i}"), name, failed));
    }
    for i in 0..5 {
        calls.push((format!("o{i}"), names[2], true));
    }
    let rows: Vec<Call> =
        calls.iter().map(|(k, n, f)| (k.as_str(), t, Tool::ClaudeCode, *n, None, Some(*f))).collect();
    add_calls(&mut s, &rows);
    let r = tips(&s, &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    assert_eq!(tip_kinds(&r), vec!["tool_errors"]);
    match &r.tips[0] {
        Tip::ToolErrors { name, calls, known, failed, rate_pct, .. } => assert_eq!((name.as_str(), *calls, *known, *failed, *rate_pct), ("Bash", 20, 20, 6, 30.0)),
        other => panic!("{other:?}"),
    }
    assert_eq!(r.tool_calls, 45);
}

#[test]
fn large_prompts_are_reported_when_they_carry_most_of_the_cost() {
    let t = ms(2026, 9, 10, 9, 0);
    let keys: Vec<String> = (0..25).map(|i| format!("g{i}")).collect();
    let mut evs: Vec<Ev> =
        keys.iter().enumerate().map(|(i, k)| ev(k.clone().leak(), t + i as i64 * MIN, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 150_000, 0, 0)).collect();
    evs.push(ev("small", t + HOUR, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "C:/w/app", 1_000, 0, 0));
    let r = tips(&store_with(&evs), &PriceBook::default_book(), all(), &Filter::default()).unwrap();
    match &r.tips[..] {
        [Tip::LargeContexts { requests, cost_share_pct, threshold, .. }] => {
            assert_eq!((*requests, *threshold), (25, 100_000));
            assert!(*cost_share_pct > 99.0);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_day_is_split_by_local_hour_with_its_sessions_and_limit_peaks() {
    let tz = FixedOffset::east_opt(3 * 3600).unwrap();
    let at = |d: u32, h: u32, m: u32| tz.with_ymd_and_hms(2026, 9, d, h, m, 0).unwrap().timestamp_millis();
    let mut s = store_with(&[
        // 23:50 the evening before: another day
        ev("d0", at(9, 23, 50), Tool::ClaudeCode, "claude-sonnet-5", Some("s0"), "C:/w/app", 1_000, 0, 0),
        ev("d1", at(10, 0, 10), Tool::ClaudeCode, "claude-sonnet-5", Some("s1"), "C:/w/app", 1_000_000, 0, 0),
        ev("d2", at(10, 0, 40), Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "C:/w/app", 10, 0, 0),
        ev("d3", at(10, 14, 5), Tool::Codex, "gpt-5.6-terra", Some("x1"), "C:/w/site", 100, 0, 0),
    ]);
    let snap = |ts: i64, window: &str, used: f64| LimitSnapshot {
        ts_ms: ts,
        provider: Provider::Anthropic,
        tool: Tool::ClaudeCode,
        account: None,
        limit_id: String::new(),
        window: window.into(),
        used_pct: Some(used),
        resets_at: None,
        status: None,
        plan: None,
        source: "test".into(),
        accuracy: Accuracy::Exact,
    };
    let mut tx = s.transaction().unwrap();
    tx.insert_limits(&[snap(at(10, 1, 0), "five_hour", 30.0), snap(at(10, 3, 0), "five_hour", 72.0), snap(at(10, 3, 0), "seven_day", 41.0), snap(at(11, 9, 0), "five_hour", 99.0)]).unwrap();
    // a status line showing the night before's window again after it reset
    tx.insert_limits(&[LimitSnapshot { resets_at: Some(at(10, 0, 30) / 1000), ..snap(at(10, 0, 50), "five_hour", 85.0) }]).unwrap();
    // Antigravity's two pools fill apart
    let pool = |ts: i64, limit_id: &str, used: f64| LimitSnapshot { provider: Provider::Google, tool: Tool::Antigravity, limit_id: limit_id.into(), ..snap(ts, "five_hour", used) };
    tx.insert_limits(&[pool(at(10, 10, 0), "gemini", 20.0), pool(at(10, 15, 0), "3p", 100.0)]).unwrap();
    tx.commit().unwrap();

    let date = chrono::NaiveDate::from_ymd_opt(2026, 9, 10).unwrap();
    let d = day_detail(&s, &PriceBook::default_book(), date, &Filter::default(), &tz).unwrap();
    assert_eq!(d.date, "2026-09-10");
    assert_eq!(d.totals.events, 3);
    assert_eq!(d.hourly.len(), 24);
    assert_eq!((d.hourly[0].events, d.hourly[14].events, d.hourly[23].events), (2, 1, 0));
    assert_eq!(d.hourly[0].by_tool["claude_code"], 1_000_010);
    assert_eq!(d.sessions, 2);
    assert_eq!((d.first_ms, d.last_ms), (Some(at(10, 0, 10)), Some(at(10, 14, 5))));
    assert_eq!(d.by_model[0].key, "claude-sonnet-5", "most expensive first");
    assert_eq!(d.by_project.len(), 2);
    let peaks = |d: &tracker_core::insights::DayDetail| d.limit_peaks.iter().map(|p| (p.provider, p.limit_id.clone(), p.window.clone(), p.peak_pct)).collect::<Vec<_>>();
    let all = [
        (Provider::Anthropic, String::new(), "five_hour".to_owned(), 72.0),
        (Provider::Anthropic, String::new(), "seven_day".to_owned(), 41.0),
        (Provider::Google, "3p".to_owned(), "five_hour".to_owned(), 100.0),
        (Provider::Google, "gemini".to_owned(), "five_hour".to_owned(), 20.0),
    ];
    assert_eq!(peaks(&d), all);
    // a filter narrows the day like every other view, its limits too
    let only_codex = Filter { tools: vec![Tool::Codex], ..Default::default() };
    let codex = day_detail(&s, &PriceBook::default_book(), date, &only_codex, &tz).unwrap();
    assert_eq!((codex.totals.events, peaks(&codex)), (1, vec![]));
    let desktop = Filter { tools: vec![Tool::ClaudeDesktop], ..Default::default() };
    assert_eq!(peaks(&day_detail(&s, &PriceBook::default_book(), date, &desktop, &tz).unwrap()), all[..2], "Claude's plan limits cover the desktop app too");
}

#[test]
fn a_session_timeline_marks_rebuilt_caches_compactions_subagents_and_failed_calls() {
    let t0 = ms(2026, 10, 2, 9, 0);
    let m = |n: i64| t0 + n * 60_000;
    let mut store = store_with(&[
        ev("t1", m(0), Tool::ClaudeCode, "claude-sonnet-4-6", Some("s1"), "C:/w/app", 0, 0, 100).cache_write(30_000, 0),
        ev("t2", m(1), Tool::ClaudeCode, "claude-sonnet-4-6", Some("s1"), "C:/w/app", 0, 30_000, 100).cache_write(30_000, 0),
        ev("t3", m(2), Tool::ClaudeCode, "claude-sonnet-4-6", Some("s1"), "C:/w/app", 10_000, 0, 100).agent("general-purpose", "a1"),
        // 18 minutes later only the shared start is still cached
        ev("t4", m(20), Tool::ClaudeCode, "claude-sonnet-4-6", Some("s1"), "C:/w/app", 0, 5_000, 100).cache_write(65_000, 0),
        ev("t5", m(21), Tool::ClaudeCode, "claude-sonnet-4-6", Some("s1"), "C:/w/app", 20_000, 0, 100),
        ev("other", m(3), Tool::ClaudeCode, "claude-sonnet-4-6", Some("s2"), "C:/w/app", 50_000, 0, 100),
    ]);
    let calls: Vec<ToolCall> = [("c1", m(1), "Bash", Some(true)), ("c2", m(2), "Read", Some(false)), ("c3", m(2), "Read", None)]
        .iter()
        .map(|(key, ts, name, failed)| ToolCall {
            key: (*key).into(),
            ts_ms: *ts,
            tool: Tool::ClaudeCode,
            session_id: Some(if *key == "c3" { "s2" } else { "s1" }.into()),
            project_path: Some("C:/w/app".into()),
            agent: None,
            name: (*name).into(),
            failed: *failed,
            turn: None,
            request: None,
        })
        .collect();
    let mut tx = store.transaction().unwrap();
    tx.upsert_tool_calls(&calls).unwrap();
    tx.commit().unwrap();

    let t = session_timeline(&store, &PriceBook::default_book(), Tool::ClaudeCode, "s1", m(0), m(21), &Filter::default()).unwrap();
    let contexts: Vec<u64> = t.requests.iter().map(|r| r.context).collect();
    assert_eq!(contexts, [30_000, 60_000, 10_000, 70_000, 20_000], "only this session, oldest first");
    assert_eq!(t.requests[2].agent.as_deref(), Some("general-purpose"));
    let rewritten: Vec<u64> = t.requests.iter().map(|r| r.rewritten).collect();
    assert_eq!(rewritten, [0, 0, 0, 55_000, 0], "the main conversation's cache, rebuilt after the pause");
    assert_eq!(t.requests[3].pause_ms, Some(19 * MIN), "measured from the main conversation, not the subagent");
    assert_eq!(t.requests[2].thread.as_deref(), Some("a1"));
    let extra = t.requests[3].rewrite_extra_usd.unwrap();
    assert!(extra > 0.0 && t.requests.iter().filter(|r| r.rewrite_extra_usd.is_some()).count() == 1, "{extra}");
    let compacted: Vec<bool> = t.requests.iter().map(|r| r.compacted).collect();
    assert_eq!(compacted, [false, false, false, false, true], "the subagent's small prompt is not a compaction");
    assert!(t.requests.iter().all(|r| r.cost_usd.is_some()));
    let calls: Vec<(&str, Option<bool>)> = t.calls.iter().map(|c| (c.name.as_str(), c.failed)).collect();
    assert_eq!(calls, [("Bash", Some(true)), ("Read", Some(false))]);

    // a period that begins with the rebuild still finds it from the request before the period
    let later = session_timeline(&store, &PriceBook::default_book(), Tool::ClaudeCode, "s1", m(20), m(21), &Filter::default()).unwrap();
    assert_eq!(later.requests.iter().map(|r| (r.rewritten, r.pause_ms)).collect::<Vec<_>>(), [(55_000, Some(19 * MIN)), (0, None)]);
}

#[test]
fn a_session_timeline_keeps_the_filter_of_the_session_list() {
    let m = |n: i64| ms(2026, 10, 2, 9, 0) + n * MIN;
    let mut store = store_with(&[
        ev("a1", m(0), Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "C:/w/app", 1_000, 0, 100),
        ev("b1", m(1), Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "C:/w/app", 2_000, 0, 100),
        ev("a2", m(2), Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "C:/w/app", 3_000, 0, 100),
    ]);
    let calls: Vec<ToolCall> = [("c1", m(0) + 1_000), ("c2", m(1) + 1_000), ("c3", m(2) + 1_000)]
        .iter()
        .map(|(key, ts)| ToolCall {
            key: (*key).into(),
            ts_ms: *ts,
            tool: Tool::ClaudeCode,
            session_id: Some("s1".into()),
            project_path: Some("C:/w/app".into()),
            agent: None,
            name: (*key).into(),
            failed: None,
            turn: None,
            request: None,
        })
        .collect();
    let mut tx = store.transaction().unwrap();
    tx.upsert_tool_calls(&calls).unwrap();
    tx.commit().unwrap();

    let book = PriceBook::default_book();
    let only = Filter { models: vec!["claude-sonnet-5-5".into()], ..Default::default() };
    let t = session_timeline(&store, &book, Tool::ClaudeCode, "s1", m(0), m(3), &only).unwrap();
    let contexts: Vec<u64> = t.requests.iter().map(|r| r.context).collect();
    assert_eq!(contexts, [1_000, 3_000], "the other model's request in between stays out");
    assert!(t.calls.is_empty() && t.calls_hidden, "a call records no request, so none is guessed for the filter");

    let all = session_timeline(&store, &book, Tool::ClaudeCode, "s1", m(0), m(3), &Filter::default()).unwrap();
    assert_eq!((all.requests.len(), all.calls.len(), all.calls_hidden), (3, 3, false));
    let opus = Filter { models: vec!["claude-opus-5-5".into()], ..Default::default() };
    assert!(session_timeline(&store, &book, Tool::ClaudeCode, "s1", m(0), m(3), &opus).unwrap().calls_hidden);
}

#[test]
fn a_compaction_keeps_the_context_before_it_when_a_filter_hides_that_request() {
    let m = |n: i64| ms(2026, 10, 2, 9, 0) + n * MIN;
    let store = store_with(&[
        ev("a", m(0), Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "C:/w/app", 10_000, 0, 100),
        ev("b", m(1), Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "C:/w/app", 80_000, 0, 100),
        ev("c", m(2), Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "C:/w/app", 20_000, 0, 100),
    ]);
    let sonnet = Filter { models: vec!["claude-sonnet-5-5".into()], ..Default::default() };
    let t = session_timeline(&store, &PriceBook::default_book(), Tool::ClaudeCode, "s1", m(0), m(2), &sonnet).unwrap();
    let last = t.requests.last().unwrap();
    assert!(last.compacted);
    assert_eq!(last.compacted_from, Some(80_000), "the hidden request before it, not the visible 10K");
}

/// Another group's message that began before the row and sent a tool call inside the row's span.
fn a_call_from_before_the_row() -> (Store, i64, i64) {
    let t = ms(2026, 10, 2, 9, 0);
    let s = 1_000;
    let mut store = store_with(&[
        ev("b1", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "C:/w/app", 1_000, 0, 100),
        ev("a1", t + 10 * s, Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "C:/w/app", 2_000, 0, 100),
        ev("a2", t + 30 * s, Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "C:/w/app", 3_000, 0, 100),
        ev("b2", t + 60 * s, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "C:/w/app", 4_000, 0, 100),
    ]);
    let call = ToolCall {
        key: "b1-read".into(),
        ts_ms: t + 20 * s,
        tool: Tool::ClaudeCode,
        session_id: Some("s1".into()),
        project_path: Some("C:/w/app".into()),
        agent: None,
        name: "Read".into(),
        failed: Some(true),
        turn: None,
        request: None,
    };
    let mut tx = store.transaction().unwrap();
    tx.upsert_tool_calls(&[call]).unwrap();
    tx.commit().unwrap();
    store.conn().execute_batch("UPDATE usage_event SET owner = 'b' WHERE key IN ('b1', 'b2'); UPDATE usage_event SET owner = 'a' WHERE key IN ('a1', 'a2');").unwrap();
    // the filtered row starts at a1 and ends at a2, as the session list gives it
    (store, t + 10 * s, t + 30 * s)
}

#[test]
fn a_call_from_a_message_that_began_before_the_row_is_not_shown_for_the_model() {
    let (store, from, to) = a_call_from_before_the_row();
    let book = PriceBook::default_book();
    let sonnet = Filter { models: vec!["claude-sonnet-5-5".into()], ..Default::default() };
    let t = session_timeline(&store, &book, Tool::ClaudeCode, "s1", from, to, &sonnet).unwrap();
    assert_eq!(t.requests.len(), 2);
    assert!(t.calls.is_empty() && t.calls_hidden, "the session has opus requests, even if none falls in the row");
    let all = session_timeline(&store, &book, Tool::ClaudeCode, "s1", from, to, &Filter::default()).unwrap();
    assert_eq!((all.calls.len(), all.calls_hidden), (1, false), "without a filter the call stays");
}

#[test]
fn a_call_from_another_accounts_message_does_not_show_for_the_account() {
    let (store, from, to) = a_call_from_before_the_row();
    let only_a = Filter { accounts: vec![account_key(Provider::Anthropic, Some("a"))], ..Default::default() };
    let t = session_timeline(&store, &PriceBook::default_book(), Tool::ClaudeCode, "s1", from, to, &only_a).unwrap();
    assert_eq!(t.requests.len(), 2);
    assert!(t.calls.is_empty() && t.calls_hidden);
}

#[test]
fn an_advisor_is_not_the_conversations_cache_context_or_compaction() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let (sonnet, opus) = ("claude-sonnet-5-5", "claude-opus-5-5");
    // logged in the line of the request that consulted it, so stored right after it at the same time
    let store = store_with(&[
        ev("cc:msg_0", t - MIN, Tool::ClaudeCode, sonnet, Some("s"), "/p", 10, 0, 5).cache_write(60_000, 0),
        ev("cc:msg_1", t, Tool::ClaudeCode, sonnet, Some("s"), "/p", 10, 60_000, 5).cache_write(1_000, 0),
        ev("cc:msg_1:claude-opus-5-5", t, Tool::ClaudeCode, opus, Some("s"), "/p", 2_000, 0, 50).cache_write(3_000, 3_000),
        ev("cc:msg_2", t + 2 * MIN, Tool::ClaudeCode, sonnet, Some("s"), "/p", 25_000, 0, 5),
    ]);

    let live = live_caches(&store, &book, t + 3 * MIN).unwrap();
    let got: Vec<(&str, &str, i64, i64, u64)> = live.iter().map(|c| (c.session_id.as_str(), c.model.as_str(), c.ttl_ms, c.expires_ms, c.tokens)).collect();
    assert_eq!(got, [("s", sonnet, 5 * MIN, t + 5 * MIN, 61_000)]);

    let timeline = session_timeline(&store, &book, Tool::ClaudeCode, "s", t - MIN, t + 2 * MIN, &Filter::default()).unwrap();
    let marks: Vec<(u64, bool)> = timeline.requests.iter().map(|r| (r.context, r.compacted)).collect();
    assert_eq!(marks, [(60_010, false), (61_010, false), (5_000, false), (25_000, true)], "the advisor's small prompt is no compaction and hides none");
    assert_eq!(timeline.requests[3].compacted_from, Some(61_010));

    let list = sessions(&store, &book, all(), &Filter::default()).unwrap();
    let s = &list.sessions[0];
    assert_eq!((s.totals.events, s.max_context), (4, 61_010), "the advisor is counted and priced, as its own model");
    assert!(close(s.avg_context, (60_010.0 + 61_010.0 + 25_000.0) / 3.0), "{}", s.avg_context);
}

#[test]
fn telemetry_rows_are_left_out_of_cache_rebuilds_and_compactions() {
    let t = ms(2026, 9, 10, 9, 0);
    let opus = "claude-opus-5-5";
    let store = store_with(&[
        ev("l0", t, Tool::ClaudeCode, opus, Some("s"), "/p", 1, 0, 10).cache_write(100_000, 100_000),
        // telemetry names no cache lifetime and no subagent, and also holds helper requests
        ev("o1", t + 20 * MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 1, 0, 10).cache_write(100_000, 0).captured(),
        ev("o2", t + 30 * MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 1, 0, 10).cache_write(100_000, 0).captured(),
        ev("o3", t + 35 * MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 3_000, 0, 10).captured(),
        ev("l1", t + 40 * MIN, Tool::ClaudeCode, opus, Some("s"), "/p", 1, 100_000, 10).cache_write(500, 500),
    ]);
    let book = PriceBook::default_book();
    let timeline = session_timeline(&store, &book, Tool::ClaudeCode, "s", t, t + 40 * MIN, &Filter::default()).unwrap();
    assert_eq!(timeline.requests.len(), 5, "still listed");
    assert!(timeline.requests.iter().all(|r| r.rewritten == 0 && !r.compacted), "{:?}", timeline.requests.iter().map(|r| (r.rewritten, r.compacted)).collect::<Vec<_>>());
    let evs = store.events_between(0, i64::MAX / 2).unwrap();
    assert_eq!(cache_rebuilds(&evs, &book).requests, 0);
}

#[test]
fn a_day_keeps_each_accounts_limit_peaks_apart() {
    let at = |h: u32| ms(2026, 9, 10, h, 0);
    let (a, b) = ("aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb");
    let mut store = store_with(&[ev("x", at(1), Tool::Codex, "gpt-5.6-terra", Some("x1"), "/p", 100, 0, 0)]);
    let snap = |ts: i64, provider: Provider, used: f64| LimitSnapshot {
        ts_ms: ts,
        provider,
        tool: if provider == Provider::OpenAI { Tool::Codex } else { Tool::ClaudeCode },
        account: None,
        limit_id: if provider == Provider::OpenAI { "codex" } else { "" }.into(),
        window: "five_hour".into(),
        used_pct: Some(used),
        resets_at: None,
        status: None,
        plan: None,
        source: "test".into(),
        accuracy: Accuracy::Exact,
    };
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[snap(at(2), Provider::OpenAI, 30.0), snap(at(3), Provider::OpenAI, 60.0), snap(at(4), Provider::OpenAI, 80.0), snap(at(5), Provider::Anthropic, 40.0)]).unwrap();
    tx.commit().unwrap();
    let owner = |account: &str, ts: i64| store.conn().execute("UPDATE limit_snapshot SET owner = ?1 WHERE ts_ms = ?2", tracker_core::rusqlite::params![account, ts]).unwrap();
    owner(a, at(2));
    owner(a, at(3));
    owner(b, at(4));

    let (book, tz, date) = (PriceBook::default_book(), FixedOffset::east_opt(0).unwrap(), chrono::NaiveDate::from_ymd_opt(2026, 9, 10).unwrap());
    let peaks = |filter: &Filter| -> Vec<(Provider, Option<String>, f64)> {
        day_detail(&store, &book, date, filter, &tz).unwrap().limit_peaks.into_iter().map(|p| (p.provider, p.account, p.peak_pct)).collect()
    };
    assert_eq!(
        peaks(&Filter::default()),
        [(Provider::Anthropic, None, 40.0), (Provider::OpenAI, Some(a.to_owned()), 60.0), (Provider::OpenAI, Some(b.to_owned()), 80.0)],
        "one account's peak is not another's; a provider with one account is shown as before"
    );
    let only_a = Filter { accounts: vec![account_key(Provider::OpenAI, Some(a))], ..Default::default() };
    assert_eq!(peaks(&only_a), [(Provider::OpenAI, Some(a.to_owned()), 60.0)]);
}

#[test]
fn a_day_with_a_clock_change_keeps_every_local_hour_once() {
    let cet = Dst::europe();
    let local = |m: u32, d: u32, h: u32, mi: u32| cet.with_ymd_and_hms(2026, m, d, h, mi, 0).earliest().unwrap().timestamp_millis();
    let at = |key: &'static str, ts: i64| ev(key, ts, Tool::ClaudeCode, "claude-sonnet-5", Some("s"), "/p", 100, 0, 10);
    let store = store_with(&[
        at("before", local(3, 28, 23, 50)),
        at("s0", local(3, 29, 0, 10)),
        at("s1", local(3, 29, 1, 30)),
        at("s3", local(3, 29, 3, 30)),
        at("s23", local(3, 29, 23, 50)),
        at("next", local(3, 30, 0, 10)),
        // 02:30 came twice on 25 October
        at("a1", ms(2026, 10, 25, 0, 30)),
        at("a2", ms(2026, 10, 25, 1, 30)),
        at("a23", local(10, 25, 23, 50)),
        at("a_next", local(10, 26, 0, 10)),
    ]);
    let book = PriceBook::default_book();
    let day = |m: u32, d: u32| day_detail(&store, &book, chrono::NaiveDate::from_ymd_opt(2026, m, d).unwrap(), &Filter::default(), &cet).unwrap();
    let busy = |d: &tracker_core::insights::DayDetail| d.hourly.iter().filter(|h| h.events > 0).map(|h| (h.hour, h.events)).collect::<Vec<_>>();
    let spring = day(3, 29);
    assert_eq!((spring.totals.events, spring.hourly.len()), (4, 24), "23 hours long");
    assert_eq!(busy(&spring), [(0, 1), (1, 1), (3, 1), (23, 1)]);
    let autumn = day(10, 25);
    assert_eq!((autumn.totals.events, autumn.hourly.len()), (3, 24), "25 hours long");
    assert_eq!(busy(&autumn), [(2, 2), (23, 1)]);
}

#[test]
fn a_projects_starting_load_is_its_conversations_first_request_and_a_lasting_step_is_marked() {
    const DAY: i64 = 24 * HOUR;
    let t = ms(2026, 11, 1, 9, 0);
    let cc = |key, at, session, project, size| ev(key, at, Tool::ClaudeCode, "claude-opus-5-5", Some(session), project, size, 0, 50);
    let store = store_with(&[
        // /p: three conversations at about 38K, then an MCP server is added
        cc("a1", t, "a", "/w/p", 38_000),
        cc("a2", t + MIN, "a", "/w/p", 120_000),
        cc("b1", t + DAY, "b", "/w/p", 38_400),
        cc("c0", t + 2 * DAY - MIN, "c", "/w/p", 900).agent("Explore", "x"),
        cc("c1", t + 2 * DAY, "c", "/w/p", 37_900),
        cc("c2", t + 2 * DAY, "c", "/w/p", 5_000).captured(),
        cc("d1", t + 3 * DAY, "d", "/w/p", 50_200),
        cc("e1", t + 4 * DAY, "e", "/w/p", 50_600),
        cc("f1", t + 5 * DAY, "f", "/w/p", 49_900),
        // /q: one conversation that began with a long prompt is no change
        cc("g1", t, "g", "/w/q", 20_000),
        cc("h1", t + DAY, "h", "/w/q", 60_000),
        cc("i1", t + 2 * DAY, "i", "/w/q", 21_000),
        cc("j1", t + 3 * DAY, "j", "/w/q", 20_500),
        cc("k1", t + 4 * DAY, "k", "/w/q", 20_200),
        ev("x1", t + DAY, Tool::Codex, "gpt-5.5", Some("x"), "/w/p", 19_000, 0, 10),
        ev("n1", t + DAY, Tool::ClaudeCode, "claude-opus-5-5", None, "/w/p", 7_000, 0, 10),
    ]);
    let book = PriceBook::default_book();
    let loads = starting_loads(&store, &book, all(), &Filter::default()).unwrap();
    let of = |project: &str, tool: Tool| loads.iter().find(|l| l.project == project && l.tool == tool).unwrap();
    assert_eq!(loads.iter().map(|l| (l.project.as_str(), l.tool, l.conversations)).collect::<Vec<_>>(), [("p", Tool::ClaudeCode, 6), ("q", Tool::ClaudeCode, 5), ("p", Tool::Codex, 1)]);

    let p = of("p", Tool::ClaudeCode);
    assert_eq!(p.starts.iter().map(|s| s.tokens).collect::<Vec<_>>(), [38_000, 38_400, 37_900, 50_200, 50_600, 49_900], "later requests, subagents and telemetry are not a start");
    assert_eq!(p.change, Some(StartChange { at_ms: t + 3 * DAY, before: 38_000, after: 50_200 }));
    assert_eq!((p.typical, p.smallest, p.client.as_deref()), (49_900, 37_900, Some("cli")), "what one begins with now: the latest five");
    assert!(p.cost_usd.is_some_and(|c| c > 0.0));

    let q = of("q", Tool::ClaudeCode);
    assert_eq!((q.typical, q.smallest, q.change.clone()), (20_500, 20_000, None), "one long first prompt moves neither");
    assert_eq!((of("p", Tool::Codex).typical, of("p", Tool::Codex).change.clone()), (19_000, None));

    // a step back down is marked too, and two conversations after are too few to tell
    let down = store_with(&[
        cc("a", t, "a", "/w/p", 50_000),
        cc("b", t + DAY, "b", "/w/p", 50_500),
        cc("c", t + 2 * DAY, "c", "/w/p", 30_000),
        cc("d", t + 3 * DAY, "d", "/w/p", 30_400),
    ]);
    assert_eq!(starting_loads(&down, &book, all(), &Filter::default()).unwrap()[0].change, None);
    let down = store_with(&[
        cc("a", t, "a", "/w/p", 50_000),
        cc("b", t + DAY, "b", "/w/p", 50_500),
        cc("c", t + 2 * DAY, "c", "/w/p", 30_000),
        cc("d", t + 3 * DAY, "d", "/w/p", 30_400),
        cc("e", t + 4 * DAY, "e", "/w/p", 30_100),
    ]);
    assert_eq!(starting_loads(&down, &book, all(), &Filter::default()).unwrap()[0].change, Some(StartChange { at_ms: t + 2 * DAY, before: 50_000, after: 30_100 }));
    // the change is where the step began, not a conversation or two after it
    let sizes = [38_000, 38_400, 37_900, 50_200, 50_600, 50_900, 51_000];
    let keys = ["a", "b", "c", "d", "e", "f", "g"];
    let rising = store_with(&sizes.iter().zip(keys).enumerate().map(|(i, (&size, key))| cc(key, t + i as i64 * DAY, key, "/w/p", size)).collect::<Vec<_>>());
    assert_eq!(starting_loads(&rising, &book, all(), &Filter::default()).unwrap()[0].change, Some(StartChange { at_ms: t + 3 * DAY, before: 38_000, after: 50_600 }));
    // a small drift is no step
    let drift = store_with(&[
        cc("a", t, "a", "/w/p", 50_000),
        cc("b", t + DAY, "b", "/w/p", 50_500),
        cc("c", t + 2 * DAY, "c", "/w/p", 53_000),
        cc("d", t + 3 * DAY, "d", "/w/p", 53_400),
        cc("e", t + 4 * DAY, "e", "/w/p", 53_100),
    ]);
    assert_eq!(starting_loads(&drift, &book, all(), &Filter::default()).unwrap()[0].change, None);

    // a conversation that began before the period only goes on in it: its later request is no start
    let later = Range { from_ms: t + 30_000, to_ms: i64::MAX / 2 };
    let inside = starting_loads(&store, &book, later, &Filter::default()).unwrap();
    let p = inside.iter().find(|l| l.project == "p" && l.tool == Tool::ClaudeCode).unwrap();
    assert_eq!(p.starts.iter().map(|s| s.tokens).collect::<Vec<_>>(), [38_400, 37_900, 50_200, 50_600, 49_900], "a's request at +1 min is in the period, its start is not");
    assert_eq!(inside.iter().find(|l| l.project == "q").unwrap().starts[0].tokens, 60_000);
    let codex = Filter { tools: vec![Tool::Codex], ..Default::default() };
    assert_eq!(starting_loads(&store, &book, all(), &codex).unwrap().len(), 1);
}

#[test]
fn a_marker_compares_the_days_before_it_with_the_days_after() {
    const DAY: i64 = 24 * HOUR;
    let at = ms(2026, 11, 10, 0, 0);
    let cc = |key, ts, session, project, input, read| ev(key, ts, Tool::ClaudeCode, "claude-opus-5-5", Some(session), project, input, read, 100);
    let mut store = store_with(&[
        // before: two conversations in the project, each begun with 40K
        cc("a1", at - 3 * DAY, "a", "C:/w/app", 40_000, 0),
        cc("a2", at - 3 * DAY + MIN, "a", "C:/w/app", 2_000, 40_000),
        cc("b1", at - DAY, "b", "C:/w/app", 40_400, 0),
        // one that began before the window and goes on in it is used in it, but did not begin in it
        cc("o1", at - 9 * DAY, "o", "C:/w/app", 90_000, 0),
        cc("o2", at - 6 * DAY, "o", "C:/w/app", 1_000, 90_000),
        // after: three conversations begun with 30K, read from the cache more
        cc("c1", at + HOUR, "c", "C:/w/app", 30_000, 0),
        cc("c2", at + HOUR + MIN, "c", "C:/w/app", 1_000, 30_000),
        cc("c3", at + HOUR + 2 * MIN, "c", "C:/w/app", 1_000, 31_000),
        cc("d1", at + DAY, "d", "C:/w/app", 30_200, 0),
        cc("e1", at + 2 * DAY, "e", "C:/w/app", 29_800, 0),
        // another project and another tool
        cc("x1", at + HOUR, "x", "C:/w/other", 500_000, 0),
        ev("y1", at + HOUR, Tool::Codex, "gpt-5.5", Some("y"), "C:/w/app", 19_000, 0, 10),
        // past the window
        cc("z1", at + 8 * DAY, "z", "C:/w/app", 70_000, 0),
    ]);
    add_calls(
        &mut store,
        &[
            ("t1", at - 2 * DAY, Tool::ClaudeCode, "Bash", None, Some(true)),
            ("t2", at - 2 * DAY, Tool::ClaudeCode, "Bash", None, Some(false)),
            ("t3", at - 2 * DAY, Tool::ClaudeCode, "Edit", None, None),
            ("t4", at + DAY, Tool::ClaudeCode, "Bash", None, Some(false)),
            ("t5", at + DAY, Tool::ClaudeCode, "Bash", None, Some(false)),
            ("t6", at + DAY, Tool::ClaudeCode, "Bash", None, Some(false)),
            ("t7", at + DAY, Tool::ClaudeCode, "Read", None, Some(true)),
            ("t8", at + DAY, Tool::Codex, "shell", None, Some(true)),
        ],
    );
    // calls of another project, and of none, are not the project's
    let elsewhere = |key: &str, project: Option<&str>| ToolCall { key: key.into(), ts_ms: at + DAY, tool: Tool::ClaudeCode, session_id: Some("x".into()), project_path: project.map(Into::into), agent: None, name: "Bash".into(), failed: Some(true), turn: None, request: None };
    let mut tx = store.transaction().unwrap();
    tx.upsert_tool_calls(&[elsewhere("u1", Some("C:/w/other")), elsewhere("u2", None)]).unwrap();
    tx.commit().unwrap();
    let book = PriceBook::default_book();
    let app = store.projects().unwrap().into_iter().find(|p| p.name == "app").unwrap().id;
    let scope = Filter { tools: vec![Tool::ClaudeCode], projects: vec![app], models: vec!["no-such-model".into()], ..Default::default() };
    let now = at + 30 * DAY;
    let x = experiment(&store, &book, at, 7, now, &scope, &chrono::Utc).unwrap();

    let b = &x.before;
    assert_eq!((b.from_ms, b.to_ms), (at - 7 * DAY, at));
    assert_eq!((b.sessions, b.requests, b.started, b.starting_load), (3, 4, 2, Some(40_000)), "only the tool and the project narrow it; `o` goes on but did not begin here");
    assert_eq!((b.tool_calls, b.tool_failed, b.tool_error_pct), (2, 1, Some(50.0)), "a call whose outcome is not known is not counted");
    assert!(close(b.cache_hit_pct.unwrap(), 130_000.0 * 100.0 / 213_400.0), "{:?}", b.cache_hit_pct);
    assert!(close(b.cost_per_session.unwrap(), b.cost_usd / 3.0) && b.cost_usd > 0.0);

    let a = &x.after;
    assert_eq!((a.from_ms, a.to_ms), (at, at + 7 * DAY));
    assert_eq!((a.sessions, a.requests, a.started, a.starting_load), (3, 5, 3, Some(30_000)));
    assert_eq!((a.tool_calls, a.tool_failed, a.tool_error_pct), (4, 1, Some(25.0)), "another tool's calls are left out");
    assert!(close(a.cache_hit_pct.unwrap(), 61_000.0 * 100.0 / 153_000.0));

    // the days after are counted as far as they have passed
    let early = experiment(&store, &book, at, 7, at + HOUR + 90_000, &scope, &chrono::Utc).unwrap().after;
    assert_eq!((early.to_ms, early.sessions, early.requests, early.started), (at + HOUR + 90_000, 1, 2, 1));
    // nothing yet: no rate is made up
    let ahead = experiment(&store, &book, now, 7, now, &scope, &chrono::Utc).unwrap().after;
    assert_eq!((ahead.sessions, ahead.cost_per_session, ahead.starting_load, ahead.tool_error_pct, ahead.cache_hit_pct), (0, None, None, None, None));
    // without a scope every tool and project counts
    let all_of_it = experiment(&store, &book, at, 7, now, &Filter::default(), &chrono::Utc).unwrap().after;
    assert_eq!((all_of_it.sessions, all_of_it.tool_calls), (5, 7));

    // a model without a price is in no cost, and its conversation in no cost per session
    let unpriced = store_with(&[
        cc("p1", at + HOUR, "p", "C:/w/app", 30_000, 0),
        ev("q1", at + HOUR, Tool::ClaudeCode, "no-such-model", Some("q"), "C:/w/app", 30_000, 0, 100),
        ev("q2", at + 2 * HOUR, Tool::ClaudeCode, "no-such-model", Some("q"), "C:/w/app", 30_000, 0, 100),
        ev("r1", at + HOUR, Tool::ClaudeCode, "claude-opus-5-5", None, "C:/w/app", 30_000, 0, 100),
        // a failed request used no token and would cost nothing at any price
        ev("q3", at + 3 * HOUR, Tool::ClaudeCode, "<synthetic>", Some("q"), "C:/w/app", 0, 0, 0),
    ]);
    let u = experiment(&unpriced, &book, at, 7, now, &Filter::default(), &chrono::Utc).unwrap().after;
    let one = experiment(&store_with(&[cc("p1", at + HOUR, "p", "C:/w/app", 30_000, 0)]), &book, at, 7, now, &Filter::default(), &chrono::Utc).unwrap().after;
    assert_eq!((u.sessions, u.requests, u.unpriced_requests), (2, 5, 2));
    assert!(close(u.cost_per_session.unwrap(), one.cost_per_session.unwrap()), "only the priced conversation, and not the request without one");
    assert!(close(u.cost_usd, 2.0 * one.cost_usd), "the request of no conversation is still in the cost");
    let none = experiment(&store_with(&[ev("q1", at + HOUR, Tool::ClaudeCode, "no-such-model", Some("q"), "C:/w/app", 30_000, 0, 100)]), &book, at, 7, now, &Filter::default(), &chrono::Utc).unwrap().after;
    assert_eq!((none.sessions, none.unpriced_requests, none.cost_per_session), (1, 1, None));
}

#[test]
fn a_miss_counts_only_where_the_request_that_missed_passes_the_filter() {
    let t = ms(2026, 11, 10, 12, 0);
    let mut store = store_with(&[
        ev("a", t, Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "/p/notes", 10, 100, 5),
        // the log stamps the response a little after the second Claude Code names for the miss
        ev("b", t + 20 * MIN + 400, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "/p/notes", 10, 100, 5),
    ]);
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[CacheMissReport {
        session_id: "s1".into(),
        ts_ms: t + 21 * MIN,
        last_miss_ms: Some(t + 20 * MIN),
        requests: 2,
        misses: 1,
        rebuilds: 0,
        recached_tokens: 1_000,
        causes: vec![("tools_changed".into(), 1)],
    }])
    .unwrap();
    tx.commit().unwrap();
    let range = Range { from_ms: t - HOUR, to_ms: t + HOUR };
    let of = |model: &str| cache_misses(&store, &PriceBook::default_book(), range, &Filter { models: vec![model.into()], ..Default::default() }, &chrono::Utc).unwrap();
    assert_eq!(cache_misses(&store, &PriceBook::default_book(), range, &Filter::default(), &chrono::Utc).unwrap().misses, 1);
    let sonnet = of("claude-sonnet-5-5");
    assert_eq!((sonnet.misses, sonnet.sessions, sonnet.projects.len(), sonnet.recached_tokens), (0, 0, 0, 0), "the conversation had moved to the other model by then");
    assert_eq!(of("claude-opus-5-5").misses, 1);
}

#[test]
fn the_days_around_a_marker_are_calendar_days_where_the_clock_changes() {
    let cet = Dst::europe();
    // 27 October 00:00 in Central Europe; the clock went back an hour on the 25th
    let at = ms(2026, 10, 26, 23, 0);
    let store = store_with(&[
        // 24 October 00:30 there: inside the three days before, which are 73 hours long
        ev("d1", ms(2026, 10, 23, 22, 30), Tool::ClaudeCode, "claude-sonnet-5", Some("p"), "C:/w/app", 1_000, 0, 10),
        ev("d0", ms(2026, 10, 23, 21, 30), Tool::ClaudeCode, "claude-sonnet-5", Some("p"), "C:/w/app", 1_000, 0, 10),
    ]);
    let book = PriceBook::default_book();
    let before = experiment(&store, &book, at, 3, at + 30 * 86_400_000, &Filter::default(), &cet).unwrap().before;
    assert_eq!((before.from_ms, before.requests), (ms(2026, 10, 23, 22, 0), 1));
    // and forward over the same night: three days from the 24th end on the 27th at midnight
    let from = ms(2026, 10, 23, 22, 0);
    let after = experiment(&store, &book, from, 3, from + 30 * 86_400_000, &Filter::default(), &cet).unwrap().after;
    assert_eq!((after.to_ms, after.requests), (at, 1));
    // where no clock changes, a day is 24 hours
    let plain = experiment(&store, &book, at, 3, at + 30 * 86_400_000, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((plain.before.from_ms, plain.after.to_ms), (at - 3 * 86_400_000, at + 3 * 86_400_000));
}

#[test]
fn counts_that_began_again_and_reached_the_same_number_tell_of_new_misses() {
    let t = ms(2026, 11, 10, 12, 0);
    let mut store = store_with(&[ev("a", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "/p/notes", 10, 100, 5)]);
    let report = |ts_ms: i64, last: i64, misses: u64, rebuilds: u64| CacheMissReport { session_id: "s1".into(), ts_ms, last_miss_ms: Some(last), requests: 5, misses, rebuilds, recached_tokens: misses * 1_000, causes: Vec::new() };
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[
        report(t + MIN, t + MIN, 1, 0),
        // the same miss told again, with a rebuild since
        report(t + 2 * MIN, t + MIN, 1, 1),
        // the conversation was resumed and its counts began again, unseen: one miss, but a later one
        report(t + 10 * MIN, t + 9 * MIN, 1, 1),
        // seen at nothing, then two new ones
        report(t + 20 * MIN, t + 9 * MIN, 0, 0),
        report(t + 30 * MIN, t + 29 * MIN, 2, 0),
    ])
    .unwrap();
    tx.commit().unwrap();
    let m = cache_misses(&store, &PriceBook::default_book(), Range { from_ms: t - HOUR, to_ms: t + HOUR }, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((m.misses, m.rebuilds, m.recached_tokens), (4, 2, 4_000));
}

#[test]
fn a_state_shown_again_adds_no_miss() {
    let t = ms(2026, 11, 10, 12, 0);
    let report = |s: &str, ts_ms: i64, last: i64, misses: u64, rebuilds: u64| CacheMissReport { session_id: s.into(), ts_ms, last_miss_ms: Some(last), requests: 5, misses, rebuilds, recached_tokens: misses * 1_000, causes: vec![("tools_changed".into(), misses)] };
    let mut store = store_with(&[
        ev("a", t, Tool::ClaudeCode, "claude-opus-5-5", Some("idle"), "/p/notes", 10, 100, 5),
        ev("b", t, Tool::ClaudeCode, "claude-opus-5-5", Some("two"), "/p/notes", 10, 100, 5),
        ev("c", t, Tool::ClaudeCode, "claude-opus-5-5", Some("quiet"), "/p/notes", 10, 100, 5),
    ]);
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[
        // a second window on the conversation, with nothing to tell, takes turns with the first
        report("idle", t + MIN, t + MIN, 2, 1),
        report("idle", t + 2 * MIN, t + MIN, 0, 0),
        report("idle", t + 3 * MIN, t + MIN, 2, 1),
        report("idle", t + 4 * MIN, t + MIN, 0, 0),
        report("idle", t + 5 * MIN, t + MIN, 2, 2),
        // two windows that both missed: the second one's count began again with a later miss
        report("two", t + 10 * MIN, t + 9 * MIN, 5, 0),
        report("two", t + 20 * MIN, t + 19 * MIN, 1, 0),
        report("two", t + 21 * MIN, t + 9 * MIN, 5, 0),
        report("two", t + 22 * MIN, t + 19 * MIN, 1, 0),
        report("two", t + 30 * MIN, t + 29 * MIN, 2, 0),
        // rebuilds alone, with the counts at nothing in between, are not told twice
        report("quiet", t + MIN, t, 0, 1),
        report("quiet", t + 2 * MIN, t, 0, 0),
        report("quiet", t + 3 * MIN, t, 0, 1),
    ])
    .unwrap();
    tx.commit().unwrap();
    let m = cache_misses(&store, &PriceBook::default_book(), Range { from_ms: t - HOUR, to_ms: t + HOUR }, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((m.misses, m.rebuilds, m.recached_tokens), (2 + 5 + 1 + 1, 2 + 1, 9_000));
    assert_eq!(m.causes, [MissCause { cause: "tools_changed".into(), misses: 9 }]);
}

#[test]
fn two_windows_on_one_conversation_each_count_their_own_misses() {
    let t = ms(2026, 11, 10, 12, 0);
    let report = |ts_ms: i64, last: i64, misses: u64, causes: &[(&str, u64)]| CacheMissReport {
        session_id: "s1".into(),
        ts_ms,
        last_miss_ms: Some(last),
        requests: 5,
        misses,
        rebuilds: 0,
        recached_tokens: misses * 1_000,
        causes: causes.iter().map(|(c, n)| ((*c).into(), *n)).collect(),
    };
    let mut store = store_with(&[ev("a", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "/p/notes", 10, 100, 5)]);
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[
        // the first window is at three misses, one of them with no cause found
        report(t + MIN, t + MIN, 3, &[("ttl_expired_5m", 2), ("unknown", 1)]),
        // a second one opens the conversation and misses once
        report(t + 10 * MIN, t + 9 * MIN, 1, &[("tools_changed", 1)]),
        // then the first misses again: one more for it, not three more than the second's one
        report(t + 20 * MIN, t + 19 * MIN, 4, &[("ttl_expired_5m", 3), ("unknown", 1)]),
        report(t + 30 * MIN, t + 29 * MIN, 2, &[("tools_changed", 2)]),
    ])
    .unwrap();
    tx.commit().unwrap();
    let m = cache_misses(&store, &PriceBook::default_book(), Range { from_ms: t - HOUR, to_ms: t + HOUR }, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((m.misses, m.recached_tokens, m.undetermined), (6, 6_000, 1));
    assert_eq!(m.causes, [MissCause { cause: "ttl_expired_5m".into(), misses: 3 }, MissCause { cause: "tools_changed".into(), misses: 2 }], "the causes and the ones without add up to the misses");
}

#[test]
fn a_long_prompt_after_a_step_does_not_hide_it_and_a_carried_conversation_is_no_start() {
    const DAY: i64 = 24 * HOUR;
    let cc = |key, at, session, project, size| ev(key, at, Tool::ClaudeCode, "claude-opus-5-5", Some(session), project, size, 0, 50);
    let t = ms(2026, 10, 1, 9, 0);
    let book = PriceBook::default_book();
    let sizes = [50_000, 50_200, 50_100, 50_300, 50_000, 30_000, 30_200, 30_100, 80_000, 30_300, 30_000];
    let keys = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"];
    let mut rows: Vec<Ev> = sizes.iter().zip(keys).enumerate().map(|(i, (&size, key))| cc(key, t + i as i64 * DAY, key, "/w/p", size)).collect();
    // resumed under a new id: its first request of its own carries the whole earlier conversation
    rows.push(cc("z", t + 11 * DAY, "z", "/w/p", 140_000));
    let mut store = store_with(&rows);
    let load = |store: &Store| starting_loads(store, &book, all(), &Filter::default()).unwrap().remove(0);
    assert_eq!(load(&store).conversations, 12);
    let mut tx = store.transaction().unwrap();
    tx.note_carried(&[(Tool::ClaudeCode, "z".into())]).unwrap();
    tx.commit().unwrap();
    let l = load(&store);
    assert_eq!((l.conversations, l.starts.last().map(|s| s.tokens), l.typical), (11, Some(30_000), 30_200));
    assert_eq!(l.change, Some(StartChange { at_ms: t + 5 * DAY, before: 50_100, after: 30_200 }), "three in a row below all before; the long prompt came after");
}

#[test]
fn a_report_joins_the_window_whose_causes_it_carries_on() {
    let t = ms(2026, 11, 10, 12, 0);
    let report = |ts_ms: i64, last: i64, misses: u64, cause: &str| CacheMissReport { session_id: "s1".into(), ts_ms, last_miss_ms: Some(last), requests: 5, misses, rebuilds: 0, recached_tokens: misses * 1_000, causes: vec![(cause.into(), misses)] };
    let mut store = store_with(&[ev("a", t, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "/p/notes", 10, 100, 5)]);
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[
        report(t + MIN, t + MIN, 5, "ttl_expired_5m"),
        report(t + 10 * MIN, t + 9 * MIN, 1, "tools_changed"),
        // the second window passes the first: five more of its own, not one more than the first's five
        report(t + 20 * MIN, t + 19 * MIN, 6, "tools_changed"),
    ])
    .unwrap();
    tx.commit().unwrap();
    let m = cache_misses(&store, &PriceBook::default_book(), Range { from_ms: t - HOUR, to_ms: t + HOUR }, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((m.misses, m.recached_tokens), (11, 11_000));
    assert_eq!(m.causes, [MissCause { cause: "tools_changed".into(), misses: 6 }, MissCause { cause: "ttl_expired_5m".into(), misses: 5 }]);
}

#[test]
fn a_helper_request_only_telemetry_saw_does_not_hide_a_miss() {
    let t = ms(2026, 11, 10, 12, 0);
    let mut store = store_with(&[
        ev("a", t + 100, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "/p/notes", 10, 100, 5),
        ev("title", t + 2_000, Tool::ClaudeCode, "claude-haiku-4-5", Some("s1"), "/p/notes", 50, 0, 5).captured(),
    ]);
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[CacheMissReport { session_id: "s1".into(), ts_ms: t + MIN, last_miss_ms: Some(t), requests: 2, misses: 1, rebuilds: 0, recached_tokens: 1_000, causes: vec![("model_changed".into(), 1)] }]).unwrap();
    tx.commit().unwrap();
    let range = Range { from_ms: t - HOUR, to_ms: t + HOUR };
    let opus = cache_misses(&store, &PriceBook::default_book(), range, &Filter { models: vec!["claude-opus-5-5".into()], ..Default::default() }, &chrono::Utc).unwrap();
    assert_eq!(opus.misses, 1);
}

#[test]
fn a_miss_two_requests_of_its_second_could_have_made_is_counted_under_neither_filter() {
    let t = ms(2026, 11, 10, 12, 0);
    let mut store = store_with(&[
        ev("a", t + 100, Tool::ClaudeCode, "claude-sonnet-5-5", Some("s1"), "/p/notes", 10, 100, 5),
        ev("b", t + 900, Tool::ClaudeCode, "claude-opus-5-5", Some("s1"), "/p/notes", 10, 100, 5),
    ]);
    let mut tx = store.transaction().unwrap();
    tx.insert_cache_miss_reports(&[CacheMissReport { session_id: "s1".into(), ts_ms: t + MIN, last_miss_ms: Some(t), requests: 2, misses: 1, rebuilds: 0, recached_tokens: 1_000, causes: vec![("model_changed".into(), 1)] }]).unwrap();
    tx.commit().unwrap();
    let range = Range { from_ms: t - HOUR, to_ms: t + HOUR };
    let of = |model: &str| cache_misses(&store, &PriceBook::default_book(), range, &Filter { models: vec![model.into()], ..Default::default() }, &chrono::Utc).unwrap().misses;
    assert_eq!((of("claude-sonnet-5-5"), of("claude-opus-5-5")), (0, 0), "the second it happened in does not say which");
    // nor does a response the log stamped just past that second
    let mut drift = store_with(&[
        ev("a", t + 100, Tool::ClaudeCode, "claude-sonnet-5-5", Some("s2"), "/p/notes", 10, 100, 5),
        ev("b", t + 1_100, Tool::ClaudeCode, "claude-opus-5-5", Some("s2"), "/p/notes", 10, 100, 5),
    ]);
    let mut tx = drift.transaction().unwrap();
    tx.insert_cache_miss_reports(&[CacheMissReport { session_id: "s2".into(), ts_ms: t + MIN, last_miss_ms: Some(t), requests: 2, misses: 1, rebuilds: 0, recached_tokens: 1_000, causes: vec![("model_changed".into(), 1)] }]).unwrap();
    tx.commit().unwrap();
    for model in ["claude-sonnet-5-5", "claude-opus-5-5"] {
        assert_eq!(cache_misses(&drift, &PriceBook::default_book(), range, &Filter { models: vec![model.into()], ..Default::default() }, &chrono::Utc).unwrap().misses, 0, "{model}");
    }
    let all = cache_misses(&store, &PriceBook::default_book(), range, &Filter::default(), &chrono::Utc).unwrap();
    assert_eq!((all.misses, all.projects[0].events[0].model.as_deref()), (1, Some("claude-opus-5-5")), "shown with the later request of that second");
}

#[test]
fn unnamed_linked_subagent_counts_as_subagent_in_firsts_agents_tools_and_subagent_cache() {
    let t = ms(2026, 9, 10, 9, 0);
    // Simulate an older archive holding linked subagents with thread_id set and agent = None.
    let unnamed = |key: &'static str, at: i64, session: &'static str, thread: &'static str, input: u64, cache_read: u64| Ev {
        thread: Some(thread),
        ..ev(key, at, Tool::Antigravity, "gemini-3.6-flash", Some(session), "/p", input, cache_read, 10)
    };
    let store = store_with(&[
        unnamed("p1", ms(2026, 9, 9, 12, 0), "s0", "sub-prev", 100, 300),
        // Earlier than the main request: starting_loads / firsts_among must skip it as a subagent.
        unnamed("sub1", t, "s1", "sub-1", 900, 100),
        ev("m1", t + MIN, Tool::Antigravity, "gemini-3.6-flash", Some("s1"), "/p", 5_000, 0, 10),
    ]);
    let book = PriceBook::default_book();
    let day = Range { from_ms: ms(2026, 9, 10, 0, 0), to_ms: ms(2026, 9, 11, 0, 0) };

    let loads = starting_loads(&store, &book, day, &Filter::default()).unwrap();
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0].typical, 5_000, "firsts_among skips unnamed subagent with thread_id");

    let at = agents_tools(&store, &book, day, &Filter::default()).unwrap();
    let summary: Vec<_> = at.agents.iter().map(|a| (a.agent.as_deref(), a.runs, a.totals.events)).collect();
    assert_eq!(summary, [(None, 0, 1), (Some("subagent"), 1, 1)]);

    let sc = subagent_cache(&store, &book, day, &Filter::default(), &FixedOffset::east_opt(0).unwrap()).unwrap();
    assert_eq!((sc.main.events, sc.subagents.events, sc.runs, sc.sessions), (1, 1, 1, 1));
    assert_eq!(sc.main_after_run, PromptShare { requests: 1, prompt: 5_000, cache_read: 0 });
    assert_eq!(sc.previous_main.requests, 0);
    assert_eq!(sc.previous_subagents, PromptShare { requests: 1, prompt: 400, cache_read: 300 });
    let cache_rows: Vec<_> = sc.rows.iter().map(|r| (r.agent.as_deref(), r.runs, r.totals.events)).collect();
    assert_eq!(cache_rows, [(None, 0, 1), (Some("subagent"), 1, 1)]);
}

#[test]
fn session_timeline_excludes_advisor_turns_from_cache_rewrites() {
    let t = ms(2026, 11, 10, 12, 0);
    let book = PriceBook::default_book();
    let (sonnet, opus) = ("claude-sonnet-5-5", "claude-opus-5-5");

    // Case 1: two advisor turns separated by > 5m with large cache writes must not be marked rewritten.
    let store = store_with(&[
        ev("cc:m1", t, Tool::ClaudeCode, sonnet, Some("s1"), "/p", 10, 0, 5).cache_write(10_000, 0),
        ev("cc:m1:claude-opus-5-5", t, Tool::ClaudeCode, opus, Some("s1"), "/p", 10, 0, 5).cache_write(30_000, 0),
        ev("cc:m2", t + 20 * MIN, Tool::ClaudeCode, sonnet, Some("s1"), "/p", 10, 10_000, 5),
        ev("cc:m2:claude-opus-5-5", t + 20 * MIN, Tool::ClaudeCode, opus, Some("s1"), "/p", 10, 0, 5).cache_write(30_000, 0),
    ]);
    let tl = session_timeline(&store, &book, Tool::ClaudeCode, "s1", t, t + 20 * MIN, &Filter::default()).unwrap();
    assert!(tl.requests.iter().all(|r| r.rewritten == 0 && r.pause_ms.is_none()), "advisor turns never count as cache rewrites");

    // Case 2: an advisor turn on the same model as the main conversation must not reset `last`
    // and hide a real main-conversation cache rebuild.
    let store2 = store_with(&[
        ev("cc:a1", t, Tool::ClaudeCode, opus, Some("s2"), "/p", 0, 0, 10).cache_write(60_000, 0),
        ev("cc:a1:claude-opus-5-5", t + 18 * MIN, Tool::ClaudeCode, opus, Some("s2"), "/p", 1_000, 0, 10).cache_write(4_000, 0),
        ev("cc:a2", t + 20 * MIN, Tool::ClaudeCode, opus, Some("s2"), "/p", 0, 5_000, 10).cache_write(65_000, 0),
    ]);
    let tl2 = session_timeline(&store2, &book, Tool::ClaudeCode, "s2", t, t + 20 * MIN, &Filter::default()).unwrap();
    let got: Vec<(u64, Option<i64>)> = tl2.requests.iter().map(|r| (r.rewritten, r.pause_ms)).collect();
    assert_eq!(got, [(0, None), (0, None), (55_000, Some(20 * MIN))]);
}
