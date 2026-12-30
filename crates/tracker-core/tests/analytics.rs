mod common;

use chrono::{FixedOffset, TimeZone};
use common::*;
use tracker_core::analytics::{limits_view, month_spend, period_range, report, route, Filter, LimitState, LimitView, Period, Range, Threshold, Totals};
use tracker_core::model::{Accuracy, LimitSnapshot, Provider, Tokens, Tool, UsageEvent};
use tracker_core::pricing::PriceBook;
use tracker_core::store::Store;

fn tz() -> FixedOffset {
    FixedOffset::east_opt(3 * 3600).unwrap()
}

fn ms(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    chrono::Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp_millis()
}

fn loaded() -> (Machine, Store) {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    (m, store)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn all_time_report_prices_every_known_model_and_flags_unknown_ones() {
    let (_m, store) = loaded();
    let book = PriceBook::default_book();
    let now = ms(2026, 9, 3, 13, 0);
    let range = period_range(Period::All, &tz(), now, store.first_event_ms().unwrap());
    let r = report(&store, &book, range, &Filter::default(), &tz(), i64::MAX).unwrap();

    assert_eq!(r.totals.events, 9);
    // hand-computed from the fixtures and bundled prices (see fixture comments in ingest.rs)
    assert!(close(r.totals.cost_usd, 0.0404965), "{}", r.totals.cost_usd);
    assert_eq!(r.unpriced_models, vec!["codex-auto-review".to_string()]);
    assert_eq!(r.totals.unpriced_tokens, 110);
    assert_eq!(r.totals.unpriced_events, 1);
    // net cache saving: reads at (input − read) minus write premiums, per model (hand-computed)
    assert!(close(r.totals.cache_savings_usd, 0.0197275), "{}", r.totals.cache_savings_usd);
    let day1 = &r.daily[0];
    assert_eq!(day1.cache_read, 2000 + 3000 + 600 + 1400 + 800);
    assert_eq!(day1.prompt_tokens, day1.cache_read + 5 + 3 + 400 + 500 + 100 + 500 + 200 + 1000 + 200 + 100);

    // local days 2026-09-01 … 2026-09-03 (UTC+3)
    let days: Vec<&str> = r.daily.iter().map(|d| d.date.as_str()).collect();
    assert_eq!(days, vec!["2026-09-01", "2026-09-02", "2026-09-03"]);
    assert_eq!(r.active_days, 3);
    assert_eq!(r.peak_day.as_ref().unwrap().date, "2026-09-01");
    assert_eq!(r.daily.iter().map(|d| d.events).sum::<u64>(), 9);

    let tool_sum: u64 = r.by_tool.iter().map(|g| g.totals.total_tokens).sum();
    assert_eq!(tool_sum, r.totals.total_tokens);
    let proj: Vec<&str> = r.by_project.iter().map(|g| g.label.as_str()).collect();
    assert!(proj.contains(&"demo-app") && proj.contains(&"Cowork"));
    assert_eq!(r.by_accuracy.get("exact"), Some(&9));
    assert_eq!(r.heatmap.iter().flatten().sum::<u64>(), r.totals.total_tokens);

    // reuse counts Claude and the Codex models whose requests log cache writes
    let logs_writes = |g: &&tracker_core::analytics::Group| g.key.starts_with("claude") || g.totals.tokens.cache_write > 0;
    let counted: u64 = r.by_model.iter().filter(logs_writes).map(|g| g.totals.tokens.cache_read).sum();
    let skipped: u64 = r.by_model.iter().filter(|g| !logs_writes(g)).map(|g| g.totals.tokens.cache_read).sum();
    assert!(skipped > 0);
    assert_eq!(r.totals.cache_read_with_writes, counted);
}

#[test]
fn filters_by_tool_project_and_model() {
    let (_m, store) = loaded();
    let book = PriceBook::default_book();
    let range = Range { from_ms: 0, to_ms: i64::MAX / 2 };
    let codex = report(&store, &book, range, &Filter { tools: vec![Tool::Codex], ..Default::default() }, &tz(), i64::MAX).unwrap();
    assert_eq!(codex.totals.events, 5);

    let demo = store.projects().unwrap().into_iter().find(|p| p.name == "demo-app").unwrap();
    let only_demo = report(&store, &book, range, &Filter { projects: vec![demo.id], ..Default::default() }, &tz(), i64::MAX).unwrap();
    assert_eq!(only_demo.totals.events, 8); // everything except the Cowork session

    let sonnet = report(&store, &book, range, &Filter { models: vec!["claude-sonnet-5".into()], ..Default::default() }, &tz(), i64::MAX).unwrap();
    assert_eq!(sonnet.totals.events, 1);
    assert_eq!(sonnet.totals.tokens, Tokens { input: 3, cache_read: 3000, cache_write: 200, cache_write_1h: 0, output: 50, reasoning: 0 });
}

#[test]
fn trend_compares_with_the_previous_period() {
    let (_m, store) = loaded();
    let book = PriceBook::default_book();
    // "today" = 2026-09-02 local; previous = 2026-09-01 local
    let range = period_range(Period::Today, &tz(), ms(2026, 9, 2, 12, 0), None);
    let r = report(&store, &book, range, &Filter::default(), &tz(), i64::MAX).unwrap();
    assert_eq!(r.totals.events, 1);
    assert_eq!(r.previous.events, 7);
}

#[test]
fn a_single_day_is_split_by_the_hour_up_to_the_current_one() {
    let (_m, store) = loaded();
    let book = PriceBook::default_book();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    let r = report(&store, &book, period_range(Period::Custom { from: day, to: day }, &tz(), 0, None), &Filter::default(), &tz(), i64::MAX).unwrap();
    assert_eq!(r.hourly.iter().map(|h| h.hour).collect::<Vec<_>>(), (0..24).collect::<Vec<_>>());
    assert_eq!(r.hourly.iter().map(|h| h.events).sum::<u64>(), r.totals.events);
    assert_eq!(r.hourly.iter().map(|h| h.tokens).sum::<u64>(), r.totals.total_tokens);
    assert!(close(r.hourly.iter().map(|h| h.cost_usd).sum(), r.totals.cost_usd));
    assert_eq!(r.hourly.iter().map(|h| h.prompt_tokens).sum::<u64>(), r.daily[0].prompt_tokens);
    assert_eq!(r.hourly.iter().map(|h| h.cache_read).sum::<u64>(), r.daily[0].cache_read);
    for h in &r.hourly {
        assert_eq!(h.by_tool.values().sum::<u64>(), h.tokens);
        assert!(close(h.cost_by_tool.values().sum(), h.cost_usd));
    }

    // 2026-09-02 16:00 local, while the day runs
    let now = ms(2026, 9, 2, 13, 0);
    let today = report(&store, &book, period_range(Period::Today, &tz(), now, None), &Filter::default(), &tz(), now).unwrap();
    assert_eq!(today.hourly.len(), 17);

    let week = report(&store, &book, period_range(Period::Days7, &tz(), now, None), &Filter::default(), &tz(), now).unwrap();
    assert!(week.hourly.is_empty());
}

#[test]
fn hidden_projects_keep_their_data_but_are_flagged() {
    let (_m, store) = loaded();
    let book = PriceBook::default_book();
    let demo = store.projects().unwrap().into_iter().find(|p| p.name == "demo-app").unwrap();
    store.set_project_hidden(demo.id, true).unwrap();
    let r = report(&store, &book, Range { from_ms: 0, to_ms: i64::MAX / 2 }, &Filter::default(), &tz(), i64::MAX).unwrap();
    let g = r.by_project.iter().find(|g| g.key == demo.id.to_string()).unwrap();
    assert!(g.hidden);
    assert_eq!(r.totals.events, 9);
}

fn ev(key: &str, ts: i64, tool: Tool, model: &str, project: &str, input: u64, output: u64) -> UsageEvent {
    UsageEvent {
        key: key.into(),
        ts_ms: ts,
        tool,
        client: None,
        model: model.into(),
        project_path: Some(project.into()),
        session_id: None,
        tokens: Tokens { input, output, ..Default::default() },
        request_input: input,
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
        creator: None,
        turn: None,
        effort: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn snap(ts: i64, provider: Provider, tool: Tool, window: &str, used: f64, resets_at: Option<i64>, plan: Option<&str>, source: &str) -> LimitSnapshot {
    LimitSnapshot {
        ts_ms: ts,
        provider,
        tool,
        account: None,
        limit_id: if provider == Provider::OpenAI { "codex".into() } else { String::new() },
        window: window.into(),
        used_pct: Some(used),
        resets_at,
        status: None,
        plan: plan.map(Into::into),
        source: source.into(),
        accuracy: Accuracy::Exact,
    }
}

#[test]
fn the_last_reading_of_a_window_shown_after_its_reset_is_not_the_next_windows() {
    let mut store = Store::open_in_memory().unwrap();
    let r1 = ms(2026, 10, 2, 10, 0);
    let min = 60_000;
    let next = Some((r1 + 5 * 60 * min) / 1000);
    let reading = |at: i64, used: f64, resets: Option<i64>| snap(r1 + at * min, Provider::Anthropic, Tool::ClaudeCode, "five_hour", used, resets, None, "claude_statusline");
    let mut tx = store.transaction().unwrap();
    // a status line repeats the old window's 15 % a minute after it reset
    tx.insert_limits(&[reading(1, 15.0, Some(r1 / 1000)), reading(5, 5.0, next), reading(8, 8.0, next), reading(20, 12.0, next), reading(45, 20.0, next)]).unwrap();
    let events: Vec<_> = (3..=44).step_by(4).map(|m| ev(&format!("e{m}"), r1 + m * min, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 1_000, 100)).collect();
    tx.upsert_events(&events).unwrap();
    tx.commit().unwrap();
    let book = PriceBook::default_book();
    let views = limits_view(&store, &book, r1 + 50 * min, &[]).unwrap();
    let v = views.iter().find(|v| v.provider == Provider::Anthropic && v.window == "five_hour").unwrap();
    assert_eq!(v.used_pct, Some(20.0));
    assert_eq!(v.unlogged_pct, None, "every rise came with this project's requests");
}

#[test]
fn a_newer_reading_without_a_reset_time_keeps_the_one_another_source_told() {
    let mut store = Store::open_in_memory().unwrap();
    let noon = ms(2026, 10, 2, 12, 0);
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[
        snap(noon - 10 * 60_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 95.0, Some(noon / 1000), None, "claude_usage"),
        snap(noon - 2 * 60_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 99.0, None, None, "claude_statusline"),
    ])
    .unwrap();
    tx.commit().unwrap();
    let views = limits_view(&store, &PriceBook::default_book(), noon + 60_000, &[]).unwrap();
    let v = views.iter().find(|v| v.window == "five_hour").unwrap();
    assert_eq!((v.state, v.resets_at), (LimitState::Reset, Some(noon / 1000)));

    // a window that started again early: the fallen use is a new window, not the old one's end
    let mut store = Store::open_in_memory().unwrap();
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[
        snap(noon - 60 * 60_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 80.0, Some((noon + 3 * 3_600_000) / 1000), None, "claude_statusline"),
        snap(noon - 2 * 60_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 5.0, None, None, "claude_usage"),
    ])
    .unwrap();
    tx.commit().unwrap();
    let views = limits_view(&store, &PriceBook::default_book(), noon, &[]).unwrap();
    let v = views.iter().find(|v| v.window == "five_hour").unwrap();
    assert_eq!((v.used_pct, v.resets_at), (Some(5.0), None));
}

#[test]
fn a_reset_granted_inside_the_window_restarts_the_forecast_pace() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let h = 3_600_000;
    let resets = Some((now + 2 * h) / 1000);
    let read = |ago: i64, used: f64| snap(now - ago, Provider::Anthropic, Tool::ClaudeCode, "five_hour", used, resets, None, "claude_usage");
    let mut tx = store.transaction().unwrap();
    // 40 % and 45 %, then a reset to 2 % that later readings confirm; 12 % now
    tx.insert_limits(&[read(150 * 60_000, 40.0), read(2 * h, 45.0), read(110 * 60_000, 2.0), read(90 * 60_000, 5.0), read(60_000, 12.0)]).unwrap();
    tx.commit().unwrap();
    let book = PriceBook::default_book();
    let views = limits_view(&store, &book, now, &[]).unwrap();
    let f = views[0].forecast.as_ref().unwrap();
    assert_eq!(f.basis_minutes, 120, "since the last reading before the reset, not the window's start");
    assert!(close(f.rate_per_hour.unwrap(), 6.0));
}

#[test]
fn limit_views_pick_the_newest_reading_and_split_it_across_projects() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let resets = (now + 2 * 3_600_000) / 1000; // window ends in 2h → started 3h ago
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            // inside the window: A costs 3× B (same model)
            ev("a", now - 3_600_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 3_000, 0),
            ev("b", now - 1_800_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\b", 1_000, 0),
            // before the window: ignored
            ev("old", now - 4 * 3_600_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 99_000, 0),
            // other provider: ignored for the Codex window
            ev("c", now - 600_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 5_000, 0),
        ])
        .unwrap();
        tx.insert_limits(&[
            snap(now - 7_200_000, Provider::OpenAI, Tool::Codex, "five_hour", 20.0, Some(resets), Some("plus"), "codex_rollout"),
            snap(now - 600_000, Provider::OpenAI, Tool::Codex, "five_hour", 40.0, Some(resets), Some("plus"), "codex_rollout"),
            // old monthly window from a previous plan → hidden
            snap(now - 90 * 86_400_000, Provider::OpenAI, Tool::Codex, "thirty_day", 100.0, Some((now - 80 * 86_400_000) / 1000), Some("go"), "codex_rollout"),
            // Claude: the desktop history reading is newer than the Cowork one → wins
            snap(now - 3_600_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 47.0, None, None, "cowork_audit"),
            snap(now - 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 6.0, None, None, "claude_plan_history"),
            // Claude weekly reading whose reset already passed
            snap(now - 9 * 86_400_000, Provider::Anthropic, Tool::ClaudeCode, "seven_day", 80.0, Some((now - 86_400_000) / 1000), None, "cowork_audit"),
        ])
        .unwrap();
        tx.commit().unwrap();
    }
    let book = PriceBook::default_book();
    let views = limits_view(&store, &book, now, &[]).unwrap();
    let find = |p: Provider, w: &str| views.iter().find(|v| v.provider == p && v.window == w);

    let cx = find(Provider::OpenAI, "five_hour").unwrap();
    assert_eq!(cx.used_pct, Some(40.0));
    assert_eq!(cx.state, LimitState::Fresh);
    assert_eq!(cx.window_start_ms, Some(now - 3 * 3_600_000));
    assert_eq!(cx.window_usage.events, 2);
    // the first 20 % rose before any request from here; A and B share the next 20 % by cost
    assert_eq!(cx.projects.len(), 2);
    assert!(close(cx.projects[0].share, 0.375));
    assert!(close(cx.projects[0].estimated_pct.unwrap(), 15.0));
    assert!(close(cx.projects[1].estimated_pct.unwrap(), 5.0));
    assert!(close(cx.unlogged_pct.unwrap(), 20.0));
    assert!(find(Provider::OpenAI, "thirty_day").is_none());

    // without a reset time the window's start is unknown: shares of the local cost
    let cl = find(Provider::Anthropic, "five_hour").unwrap();
    assert_eq!((cl.used_pct, cl.source.as_str()), (Some(6.0), "claude_plan_history"));
    assert_eq!(cl.window_usage.events, 1);
    assert!(close(cl.projects[0].estimated_pct.unwrap(), 6.0));
    assert_eq!(cl.unlogged_pct, None);

    let wk = find(Provider::Anthropic, "seven_day").unwrap();
    assert_eq!(wk.state, LimitState::Reset);
    assert!(wk.projects.iter().all(|p| p.estimated_pct.is_none()));
}

#[test]
fn a_window_that_reset_counts_no_request_from_before_its_reset() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 13, 0);
    let h = 3_600_000;
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            ev("before", now - 210 * 60_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 9_000, 0),
            ev("after", now - 30 * 60_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 1_000, 0),
            // in the week before the last weekly reset
            ev("last week", now - 2 * 86_400_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 5_000, 0),
        ])
        .unwrap();
        tx.insert_limits(&[
            snap(now - 2 * h, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 70.0, Some((now - h) / 1000), None, "claude_usage"),
            // a week that reset a day ago
            snap(now - 2 * 86_400_000, Provider::Anthropic, Tool::ClaudeCode, "seven_day", 50.0, Some((now - 86_400_000) / 1000), None, "claude_usage"),
        ])
        .unwrap();
        tx.commit().unwrap();
    }
    let views = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap();
    let at = |w: &str| views.iter().find(|v| v.window == w).map(|v| (v.state, v.window_start_ms, v.window_usage.events)).unwrap();
    assert_eq!(at("five_hour"), (LimitState::Reset, Some(now - h), 1));
    assert_eq!(at("seven_day"), (LimitState::Reset, Some(now - 86_400_000), 2), "not the six days before");
}

#[test]
fn a_status_line_showing_a_window_that_already_reset_does_not_stand_for_the_current_one() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 50);
    let (noon, five) = (ms(2026, 10, 2, 12, 0) / 1000, ms(2026, 10, 2, 17, 0) / 1000);
    let read = |h: u32, m: u32, used: f64, resets: i64, source: &str| LimitSnapshot { accuracy: Accuracy::Captured, ..snap(ms(2026, 10, 2, h, m), Provider::Anthropic, Tool::ClaudeCode, "five_hour", used, Some(resets), None, source) };
    {
        let mut tx = store.transaction().unwrap();
        // an idle conversation's status line shows the window before noon's reset again at 12:10
        tx.insert_limits(&[read(12, 5, 6.0, five, "claude_code_usage"), read(12, 10, 85.0, noon, "claude_statusline")]).unwrap();
        tx.commit().unwrap();
    }
    let view = || limits_view(&store, &PriceBook::default_book(), ms(2026, 10, 2, 12, 15), &[]).unwrap().into_iter().find(|v| v.window == "five_hour").unwrap();
    let v = view();
    assert_eq!((v.state, v.used_pct, v.source.as_str()), (LimitState::Fresh, Some(6.0), "claude_code_usage"));
    {
        let mut tx = store.transaction().unwrap();
        tx.insert_limits(&[read(12, 30, 8.0, five, "claude_code_usage"), read(12, 45, 9.0, five, "claude_code_usage")]).unwrap();
        tx.commit().unwrap();
    }
    let v = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap().into_iter().find(|v| v.window == "five_hour").unwrap();
    assert_eq!(v.forecast.unwrap().basis_minutes, 50, "no reset was granted at 12:10");
}

#[test]
fn claude_code_sent_to_another_vendors_model_does_not_count_toward_the_claude_plan() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 20);
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[ev("glm", now - 10 * 60_000, Tool::ClaudeCode, "glm-5.1", r"C:\p\a", 50_000, 500)]).unwrap();
        tx.insert_limits(&[snap(now - 25 * 60_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 30.0, Some((now + 3_600_000) / 1000), None, "claude_usage")]).unwrap();
        tx.commit().unwrap();
    }
    let view = |store: &Store| limits_view(store, &PriceBook::default_book(), now, &[]).unwrap().into_iter().find(|v| v.window == "five_hour").map(|v| (v.state, v.window_usage.events)).unwrap();
    assert_eq!(view(&store), (LimitState::Fresh, 0));
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[ev("claude", now - 5 * 60_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 50_000, 500)]).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(view(&store), (LimitState::Behind, 1), "a Claude request after the reading does");
}

#[test]
fn a_full_week_blocks_the_five_hours_but_a_model_week_does_not() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 11, 10, 12, 0);
    let later = Some(now / 1000 + 4 * 3600);
    let read = |window: &str, used: f64| snap(now - 60_000, Provider::Anthropic, Tool::ClaudeCode, window, used, later, Some("max"), "claude_usage");
    {
        let mut tx = store.transaction().unwrap();
        tx.insert_limits(&[read("five_hour", 0.0), read("seven_day", 99.6), read("seven_day_opus", 100.0)]).unwrap();
        tx.insert_limits(&[snap(now - 60_000, Provider::OpenAI, Tool::Codex, "five_hour", 0.0, later, None, "codex_rate_limits")]).unwrap();
        tx.insert_limits(&[snap(now - 60_000, Provider::OpenAI, Tool::Codex, "seven_day", 98.0, later, None, "codex_rate_limits")]).unwrap();
        tx.commit().unwrap();
    }
    let v = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap();
    let blocked = |p: Provider, w: &str| v.iter().find(|x| x.provider == p && x.window == w).unwrap().blocked;
    assert!(blocked(Provider::Anthropic, "five_hour"), "the week shows as full");
    assert!(!blocked(Provider::Anthropic, "seven_day") && !blocked(Provider::Anthropic, "seven_day_opus"), "only five hours are held back");
    assert!(!blocked(Provider::OpenAI, "five_hour"), "a week at 98% still has room");
}

fn view(account: &str, active: bool, window: &str, used: f64, state: LimitState) -> LimitView {
    LimitView {
        provider: Provider::Anthropic,
        account: Some(account.into()),
        active,
        limit_id: String::new(),
        local_usage: true,
        window: window.into(),
        window_minutes: None,
        used_pct: Some(used),
        resets_at: None,
        observed_ms: Some(1),
        source: "claude_usage".into(),
        status: None,
        plan: None,
        accuracy: Accuracy::Captured,
        state,
        window_start_ms: None,
        window_usage: Totals::default(),
        usage_since: Totals::default(),
        forecast: None,
        projects: Vec::new(),
        unlogged_pct: None,
        blocked: false,
    }
}

#[test]
fn the_router_suggests_the_account_with_clearly_more_room() {
    let fresh = LimitState::Fresh;
    let pair = |a: &str, active, five, week, state| [view(a, active, "five_hour", five, fresh), view(a, active, "seven_day", week, state)];
    let at = |a: [LimitView; 2], b: [LimitView; 2]| route(&[a, b].concat());

    let r = at(pair("team", true, 40.0, 100.0, fresh), pair("home", false, 0.0, 12.0, fresh));
    assert_eq!((r[0].to.as_str(), r[0].from_room, r[0].to_room), ("home", 0.0, 88.0), "the account in use is full");
    assert!(at(pair("team", true, 30.0, 50.0, fresh), pair("home", false, 0.0, 40.0, fresh)).is_empty(), "60 against 50: not worth a switch");
    assert_eq!(at(pair("team", true, 30.0, 80.0, fresh), pair("home", false, 0.0, 40.0, fresh)).len(), 1, "60 against 20");
    let renewed = at(pair("team", true, 10.0, 99.6, fresh), pair("home", false, 0.0, 70.0, LimitState::Reset));
    assert!(renewed[0].renewed && renewed[0].to_room == 100.0, "a week that started again holds its room");
    assert!(at(pair("team", true, 10.0, 99.6, fresh), pair("home", false, 0.0, 10.0, LimitState::Stale)).is_empty(), "no reading, no suggestion");
    assert!(at(pair("team", true, 10.0, 100.0, fresh), pair("home", false, 100.0, 10.0, fresh)).is_empty(), "both full");
    assert!(at(pair("team", true, 10.0, 90.0, LimitState::Stale), pair("home", false, 0.0, 10.0, fresh)).is_empty(), "the account in use might have room");

    // a reading with requests after it says so, and one without goes first
    let behind = at(pair("team", true, 40.0, 100.0, fresh), pair("home", false, 0.0, 10.0, LimitState::Behind));
    assert!(behind[0].behind && !r[0].behind, "{behind:?}");
    let three = route(&[pair("team", true, 40.0, 100.0, fresh), pair("home", false, 0.0, 10.0, LimitState::Behind), pair("side", false, 0.0, 30.0, fresh)].concat());
    assert_eq!((three[0].to.as_str(), three[0].behind), ("side", false));
}

#[test]
fn a_claude_ultra_account_without_a_five_hour_limit_is_weighed_on_its_week() {
    // its reading names "max", as Max 5x's does: the plan chosen in the settings tells them apart
    let max = |a: &str, active, window: &str, used| LimitView { plan: Some("max".into()), ..view(a, active, window, used, LimitState::Fresh) };
    let views = [max("work", true, "five_hour", 30.0), max("work", true, "seven_day", 100.0), max("home", false, "seven_day", 10.0)];
    assert!(route(&views).is_empty(), "the reading alone cannot say it has no five-hour limit");
    let plans = tracker_core::plans::PlansFile::bundled();
    let settled = |p: Provider, account: Option<&str>, read: Option<&str>| plans.account_plan(p, (account == Some("home")).then_some("max20x"), read, Some("max5x"));
    let r = tracker_core::analytics::route_with(&views, &settled);
    assert_eq!(r.iter().map(|r| (r.to.as_str(), r.five_hour, r.to_room)).collect::<Vec<_>>(), [("home", None, 90.0)]);

    // a five-hour reading left from its Max days is past; a current one (before the account is verified) still counts
    let old = LimitView { state: LimitState::Stale, ..max("home", false, "five_hour", 40.0) };
    let r = tracker_core::analytics::route_with(&[views.as_slice(), &[old]].concat(), &settled);
    assert_eq!(r.iter().map(|r| (r.to.as_str(), r.five_hour, r.to_room)).collect::<Vec<_>>(), [("home", None, 90.0)], "a stale five-hour reading");
    let ended = LimitView { state: LimitState::Reset, ..max("home", false, "five_hour", 40.0) };
    let r = tracker_core::analytics::route_with(&[views.as_slice(), &[ended]].concat(), &settled);
    assert_eq!(r.iter().map(|r| (r.to.as_str(), r.five_hour, r.to_room)).collect::<Vec<_>>(), [("home", None, 90.0)], "a five-hour window that ended");
    let held = max("home", false, "five_hour", 40.0);
    let r = tracker_core::analytics::route_with(&[views.as_slice(), &[held]].concat(), &settled);
    assert_eq!(r.iter().map(|r| (r.to.as_str(), r.five_hour, r.to_room)).collect::<Vec<_>>(), [("home", Some(40.0), 60.0)], "a current five-hour reading");
    // the account in use on Ultra is weighed the same way
    let mine = |account: Option<&str>| (account == Some("work")).then_some("max20x");
    let ultra = |p: Provider, account: Option<&str>, read: Option<&str>| plans.account_plan(p, mine(account), read, Some("max5x"));
    let in_use = [max("work", true, "seven_day", 100.0), LimitView { state: LimitState::Stale, ..max("work", true, "five_hour", 10.0) }, max("home", false, "five_hour", 0.0), max("home", false, "seven_day", 10.0)];
    let r = tracker_core::analytics::route_with(&in_use, &ultra);
    assert_eq!(r.iter().map(|r| (r.to.as_str(), r.from_room)).collect::<Vec<_>>(), [("home", 0.0)], "the full Ultra week in use");
}

#[test]
fn a_codex_account_whose_plan_has_no_five_hour_window_is_weighed_on_its_week() {
    let codex = |a: &str, active, window: &str, used, plan: &str| LimitView { provider: Provider::OpenAI, limit_id: "codex".into(), plan: Some(plan.into()), ..view(a, active, window, used, LimitState::Fresh) };
    let work = vec![codex("work", true, "five_hour", 30.0, "plus"), codex("work", true, "seven_day", 100.0, "plus")];
    let r = route(&[work.clone(), vec![codex("home", false, "seven_day", 10.0, "pro")]].concat());
    assert_eq!(r.iter().map(|r| (r.to.as_str(), r.five_hour, r.to_room)).collect::<Vec<_>>(), [("home", None, 90.0)]);
    let in_use = route(&[vec![codex("home", true, "seven_day", 100.0, "pro")], vec![codex("work", false, "five_hour", 0.0, "plus"), codex("work", false, "seven_day", 10.0, "plus")]].concat());
    assert_eq!(in_use.iter().map(|r| r.to.as_str()).collect::<Vec<_>>(), ["work"]);
    assert!(route(&[work, vec![codex("home", false, "seven_day", 10.0, "plus")]].concat()).is_empty(), "a plan with a five-hour window and no reading of it");
}

#[test]
fn stale_reading_without_reset_time_is_marked_stale() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    {
        let mut tx = store.transaction().unwrap();
        tx.insert_limits(&[snap(now - 6 * 3_600_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 50.0, None, None, "claude_plan_history")])
            .unwrap();
        tx.commit().unwrap();
    }
    let v = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap();
    assert_eq!(v[0].state, LimitState::Stale);
}

#[test]
fn user_thresholds_only_fill_windows_without_real_readings() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[ev("x", now - 60_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 1_000_000, 0)]).unwrap();
        tx.commit().unwrap();
    }
    let th = [
        Threshold { provider: Provider::Anthropic, window: "five_hour".into(), tokens: None, cost_usd: Some(8.0) },
        Threshold { provider: Provider::OpenAI, window: "five_hour".into(), tokens: Some(1000), cost_usd: None },
    ];
    let v = limits_view(&store, &PriceBook::default_book(), now, &th).unwrap();
    let cl = v.iter().find(|v| v.provider == Provider::Anthropic).unwrap();
    assert_eq!(cl.accuracy, Accuracy::Estimated);
    assert_eq!(cl.source, "user_threshold");
    assert!((cl.used_pct.unwrap() - 25.0).abs() < 1e-9); // $2 of $8
    let cx = v.iter().find(|v| v.provider == Provider::OpenAI).unwrap();
    assert_eq!(cx.used_pct, Some(0.0));
}

#[test]
fn an_archive_a_newer_version_saved_is_not_opened_or_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tracker.db");
    drop(Store::open(&path).unwrap());
    let raw = || tracker_core::rusqlite::Connection::open(&path).unwrap();
    let version = || raw().pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap();
    let known = version();
    // a journal mode this build would change shows whether anything ran before the check
    raw().execute_batch(&format!("PRAGMA journal_mode = DELETE; CREATE TABLE later(x); PRAGMA user_version = {};", known + 1)).unwrap();
    let mode = || raw().pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0)).unwrap();
    let e = Store::open(&path).err().expect("a newer archive is refused");
    assert!(tracker_core::store::is_newer_archive(&e), "{e}");
    assert!(!tracker_core::store::is_newer_archive(&tracker_core::rusqlite::Error::InvalidQuery));
    assert_eq!((version(), mode().as_str()), (known + 1, "delete"), "left as the newer version saved it");
    let mut live = Store::open_in_memory().unwrap();
    let e = live.merge_from(&path).expect_err("a newer backup is refused");
    assert!(tracker_core::store::is_newer_archive(&e), "{e}");
    raw().execute_batch(&format!("DROP TABLE later; PRAGMA user_version = {known};")).unwrap();
    assert!(Store::open(&path).is_ok(), "the same version still opens");
}

#[test]
fn backup_merges_back_without_duplicates() {
    let (_m, store) = loaded();
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("backup.db");
    store.backup_to(&backup).unwrap();

    let mut fresh = Store::open(&dir.path().join("fresh.db")).unwrap();
    let (events, limits) = fresh.merge_from(&backup).unwrap();
    assert_eq!((events, limits), (9, 12));
    assert_eq!(fresh.projects().unwrap().len(), 2);
    // merging the same backup again changes nothing
    fresh.merge_from(&backup).unwrap();
    assert_eq!(fresh.event_count().unwrap(), 9);
    assert_eq!(fresh.limit_count().unwrap(), 12);
    // a non-tracker file is rejected as no backup, whatever it holds
    std::fs::write(dir.path().join("junk.db"), b"").unwrap();
    assert!(fresh.merge_from(&dir.path().join("junk.db")).is_err());
    let mut not_backup = |name: &str| matches!(fresh_err(&mut fresh, &dir.path().join(name)), tracker_core::rusqlite::Error::InvalidQuery);
    std::fs::write(dir.path().join("text.db"), b"this is no database at all, only some text that is long enough to read a header from").unwrap();
    assert!(not_backup("text.db"), "a file that is no database");
    {
        let foreign = tracker_core::rusqlite::Connection::open(dir.path().join("foreign.db")).unwrap();
        foreign.execute_batch("CREATE TABLE notes(id INTEGER); PRAGMA user_version = 3;").unwrap();
    }
    assert!(not_backup("foreign.db"), "another app's database with a version in range");
    {
        // the three tables, but a usage table without its time
        let damaged = tracker_core::rusqlite::Connection::open(dir.path().join("damaged.db")).unwrap();
        damaged
            .execute_batch(
                "CREATE TABLE project(id INTEGER PRIMARY KEY, path TEXT, name TEXT, hidden INTEGER);
                 INSERT INTO project(path, name, hidden) VALUES('/w/a', 'a', 0);
                 CREATE TABLE usage_event(key TEXT PRIMARY KEY, tool TEXT);
                 CREATE TABLE limit_snapshot(id INTEGER);
                 PRAGMA user_version = 2;",
            )
            .unwrap();
    }
    assert!(not_backup("damaged.db"), "a backup missing a column its version has");
    // a backup whose tables are all there but whose usage page is damaged
    let hurt = dir.path().join("hurt.db");
    store.backup_to(&hurt).unwrap();
    let (root, size): (i64, i64) = {
        let c = tracker_core::rusqlite::Connection::open(&hurt).unwrap();
        (c.query_row("SELECT rootpage FROM sqlite_master WHERE name = 'usage_event'", [], |r| r.get(0)).unwrap(), c.pragma_query_value(None, "page_size", |r| r.get(0)).unwrap())
    };
    let mut bytes = std::fs::read(&hurt).unwrap();
    bytes[((root - 1) * size) as usize] = 0xff;
    std::fs::write(&hurt, bytes).unwrap();
    assert!(not_backup("hurt.db"), "a backup damaged inside its data");
    assert_eq!(fresh.event_count().unwrap(), 9, "nothing of it was kept");
    assert!(fresh.merge_from(&backup).is_ok(), "a sound backup is read after it");
    // the live file itself, under another spelling of its path, is refused before it is attached
    let other_spelling = dir.path().join(".").join("fresh.db");
    assert!(matches!(fresh.merge_from(&other_spelling), Err(tracker_core::rusqlite::Error::InvalidPath(_))));
}

#[test]
fn a_live_reading_with_an_impossible_reset_time_is_kept_without_it() {
    let mut store = Store::open_in_memory().unwrap();
    let now = 1_791_000_000_000;
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[snap(now - 60_000, Provider::OpenAI, Tool::Codex, "five_hour", 30.0, Some(i64::MAX), None, "codex_rollout")]).unwrap();
    tx.commit().unwrap();
    let stored: Option<i64> = store.conn().query_row("SELECT resets_at FROM limit_snapshot", [], |r| r.get(0)).unwrap();
    assert_eq!(stored, None);
    // a row an older version stored is read safely too
    store.conn().execute("UPDATE limit_snapshot SET resets_at = ?1", [i64::MAX]).unwrap();
    let v = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap();
    let cx = v.iter().find(|l| l.provider == Provider::OpenAI).unwrap();
    assert_eq!((cx.used_pct, cx.resets_at), (Some(30.0), None));
}

#[test]
fn a_backup_with_impossible_times_brings_only_its_sound_rows() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("odd.db");
    {
        let mut odd = Store::open(&backup).unwrap();
        let mut tx = odd.transaction().unwrap();
        tx.insert_limits(&[
            snap(1_790_000_000_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 20.0, Some(1_790_010_000), None, "test"),
            snap(1_790_000_100_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 30.0, Some(i64::MAX), None, "test"),
            snap(-5, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 30.0, None, None, "test"),
        ])
        .unwrap();
        tx.commit().unwrap();
        // insert_limits already drops such a time, so the damaged value is written directly
        odd.conn().execute("UPDATE limit_snapshot SET resets_at = ?1 WHERE used_pct = 30 AND ts_ms > 0", [i64::MAX]).unwrap();
    }
    let mut fresh = Store::open(&dir.path().join("fresh.db")).unwrap();
    assert_eq!(fresh.merge_from(&backup).unwrap(), (0, 1));
}

#[test]
fn an_impossible_window_length_is_dropped_on_every_path_and_never_breaks_the_limits() {
    let now = chrono::Utc::now().timestamp_millis();
    let reset = Some(now / 1000 + 3600);
    let book = PriceBook::default_book();
    let reply = |mins: i64| serde_json::json!({"rateLimits": {"primary": {"usedPercent": 40.0, "windowDurationMins": mins, "resetsAt": reset}}});
    for mins in [-1, 0, i64::MAX] {
        assert!(tracker_core::capture::codex_limits::parse_result(&reply(mins), now).is_empty(), "{mins}");
    }
    assert_eq!(tracker_core::capture::codex_limits::parse_result(&reply(90), now)[0].window, "90m");

    let mut store = Store::open_in_memory().unwrap();
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[snap(now - 60_000, Provider::OpenAI, Tool::Codex, "-1m", 40.0, reset, None, "codex_app_server")]).unwrap();
    tx.commit().unwrap();
    assert!(limits_view(&store, &book, now, &[]).unwrap().is_empty(), "the live path stores nothing");

    // rows an older version stored or a backup brings are read without a duration
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("odd.db");
    Store::open(&backup).unwrap();
    for (i, w) in ["-1m", "0m", "-60000m", "99999999999m", "90m"].iter().enumerate() {
        let conn = tracker_core::rusqlite::Connection::open(&backup).unwrap();
        conn.execute(
            "INSERT INTO limit_snapshot(ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status, plan, source, accuracy)
             VALUES(?1, 'openai', 'codex', '', 'codex', ?2, 40, ?3, NULL, NULL, 'codex_app_server', 'captured')",
            tracker_core::rusqlite::params![now - 60_000 - i as i64, w, reset],
        )
        .unwrap();
        store.conn().execute(
            "INSERT INTO limit_snapshot(ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status, plan, source, accuracy)
             VALUES(?1, 'openai', 'codex', '', 'codex', ?2, 40, ?3, NULL, NULL, 'codex_app_server', 'captured')",
            tracker_core::rusqlite::params![now - 60_000 - i as i64, w, reset],
        )
        .unwrap();
    }
    let views = limits_view(&store, &book, now, &[]).unwrap();
    assert!(views.iter().all(|v| v.forecast.is_none() || v.window == "90m"));
    let mut fresh = Store::open(&dir.path().join("fresh.db")).unwrap();
    assert_eq!(fresh.merge_from(&backup).unwrap(), (0, 1), "only the sound window is imported");
    limits_view(&fresh, &book, now, &[]).unwrap();
}

#[test]
fn a_reading_dated_in_the_future_never_hides_the_current_one() {
    let now = chrono::Utc::now().timestamp_millis();
    let book = PriceBook::default_book();
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("plan-usage-history.json");
    std::fs::write(&history, format!(r#"{{"version":2,"samples":[{{"t":{},"u":{{"fh":95}}}},{{"t":{},"u":{{"fh":5}}}}]}}"#, i64::MAX, now - 60_000)).unwrap();
    let out = tracker_core::sources::claude_plan::parse_file(&history).unwrap();
    assert_eq!((out.limits.len(), out.warning_count), (1, 1));

    let mut store = Store::open_in_memory().unwrap();
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[
        snap(i64::MAX, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 95.0, None, None, "claude_plan_history"),
        snap(now - 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 5.0, None, None, "claude_plan_history"),
    ])
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(store.conn().query_row("SELECT COUNT(*) FROM limit_snapshot", [], |r| r.get::<_, i64>(0)).unwrap(), 1);

    // a row an older version stored is passed over, and an hour of clock drift is still accepted
    store
        .conn()
        .execute(
            "INSERT INTO limit_snapshot(ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status, plan, source, accuracy)
             VALUES(?1, 'anthropic', 'claude_desktop', '', '', 'five_hour', 95, NULL, NULL, NULL, 'claude_plan_history', 'exact')",
            [i64::MAX],
        )
        .unwrap();
    let v = &limits_view(&store, &book, now, &[]).unwrap()[0];
    assert_eq!((v.used_pct, v.state), (Some(5.0), LimitState::Fresh));
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[snap(now + 3_600_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 7.0, None, None, "claude_plan_history")]).unwrap();
    tx.commit().unwrap();
    assert_eq!(limits_view(&store, &book, now, &[]).unwrap()[0].used_pct, Some(7.0));
}

#[test]
fn a_stored_reading_dated_before_1970_is_never_shown_as_current() {
    let now = chrono::Utc::now().timestamp_millis();
    let book = PriceBook::default_book();
    let mut store = Store::open_in_memory().unwrap();
    // rows an older version could store; written directly, past today's insert checks
    let legacy = |store: &Store, ts: i64, used: f64| {
        store
            .conn()
            .execute(
                "INSERT INTO limit_snapshot(ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status, plan, source, accuracy)
                 VALUES(?1, 'anthropic', 'claude_desktop', '', '', 'five_hour', ?2, NULL, NULL, NULL, 'claude_plan_history', 'exact')",
                tracker_core::rusqlite::params![ts, used],
            )
            .unwrap();
    };
    legacy(&store, i64::MIN, 95.0);
    legacy(&store, -1, 90.0);
    assert!(limits_view(&store, &book, now, &[]).unwrap().is_empty());

    // the first moment of 1970 is a valid, very old reading: it shows as stale, never current
    legacy(&store, 0, 80.0);
    let v = &limits_view(&store, &book, now, &[]).unwrap()[0];
    assert_eq!((v.used_pct, v.state), (Some(80.0), LimitState::Stale));

    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[snap(now - 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 5.0, None, None, "claude_plan_history")]).unwrap();
    tx.commit().unwrap();
    let v = &limits_view(&store, &book, now, &[]).unwrap()[0];
    assert_eq!((v.used_pct, v.state), (Some(5.0), LimitState::Fresh));
}

#[test]
fn a_web_search_count_past_u32_is_never_imported_or_kept() {
    let dir = tempfile::tempdir().unwrap();
    let event = |conn: &tracker_core::rusqlite::Connection, key: &str, web: i64| {
        conn.execute(
            "INSERT INTO usage_event(key, ts_ms, tool, model, input, output, web_search, accuracy, source)
             VALUES(?1, 1790000000000, 'claude_code', 'claude-opus-5-5', 10, 1, ?2, 'exact', 'test')",
            tracker_core::rusqlite::params![key, web],
        )
        .unwrap();
    };
    let backup = dir.path().join("odd.db");
    {
        let odd = Store::open(&backup).unwrap();
        for (key, web) in [("max", u32::MAX as i64), ("over1", u32::MAX as i64 + 1), ("over2", u32::MAX as i64 + 2), ("neg", -1)] {
            event(odd.conn(), key, web);
        }
    }
    let mut fresh = Store::open(&dir.path().join("fresh.db")).unwrap();
    assert_eq!(fresh.merge_from(&backup).unwrap(), (1, 0), "only the count that fits u32 is imported");
    let rows = fresh.events_between(0, i64::MAX).unwrap();
    assert_eq!(rows.iter().map(|e| e.web_search).collect::<Vec<_>>(), [u32::MAX]);

    // a count an older version imported is dropped when the archive is opened; the row's tokens stay
    let old = dir.path().join("old.db");
    {
        let s = Store::open(&old).unwrap();
        event(s.conn(), "kept", 3);
        event(s.conn(), "wrapped", u32::MAX as i64 + 2);
        // the columns v12, v16 and v17 add and the indexes v13, v16 and ensure_indexes add did not exist yet
        s.conn()
            .execute_batch(
                "DROP INDEX usage_event_tool_owner; DROP INDEX limit_snapshot_group; DROP INDEX limit_snapshot_pool;
                 DROP INDEX limit_snapshot_source_ts; DROP INDEX limit_snapshot_provider_owner_ts;
                 ALTER TABLE usage_event DROP COLUMN limit_reset; ALTER TABLE usage_event DROP COLUMN creator;
                 ALTER TABLE usage_event DROP COLUMN owner; ALTER TABLE limit_snapshot DROP COLUMN owner;
                 DROP INDEX usage_event_turn; DROP INDEX tool_call_turn; ALTER TABLE usage_event DROP COLUMN turn; ALTER TABLE tool_call DROP COLUMN turn;
                 ALTER TABLE tool_call DROP COLUMN request; ALTER TABLE usage_event DROP COLUMN effort; PRAGMA user_version = 10;",
            )
            .unwrap();
    }
    let reopened = Store::open(&old).unwrap();
    let mut rows: Vec<(u32, u64)> = reopened.events_between(0, i64::MAX).unwrap().iter().map(|e| (e.web_search, e.tokens.input)).collect();
    rows.sort();
    assert_eq!(rows, [(0, 10), (3, 10)]);
}

#[test]
fn a_backup_row_with_a_value_of_the_wrong_type_or_no_key_is_not_imported() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("odd.db");
    {
        let odd = Store::open(&backup).unwrap();
        let c = odd.conn();
        c.execute_batch(
            "INSERT INTO project(path, name, hidden) VALUES('/ok', 'ok', 0), ('/odd', 'odd', 'yes');
             INSERT INTO usage_event(key, ts_ms, tool, model, input, output, accuracy, source) VALUES
               ('good', 1790000000000, 'claude_code', 'claude-opus-5-5', 10, 1, 'exact', 'test'),
               ('blob', 1790000000000, 'claude_code', x'00ff', 10, 1, 'exact', 'test'),
               (NULL, 1790000000000, 'claude_code', 'claude-opus-5-5', 10, 1, 'exact', 'test');
             INSERT INTO limit_snapshot(ts_ms, provider, tool, window, used_pct, status, source, accuracy) VALUES
               (1790000000000, 'anthropic', 'claude_code', 'five_hour', 10, 'allowed', 'test', 'exact'),
               (1790000000001, 'anthropic', 'claude_code', 'five_hour', 10, x'01', 'test', 'exact');
             INSERT INTO tool_call(key, ts_ms, tool, name) VALUES('call', 1790000000000, 'claude_code', 'Read'), ('odd-call', 1790000000000, 'claude_code', x'01');",
        )
        .unwrap();
    }
    let mut fresh = Store::open(&dir.path().join("fresh.db")).unwrap();
    assert_eq!(fresh.merge_from(&backup).unwrap(), (1, 1));
    assert_eq!(fresh.merge_from(&backup).unwrap(), (0, 0), "a second import adds nothing");
    assert_eq!(fresh.events_between(0, i64::MAX).unwrap().len(), 1);
    assert_eq!(fresh.limits_between(0, i64::MAX).unwrap().len(), 1);
    assert_eq!(fresh.tool_calls_between(0, i64::MAX).unwrap().len(), 1);
    assert_eq!(fresh.projects().unwrap().len(), 1);
}

#[test]
fn an_imported_backup_keeps_the_archives_projects_and_brings_their_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let event = |s: &Store, key: &str, project: i64| {
        s.conn()
            .execute(
                "INSERT INTO usage_event(key, ts_ms, tool, model, project_id, input, output, accuracy, source)
                 VALUES(?1, 1790000000000, 'claude_code', 'claude-opus-5-5', ?2, 10, 1, 'exact', 'test')",
                tracker_core::rusqlite::params![key, project],
            )
            .unwrap();
    };
    let project = |s: &Store, path: &str, display: &str| -> i64 {
        s.conn().execute("INSERT INTO project(path, name, display_path) VALUES(?1, 'p', ?2)", [path, display]).unwrap();
        s.conn().last_insert_rowid()
    };
    let backup = dir.path().join("old.db");
    {
        let b = Store::open(&backup).unwrap();
        let wrong = project(&b, "c:\\old\\wrong", "C:\\Old\\Wrong");
        event(&b, "cc:1", wrong);
        let only = project(&b, "c:\\only\\here", "C:\\Only\\Here");
        event(&b, "cc:2", only);
    }
    let main = Store::open(&dir.path().join("main.db")).unwrap();
    let right = project(&main, "/right/project", "/right/project");
    event(&main, "cc:1", right);
    let mut main = main;
    main.merge_from(&backup).unwrap();
    let project_of = |key: &str| -> String {
        main.conn()
            .query_row("SELECT COALESCE(p.display_path, p.path) FROM usage_event e JOIN project p ON p.id = e.project_id WHERE e.key = ?1", [key], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(project_of("cc:1"), "/right/project", "the archive's project wins");
    assert_eq!(project_of("cc:2"), "C:\\Only\\Here", "a project only the backup knows keeps its spelling");
}

#[test]
fn a_reading_without_a_reset_time_takes_the_one_another_source_knows() {
    let now = chrono::Utc::now().timestamp_millis();
    let book = PriceBook::default_book();
    let mut store = Store::open_in_memory().unwrap();
    let reset_s = (now - 10 * 60_000) / 1000;
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[
        // Claude Code's read: 60 %, window ended ten minutes ago
        snap(now - 90 * 60_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 60.0, Some(reset_s), None, "claude_usage"),
        // Claude desktop's sample, newer but taken before that reset and without a reset time
        snap(now - 40 * 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 80.0, None, None, "claude_plan_history"),
    ])
    .unwrap();
    tx.commit().unwrap();
    let v = limits_view(&store, &book, now, &[]).unwrap().into_iter().find(|l| l.window == "five_hour").unwrap();
    assert_eq!((v.used_pct, v.resets_at, v.state), (Some(80.0), Some(reset_s), LimitState::Reset));

    // a sample taken after that reset is a new window: the old end does not apply
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&[snap(now - 5 * 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 4.0, None, None, "claude_plan_history")]).unwrap();
    tx.commit().unwrap();
    let v = limits_view(&store, &book, now, &[]).unwrap().into_iter().find(|l| l.window == "five_hour").unwrap();
    assert_eq!((v.used_pct, v.resets_at, v.state), (Some(4.0), None, LimitState::Fresh));
}

#[test]
fn impossible_times_and_percentages_from_logs_are_not_stored() {
    let now = chrono::Utc::now().timestamp_millis();
    let mut store = Store::open_in_memory().unwrap();
    let event = |key: &str, ts_ms: i64| ev(key, ts_ms, Tool::ClaudeCode, "claude-opus-5-5", "/p", 10, 1);
    let mut tx = store.transaction().unwrap();
    // year 1, a copy dated far ahead, and a real event
    tx.upsert_events(&[event("year1", -62_135_596_800_000), event("ahead", now + 400 * 86_400_000), event("real", now - 60_000)]).unwrap();
    tx.insert_limits(&[
        snap(now - 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 1e9, None, None, "claude_plan_history"),
        snap(now - 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "seven_day", -50.0, None, None, "claude_plan_history"),
        snap(now - 60_000, Provider::OpenAI, Tool::Codex, "five_hour", 42.0, None, None, "codex_rollout"),
    ])
    .unwrap();
    tx.commit().unwrap();
    let keys: Vec<String> = store.conn().prepare("SELECT key FROM usage_event").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(keys, ["real"]);
    let pcts: Vec<f64> = store.conn().prepare("SELECT used_pct FROM limit_snapshot").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(pcts, [42.0]);
}

#[test]
fn a_failed_export_keeps_the_existing_file_and_the_archive_is_never_a_target() {
    use std::io::Write;
    use tracker_core::export::write_atomically;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("usage.csv");
    std::fs::write(&dest, "earlier export").unwrap();
    let failed: Result<(), String> = write_atomically(&dest, |f| {
        f.write_all(b"half a file").map_err(|e| e.to_string())?;
        Err("disk full".into())
    });
    assert_eq!(failed, Err("disk full".into()));
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "earlier export");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file is left behind");
    write_atomically(&dest, |f| f.write_all(b"new export").map_err(|e| e.to_string())).unwrap();
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "new export");

    let db = dir.path().join("tracker.db");
    let store = Store::open(&db).unwrap();
    for p in [db.clone(), dir.path().join("tracker.db-wal"), dir.path().join(".").join("tracker.db")] {
        assert!(store.is_live_file(&p), "{}", p.display());
    }
    assert!(!store.is_live_file(&dest));
}

#[test]
fn csv_export_masks_hidden_projects_and_leaves_unpriced_cost_empty() {
    use tracker_core::export::{export, Format, Granularity};
    let (_m, store) = loaded();
    let demo = store.projects().unwrap().into_iter().find(|p| p.name == "demo-app").unwrap();
    store.set_project_hidden(demo.id, true).unwrap();
    let mut buf = Vec::new();
    let range = Range { from_ms: 0, to_ms: i64::MAX / 2 };
    let n = export(&store, &PriceBook::default_book(), range, &Filter::default(), &tz(), Granularity::Events, Format::Csv, false, &mut buf).unwrap();
    let text = String::from_utf8(buf).unwrap();
    assert_eq!(n, 9);
    assert_eq!(text.lines().count(), 10);
    assert!(!text.contains("demo-app"));
    assert!(text.contains(&format!("project-{}", demo.id)));
    assert!(text.contains(",Cowork,"));
    let review = text.lines().find(|l| l.contains("codex-auto-review")).unwrap();
    assert!(review.contains(",,exact,"), "{review}");

    // the semicolon form for Excel where the comma is the decimal mark
    let mut semi = Vec::new();
    export(&store, &PriceBook::default_book(), range, &Filter::default(), &tz(), Granularity::Events, Format::CsvSemicolon, false, &mut semi).unwrap();
    let semi = String::from_utf8(semi).unwrap();
    assert!(semi.starts_with("time;tool;client;model;project;"));
    assert_eq!(semi.lines().count(), 10);
    let priced = semi.lines().skip(1).find(|l| !l.contains("codex-auto-review")).unwrap();
    let cost = priced.split(';').nth(11).unwrap();
    assert!(cost.contains(',') && !cost.contains('.'), "{priced}");

    let mut daily = Vec::new();
    export(&store, &PriceBook::default_book(), range, &Filter::default(), &tz(), Granularity::Daily, Format::Json, true, &mut daily).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&daily).unwrap();
    let total: u64 = v.as_array().unwrap().iter().map(|r| r["events"].as_u64().unwrap()).sum();
    assert_eq!(total, 9);
    assert!(!String::from_utf8(daily).unwrap().contains("Cowork"));
}

#[test]
fn reading_followed_by_more_usage_is_marked_behind() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let read_at = now - 3_600_000;
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            // before the reading: already in it
            ev("before", read_at - 60_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 1_000, 0),
            // Codex use says nothing about the Claude window
            ev("cx", now - 1_200_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 1_000, 0),
        ])
        .unwrap();
        tx.insert_limits(&[snap(read_at, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 6.0, None, None, "claude_plan_history")]).unwrap();
        tx.commit().unwrap();
    }
    let book = PriceBook::default_book();
    assert_eq!(limits_view(&store, &book, now, &[]).unwrap()[0].state, LimitState::Fresh);

    {
        let mut tx = store.transaction().unwrap();
        // five minutes after the reading: not in it, however long ago the reading was
        tx.upsert_events(&[ev("soon", read_at + 300_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\a", 1_000_000, 0)]).unwrap();
        tx.commit().unwrap();
    }
    // while the reading is recent a refresh is expected, so it still counts as current
    assert_eq!(limits_view(&store, &book, read_at + 360_000, &[]).unwrap()[0].state, LimitState::Fresh);
    let v = &limits_view(&store, &book, now, &[]).unwrap()[0];
    assert_eq!(v.state, LimitState::Behind);
    // the reading stays available, with what it does not include yet
    assert_eq!(v.used_pct, Some(6.0));
    assert_eq!((v.usage_since.events, v.usage_since.tokens.input), (1, 1_000_000));

    // a newer reading includes that use
    {
        let mut tx = store.transaction().unwrap();
        tx.insert_limits(&[snap(now - 60_000, Provider::Anthropic, Tool::ClaudeDesktop, "five_hour", 30.0, None, None, "claude_plan_history")]).unwrap();
        tx.commit().unwrap();
    }
    let v = &limits_view(&store, &book, now, &[]).unwrap()[0];
    assert_eq!((v.state, v.used_pct, v.usage_since.events), (LimitState::Fresh, Some(30.0), 0));
}

#[test]
fn an_old_reading_inside_its_window_is_only_the_last_known_value() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let day = 86_400_000;
    {
        let mut tx = store.transaction().unwrap();
        // read six days ago, no local use since: the web or another device may have used it
        tx.insert_limits(&[
            snap(now - 6 * day, Provider::Anthropic, Tool::ClaudeCode, "seven_day", 40.0, Some((now + day) / 1000), None, "claude_usage"),
            snap(now - 3 * 3_600_000, Provider::Anthropic, Tool::ClaudeCode, "five_hour", 20.0, Some((now + 3_600_000) / 1000), None, "claude_usage"),
        ])
        .unwrap();
        tx.commit().unwrap();
    }
    let views = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap();
    let week = views.iter().find(|v| v.window == "seven_day").unwrap();
    assert_eq!((week.state, week.used_pct, week.usage_since.events), (LimitState::Behind, Some(40.0), 0));
    assert!(week.forecast.is_none());
    let five = views.iter().find(|v| v.window == "five_hour").unwrap();
    assert_eq!(five.state, LimitState::Fresh);
    assert!(five.forecast.is_some());
}

#[test]
fn per_model_windows_count_only_their_model_family() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            ev("o", now - 3_600_000, Tool::ClaudeCode, "claude-opus-5", r"C:\p\a", 1_000, 0),
            ev("s", now - 3_000_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\b", 9_000, 0),
            ev("s2", now - 1_200_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\p\b", 9_000, 0),
        ])
        .unwrap();
        tx.insert_limits(&[snap(now - 1_800_000, Provider::Anthropic, Tool::ClaudeCode, "seven_day_opus", 30.0, Some((now + 86_400_000) / 1000), None, "claude_usage")])
            .unwrap();
        tx.commit().unwrap();
    }
    let v = &limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap()[0];
    // Sonnet use after the reading does not make the Opus window outdated
    assert_eq!(v.state, LimitState::Fresh);
    assert_eq!(v.window_usage.events, 1);
    assert_eq!(v.projects.len(), 1);
    assert!((v.projects[0].share - 1.0).abs() < 1e-9);
}

#[test]
fn unpriced_use_keeps_its_share_of_a_limit() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            ev("a", now - 3_600_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 1_000, 0),
            ev("b", now - 3_000_000, Tool::Codex, "codex-auto-review", r"C:\p\b", 3_000, 0),
        ])
        .unwrap();
        tx.insert_limits(&[snap(now - 60_000, Provider::OpenAI, Tool::Codex, "five_hour", 40.0, Some((now + 3_600_000) / 1000), None, "codex_rollout")])
            .unwrap();
        tx.commit().unwrap();
    }
    let v = &limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap()[0];
    // by tokens, since a cost share would give the unpriced project nothing
    assert_eq!(v.projects.len(), 2);
    assert!((v.projects[0].share - 0.75).abs() < 1e-9);
    assert!((v.projects[0].estimated_pct.unwrap() - 30.0).abs() < 1e-9);
}

#[test]
fn custom_ranges_are_ordered_bounded_and_never_overflow() {
    use chrono::NaiveDate;
    use tracker_core::analytics::MAX_RANGE_DAYS;
    let now = ms(2026, 10, 2, 12, 0);
    let day = 86_400_000;
    let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
    let r = period_range(Period::Custom { from: d(2026, 9, 5), to: d(2026, 9, 5) }, &tz(), now, None);
    assert_eq!(r.to_ms - r.from_ms, day);
    let r = period_range(Period::Custom { from: d(2026, 9, 5), to: d(2026, 9, 1) }, &tz(), now, None);
    assert_eq!(r.to_ms - r.from_ms, 5 * day);
    // far too wide: the newest ten years are kept
    let r = period_range(Period::Custom { from: d(1900, 1, 1), to: d(2026, 9, 30) }, &tz(), now, None);
    assert_eq!((r.to_ms - r.from_ms) / day, MAX_RANGE_DAYS as i64);
    assert_eq!(r.to_ms, period_range(Period::Custom { from: d(2026, 9, 30), to: d(2026, 9, 30) }, &tz(), now, None).to_ms);
    for (a, b) in [(NaiveDate::MIN, NaiveDate::MAX), (NaiveDate::MAX, NaiveDate::MAX), (NaiveDate::MIN, NaiveDate::MIN)] {
        let r = period_range(Period::Custom { from: a, to: b }, &tz(), now, None);
        assert!(r.from_ms < r.to_ms && (r.to_ms - r.from_ms) / day <= MAX_RANGE_DAYS as i64);
        let store = Store::open_in_memory().unwrap();
        let rep = report(&store, &PriceBook::default_book(), r, &Filter::default(), &tz(), i64::MAX).unwrap();
        assert!(rep.daily.len() as u64 <= MAX_RANGE_DAYS);
    }
    // an event far in the past does not stretch "all time" without bound
    let r = period_range(Period::All, &tz(), now, Some(ms(1971, 1, 1, 0, 0)));
    assert_eq!((r.to_ms - r.from_ms) / day, MAX_RANGE_DAYS as i64);
}

#[test]
fn cache_reuse_counts_codex_models_that_log_their_writes() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let cached = |key: &str, model: &str, read: u64, write: u64| {
        let mut e = ev(key, now - 3_600_000, Tool::Codex, model, r"C:\p\a", 100, 10);
        e.tokens.cache_read = read;
        e.tokens.cache_write = write;
        e
    };
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[cached("w", "gpt-6-sol", 0, 1_000), cached("r", "gpt-6-sol", 4_000, 0), cached("old", "gpt-5.3-codex", 9_000, 0)]).unwrap();
        tx.commit().unwrap();
    }
    let range = Range { from_ms: now - 86_400_000, to_ms: now };
    let book = PriceBook::default_book();
    let r = report(&store, &book, range, &Filter::default(), &tz(), i64::MAX).unwrap();
    assert_eq!((r.totals.cache_read_with_writes, r.totals.cache_write_with_reads), (4_000, 1_000));
    // the day and the subagent page count reuse as the Cache page does
    let day = tracker_core::insights::day_detail(&store, &book, chrono::NaiveDate::from_ymd_opt(2026, 10, 2).unwrap(), &Filter::default(), &tz()).unwrap();
    let sub = tracker_core::insights::subagent_cache(&store, &book, range, &Filter::default(), &tz()).unwrap();
    for t in [&day.totals, &sub.main, &sub.rows[0].totals] {
        assert_eq!((t.cache_read_with_writes, t.cache_write_with_reads), (4_000, 1_000));
    }
}

#[test]
fn another_tools_cache_writes_do_not_count_old_codex_reads() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let cached = |key: &str, tool: Tool, read: u64, write: u64| {
        let mut e = ev(key, now - 3_600_000, tool, "gpt-5.3-codex", r"C:\p\a", 100, 10);
        e.tokens.cache_read = read;
        e.tokens.cache_write = write;
        e
    };
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[cached("old", Tool::Codex, 9_000, 0), cached("oc", Tool::OpenCode, 0, 1_000)]).unwrap();
        tx.commit().unwrap();
    }
    let range = Range { from_ms: now - 86_400_000, to_ms: now };
    let book = PriceBook::default_book();
    let all = report(&store, &book, range, &Filter::default(), &tz(), i64::MAX).unwrap();
    assert_eq!((all.totals.cache_read_with_writes, all.totals.cache_write_with_reads), (0, 1_000), "the Codex reads stay out, as with Codex alone");
    let codex = report(&store, &book, range, &Filter { tools: vec![Tool::Codex], ..Filter::default() }, &tz(), i64::MAX).unwrap();
    assert_eq!(codex.totals.cache_read_with_writes, 0);
}

#[test]
fn antigravity_pools_count_only_their_own_models() {
    let now = 1_791_440_000_000;
    let resets = (now + 3_600_000) / 1000;
    let mut store = Store::open_in_memory().unwrap();
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            ev("g1", now - 3_600_000, Tool::Antigravity, "gemini-3.8-flash-n", r"C:\p\a", 4_000, 0),
            ev("g2", now - 1_800_000, Tool::Antigravity, "gemini-3-flash-a", r"C:\p\b", 1_000, 0),
            ev("c1", now - 1_200_000, Tool::Antigravity, "claude-opus-4-6-thinking", r"C:\p\a", 2_000, 0),
            // another provider's model with "gemini" nowhere near Antigravity
            ev("x", now - 600_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 9_000, 0),
        ])
        .unwrap();
        let pool = |id: &str, used: f64| LimitSnapshot {
            limit_id: id.into(),
            ..snap(now - 60_000, Provider::Google, Tool::Antigravity, "five_hour", used, Some(resets), None, "antigravity_cli_usage")
        };
        tx.insert_limits(&[pool("gemini", 30.0), pool("3p", 10.0)]).unwrap();
        tx.commit().unwrap();
    }
    let views = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap();
    let find = |id: &str| views.iter().find(|v| v.provider == Provider::Google && v.limit_id == id).unwrap();
    assert_eq!((find("gemini").used_pct, find("gemini").window_usage.events), (Some(30.0), 2));
    assert_eq!((find("3p").used_pct, find("3p").window_usage.events), (Some(10.0), 1));
    assert_eq!(find("3p").projects.len(), 1);

    // a budget the user set for Antigravity covers both pools
    let th = [Threshold { provider: Provider::Google, window: "seven_day".into(), tokens: Some(70_000), cost_usd: None }];
    let v = limits_view(&store, &PriceBook::default_book(), now, &th).unwrap();
    let b = v.iter().find(|v| v.provider == Provider::Google && v.window == "seven_day").unwrap();
    assert_eq!((b.window_usage.events, b.used_pct), (3, Some(10.0)));
}

#[test]
fn an_idle_antigravity_pool_does_not_show_its_ended_window_as_use() {
    let now = 1_791_440_000_000;
    let mut store = Store::open_in_memory().unwrap();
    let mut tx = store.transaction().unwrap();
    // used in a window that has since ended; the CLI now says 1970 for it, read as no reset
    tx.upsert_events(&[ev("c1", now - 2 * 3_600_000, Tool::Antigravity, "claude-opus-4-6-thinking", r"C:\p\a", 2_000, 0)]).unwrap();
    let idle = LimitSnapshot { limit_id: "3p".into(), ..snap(now - 60_000, Provider::Google, Tool::Antigravity, "five_hour", 0.0, None, None, "antigravity_cli_usage") };
    tx.insert_limits(&[idle]).unwrap();
    tx.commit().unwrap();
    let views = limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap();
    let v = views.iter().find(|v| v.provider == Provider::Google && v.limit_id == "3p").unwrap();
    assert_eq!((v.used_pct, v.window_usage.events), (Some(0.0), 0));
}

#[test]
fn a_codex_pool_besides_the_main_one_counts_no_local_request() {
    use tracker_core::history::{add_local_usage, limit_history};
    let now = 1_791_440_000_000;
    let resets = Some((now + 3_600_000) / 1000);
    let mut store = Store::open_in_memory().unwrap();
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            ev("a", now - 3_600_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 4_000, 0),
            // sent after the newest readings
            ev("b", now - 300_000, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 1_000, 0),
        ])
        .unwrap();
        let read = |id: &str, ago: i64, used: f64| LimitSnapshot {
            limit_id: id.into(),
            ..snap(now - ago, Provider::OpenAI, Tool::Codex, "five_hour", used, resets, Some("pro"), "codex_rollout")
        };
        tx.insert_limits(&[read("codex", 7_200_000, 10.0), read("codex", 1_800_000, 30.0), read("codex_premium", 7_200_000, 5.0), read("codex_premium", 1_800_000, 20.0)]).unwrap();
        tx.commit().unwrap();
    }
    let book = PriceBook::default_book();
    let views = limits_view(&store, &book, now, &[]).unwrap();
    let find = |id: &str| views.iter().find(|v| v.limit_id == id).unwrap();
    let main = find("codex");
    assert_eq!((main.window_usage.events, main.state), (2, LimitState::Behind));
    let other = find("codex_premium");
    assert_eq!((other.used_pct, other.state), (Some(20.0), LimitState::Fresh), "a request that names no pool does not put it behind");
    assert_eq!((other.window_usage.events, other.usage_since.events), (0, 0));
    assert!(other.projects.is_empty());
    assert_eq!(other.unlogged_pct, None, "nor do its rises read as use from elsewhere");

    let mut h = limit_history(&store, now, 7).unwrap();
    add_local_usage(&mut h, &store, &book).unwrap();
    let local = |id: &str| h.series.iter().find(|s| s.limit_id == id).unwrap().windows[0].local.requests;
    assert_eq!((local("codex"), local("codex_premium")), (2, 0));
}

#[test]
fn daily_export_keeps_two_folders_of_the_same_name_apart() {
    use tracker_core::export::{export, Format, Granularity};
    let mut store = Store::open_in_memory().unwrap();
    let at = ms(2026, 10, 2, 12, 0);
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            ev("a", at, Tool::ClaudeCode, "claude-sonnet-5", r"C:\a\api", 1_000, 0),
            ev("b", at + 60_000, Tool::ClaudeCode, "claude-sonnet-5", r"C:\b\api", 2_000, 0),
        ])
        .unwrap();
        tx.commit().unwrap();
    }
    let mut daily = Vec::new();
    let range = Range { from_ms: 0, to_ms: i64::MAX / 2 };
    export(&store, &PriceBook::default_book(), range, &Filter::default(), &tz(), Granularity::Daily, Format::Json, false, &mut daily).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&daily).unwrap();
    let inputs: Vec<u64> = v.as_array().unwrap().iter().map(|r| r["input"].as_u64().unwrap()).collect();
    assert_eq!(inputs.len(), 2, "{v}");
    assert_eq!(inputs.iter().sum::<u64>(), 3_000);
}

#[test]
fn the_month_spend_counts_the_calendar_month_and_projects_only_after_its_first_tenth() {
    let (_m, store) = loaded();
    let book = PriceBook::default_book();
    let early = month_spend(&store, &book, &tz(), ms(2026, 9, 3, 13, 0)).unwrap();
    assert_eq!(early.month, "2026-09-01");
    assert!(close(early.spent_usd, 0.0404965), "every fixture is in September: {}", early.spent_usd);
    assert_eq!(early.projected_usd, None, "day 3 of 30 is too early");

    let now = ms(2026, 9, 16, 9, 0);
    let mid = month_spend(&store, &book, &tz(), now).unwrap();
    let share = (now - mid.starts_ms) as f64 / (mid.ends_ms - mid.starts_ms) as f64;
    assert!((share - 15.5 / 30.0).abs() < 1e-9, "{share}");
    assert!(close(mid.projected_usd.unwrap(), mid.spent_usd / share));

    let october = month_spend(&store, &book, &tz(), ms(2026, 10, 2, 9, 0)).unwrap();
    assert_eq!((october.month.as_str(), october.spent_usd), ("2026-10-01", 0.0));
}

#[test]
fn requests_of_no_known_account_are_not_taken_for_use_from_elsewhere() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let resets = (now + 2 * 3_600_000) / 1000;
    let min = 60_000;
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            ev("mine", now - 100 * min, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 1_000, 0),
            ev("other", now - 200 * min, Tool::Codex, "gpt-5.6-terra", r"C:\p\a", 1_000, 0),
            // sent between the account in use's readings, by an account no evidence names
            ev("unknown", now - 40 * min, Tool::Codex, "gpt-5.6-terra", r"C:\p\b", 1_000, 0),
        ])
        .unwrap();
        tx.insert_limits(&[
            snap(now - 170 * min, Provider::OpenAI, Tool::Codex, "five_hour", 50.0, Some(resets + 3_600), Some("plus"), "codex_rollout"),
            snap(now - 60 * min, Provider::OpenAI, Tool::Codex, "five_hour", 20.0, Some(resets), Some("plus"), "codex_live"),
            snap(now - 5 * min, Provider::OpenAI, Tool::Codex, "five_hour", 40.0, Some(resets), Some("plus"), "codex_live"),
        ])
        .unwrap();
        tx.commit().unwrap();
    }
    let c = store.conn();
    c.execute_batch(
        "UPDATE usage_event SET owner = 'a' WHERE key = 'mine';
         UPDATE usage_event SET owner = 'b' WHERE key = 'other';
         UPDATE limit_snapshot SET owner = 'b' WHERE source = 'codex_rollout';
         UPDATE limit_snapshot SET owner = 'a' WHERE source = 'codex_live';",
    )
    .unwrap();
    let book = PriceBook::default_book();
    let in_use = |s: &Store, at| limits_view(s, &book, at, &[]).unwrap().into_iter().find(|v| v.active && v.window == "five_hour").unwrap();

    let v = in_use(&store, now);
    assert_eq!((v.account.as_deref(), v.state), (Some("a"), LimitState::Fresh));
    let unknown = v.projects.iter().find(|p| p.unknown_account).expect("a share of its own");
    assert!(close(unknown.estimated_pct.unwrap(), 20.0), "the 20 → 40 rise had only that request");
    assert_eq!(v.unlogged_pct, None, "before, the 20 → 40 rise counted as use from elsewhere");
    assert_eq!(v.window_usage.events, 1, "it is not counted as the account's own use");

    // after the newest reading, such a request may be the account in use's: the reading may be behind
    let later = now + 15 * min;
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[ev("unknown-later", now + 10 * min, Tool::Codex, "gpt-5.6-terra", r"C:\p\b", 1_000, 0)]).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(in_use(&store, later).state, LimitState::Behind);
}

#[test]
fn a_window_a_newer_full_read_leaves_out_goes_once_it_is_over() {
    let mut store = Store::open_in_memory().unwrap();
    let now = ms(2026, 10, 2, 12, 0);
    let read = |at, window: &str, resets: i64| snap(at, Provider::Anthropic, Tool::ClaudeCode, window, 30.0, Some(resets / 1000), None, "claude_code_usage");
    let week = now + 3 * 86_400_000;
    {
        let mut tx = store.transaction().unwrap();
        tx.insert_limits(&[read(now - 3 * 3_600_000, "five_hour", now + 3_600_000), read(now - 3 * 3_600_000, "seven_day", week), read(now - 3 * 3_600_000, "seven_day_opus", now - 3_600_000)]).unwrap();
        tx.commit().unwrap();
    }
    let book = PriceBook::default_book();
    let opus = |s: &Store| limits_view(s, &book, now, &[]).unwrap().into_iter().find(|v| v.window == "seven_day_opus").map(|v| v.state);
    assert_eq!(opus(&store), Some(LimitState::Reset), "no newer read yet: the reset shows");
    {
        let mut tx = store.transaction().unwrap();
        tx.insert_limits(&[read(now - 600_000, "five_hour", now + 3_600_000), read(now - 600_000, "seven_day", week)]).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(opus(&store), None, "Claude no longer reports it");
}

const HOUR: i64 = 3_600_000;

#[test]
fn days_keep_their_local_bounds_across_a_daylight_saving_change() {
    use chrono::NaiveDate;
    use tracker_core::analytics::start_of_day;
    let cet = Dst::europe();
    let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    let local = |m, day, h, mi| cet.with_ymd_and_hms(2026, m, day, h, mi, 0).earliest().unwrap().timestamp_millis();
    assert_eq!(start_of_day(&cet, d(3, 30)) - start_of_day(&cet, d(3, 29)), 23 * HOUR);
    assert_eq!(start_of_day(&cet, d(10, 26)) - start_of_day(&cet, d(10, 25)), 25 * HOUR);
    // clocks that jump two hours at midnight: the day starts at 02:00
    let jump = Dst { std: 0, dst: 7200, start: 1_774_742_400, end: 1_800_000_000 };
    assert_eq!(start_of_day(&jump, d(3, 29)), 1_774_742_400_000);

    // today until 09:00 compares with yesterday until 09:00, however long yesterday was
    let spring = Range { from_ms: start_of_day(&cet, d(3, 30)), to_ms: start_of_day(&cet, d(3, 31)) };
    assert_eq!(spring.previous_until(&cet, local(3, 30, 9, 0)), Range { from_ms: start_of_day(&cet, d(3, 29)), to_ms: local(3, 29, 9, 0) });
    let autumn = Range { from_ms: start_of_day(&cet, d(10, 26)), to_ms: start_of_day(&cet, d(10, 27)) };
    assert_eq!(autumn.previous_until(&cet, local(10, 26, 9, 0)).to_ms, local(10, 25, 9, 0));
    assert_eq!(autumn.previous_until(&cet, local(10, 26, 2, 30)).to_ms, ms(2026, 10, 25, 0, 30), "02:30 came twice that day: the first");
    assert_eq!(spring.previous_until(&cet, local(3, 30, 2, 30)).to_ms, start_of_day(&cet, d(3, 29)) + 150 * 60_000, "02:30 never came: as long after midnight");

    // a week across the change is seven local days, and so is the one before it
    let week = period_range(Period::Days7, &cet, local(3, 31, 12, 0), None);
    assert_eq!((week.from_ms, week.to_ms), (start_of_day(&cet, d(3, 25)), start_of_day(&cet, d(4, 1))));
    assert_eq!(week.previous(&cet), Range { from_ms: start_of_day(&cet, d(3, 18)), to_ms: week.from_ms });
}

#[test]
fn a_day_whose_midnight_is_skipped_starts_when_its_clock_does() {
    use chrono::NaiveDate;
    use tracker_core::analytics::{local_date, start_of_day};
    // clocks go from 24:00 at UTC-4 to 01:00 at UTC-3, as in Chile
    let zone = Dst { std: -4 * 3600, dst: -3 * 3600, start: 1_788_667_200, end: 1_806_807_600 };
    let day = NaiveDate::from_ymd_opt(2026, 9, 6).unwrap();
    assert_eq!(start_of_day(&zone, day), ms(2026, 9, 6, 4, 0), "01:00, the first time that day has");
    assert_eq!(local_date(&zone, start_of_day(&zone, day)), day);
    assert_eq!(local_date(&zone, start_of_day(&zone, day) - 1), day.pred_opt().unwrap());
    let today = period_range(Period::Today, &zone, ms(2026, 9, 6, 15, 0), None);
    assert_eq!((today.from_ms, today.to_ms - today.from_ms), (ms(2026, 9, 6, 4, 0), 23 * HOUR));
}

fn fresh_err(store: &mut Store, path: &std::path::Path) -> tracker_core::rusqlite::Error {
    store.merge_from(path).expect_err("refused")
}

#[test]
fn a_models_efforts_add_up_to_the_model_and_one_without_any_is_left_out() {
    let mut store = Store::open_in_memory().unwrap();
    let at = |key: &str, model: &str, effort: Option<&str>, input: u64| UsageEvent {
        effort: effort.map(str::to_owned),
        session_id: Some("s".into()),
        ..ev(key, 1_000, Tool::ClaudeCode, model, "/work/app", input, 100)
    };
    let mut tx = store.transaction().unwrap();
    tx.upsert_events(&[
        at("cc:1", "claude-opus-5-6", Some("max"), 9_000),
        at("cc:2", "claude-opus-5-6", Some("xhigh"), 2_000),
        at("cc:3", "claude-opus-5-6", Some("max"), 1_000),
        at("cc:4", "claude-opus-5-6", None, 500),
        at("cc:5", "claude-haiku-4-5", None, 700),
    ])
    .unwrap();
    tx.commit().unwrap();
    let book = PriceBook::default_book();
    let range = Range { from_ms: 0, to_ms: 10_000 };
    let r = report(&store, &book, range, &Filter::default(), &tz(), i64::MAX).unwrap();
    let got: Vec<_> = r.by_effort.iter().map(|g| (g.model.as_str(), g.effort.as_deref(), g.totals.events, g.totals.total_tokens)).collect();
    assert_eq!(got, [("claude-opus-5-6", Some("max"), 2, 10_200), ("claude-opus-5-6", Some("xhigh"), 1, 2_100), ("claude-opus-5-6", None, 1, 600)]);
    let model = r.by_model.iter().find(|g| g.key == "claude-opus-5-6").unwrap();
    assert_eq!(r.by_effort.iter().map(|g| g.totals.total_tokens).sum::<u64>(), model.totals.total_tokens);
    assert!((r.by_effort.iter().map(|g| g.totals.cost_usd).sum::<f64>() - model.totals.cost_usd).abs() < 1e-9);

    let s = tracker_core::insights::sessions(&store, &book, range, &Filter::default()).unwrap();
    let opus = s.sessions[0].models.iter().find(|m| m.model == "claude-opus-5-6").unwrap();
    assert_eq!(opus.efforts, [(Some("max".to_owned()), 2), (None, 1), (Some("xhigh".to_owned()), 1)]);
}
