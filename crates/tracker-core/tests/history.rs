use tracker_core::history::{add_local_usage, build_windows, early_restart, limit_history, plan_advice, AdviceKind, EarlyRestart, Reading};
use tracker_core::model::{Accuracy, LimitSnapshot, Provider, Tokens, Tool, UsageEvent};
use tracker_core::pricing::PriceBook;
use tracker_core::plans::PlansFile;
use tracker_core::store::Store;

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const FIVE: i64 = 5 * HOUR;
/// 2026-10-03 12:00 UTC
const NOW: i64 = 1_791_028_800_000;

fn r(ts: i64, used: f64, resets: Option<i64>) -> Reading {
    Reading { ts_ms: ts, used, resets_ms: resets, plan: None }
}

#[test]
fn a_reading_shown_again_after_its_window_reset_does_not_complete_it() {
    let reset = NOW - 2 * HOUR;
    // last read two hours before its end; a status line then showed the same 40 % after the reset
    let w = build_windows(&[r(reset - 4 * HOUR, 20.0, Some(reset)), r(reset - 2 * HOUR, 40.0, Some(reset)), r(reset + 30 * MIN, 40.0, Some(reset))], FIVE, NOW);
    assert_eq!(w.len(), 1);
    assert!(!w[0].complete, "its peak may have come after the last real reading");
    assert_eq!(w[0].last_ms, reset - 2 * HOUR);
    // a reading stamped a moment past the reset (sources round) still watched it to its end
    let w = build_windows(&[r(reset - 4 * HOUR, 20.0, Some(reset)), r(reset + MIN, 40.0, Some(reset))], FIVE, NOW);
    assert!(w[0].complete);
    // nor does a window read only after its end count as watched
    let w = build_windows(&[r(reset + 30 * MIN, 40.0, Some(reset))], FIVE, NOW);
    assert!(!w[0].complete);
}

#[test]
fn readings_naming_almost_the_same_reset_are_one_window() {
    let reset = NOW - 2 * HOUR;
    let w = build_windows(
        &[r(reset - 4 * HOUR, 10.0, Some(reset)), r(reset - 3 * HOUR, 30.0, Some(reset - 1000)), r(reset - 10 * MIN, 42.0, Some(reset))],
        FIVE,
        NOW,
    );
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].peak_pct, w[0].readings, w[0].resets_at_ms, w[0].start_ms), (42.0, 3, Some(reset), Some(reset - FIVE)));
    assert!(w[0].complete, "read 10 minutes before its reset");
    assert!(!w[0].full && !w[0].in_progress);
}

#[test]
fn a_window_not_read_near_its_end_is_incomplete_and_a_full_one_is_always_complete() {
    let a = NOW - 10 * HOUR;
    let b = NOW - 2 * HOUR;
    let w = build_windows(
        &[
            r(a - 4 * HOUR, 20.0, Some(a)), // last read 4 h before its reset
            r(b - 4 * HOUR, 60.0, Some(b)),
            r(b - 3 * HOUR, 100.0, Some(b)), // full 3 h before its reset
        ],
        FIVE,
        NOW,
    );
    assert_eq!(w.len(), 2);
    assert!(!w[0].complete);
    assert!(w[1].full && w[1].complete);
    assert_eq!(w[1].full_minutes, Some(180));
}

#[test]
fn a_reset_granted_inside_a_full_window_ends_its_full_time() {
    let b = NOW - 2 * HOUR;
    let w = build_windows(
        &[
            r(b - 4 * HOUR, 100.0, Some(b)),
            r(b - 3 * HOUR, 100.0, Some(b)),
            // the provider reset it without moving its end; later readings confirm it
            r(b - 3 * HOUR + 10 * MIN, 1.0, Some(b)),
            r(b - 2 * HOUR, 8.0, Some(b)),
        ],
        FIVE,
        NOW,
    );
    assert_eq!(w.len(), 1);
    assert!(w[0].full);
    assert_eq!(w[0].full_minutes, Some(60), "full until the last reading before the reset, not until the window's end");
}

#[test]
fn a_window_filled_again_after_a_granted_reset_counts_only_its_full_stretches() {
    let b = NOW + 3 * HOUR;
    let start = b - FIVE;
    let reads: Vec<Reading> = [(10, 100.0), (20, 100.0), (40, 1.0), (60, 2.0), (90, 100.0), (100, 100.0)].iter().map(|&(m, used)| r(start + m * MIN, used, Some(b))).collect();
    let w = build_windows(&reads, FIVE, start + 100 * MIN);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].full_minutes, Some(20), "the twenty minutes at 1-2 % between the two full stretches are not full time");
}

#[test]
fn a_window_reset_early_ends_where_the_next_one_begins() {
    // Codex named a new five-hour window an hour into the old one: the old one was reset then
    let a = NOW - 10 * HOUR;
    let b = a + HOUR;
    let w = build_windows(
        &[
            r(a - 5 * HOUR, 30.0, Some(a)),
            r(a - 4 * HOUR - 5 * MIN, 95.0, Some(a)),
            r(a - 4 * HOUR, 2.0, Some(b)),
            r(a - 3 * HOUR, 40.0, Some(b)),
            r(b - 10 * MIN, 61.0, Some(b)),
        ],
        FIVE,
        NOW,
    );
    assert_eq!(w.len(), 2);
    assert_eq!((w[0].resets_at_ms, w[0].end_ms), (Some(a), Some(a - 4 * HOUR)));
    assert!(w[0].complete, "read five minutes before the early reset");
    assert_eq!(w[0].peak_pct, 95.0);
    assert_eq!((w[1].end_ms, w[1].peak_pct), (Some(b), 61.0));
}

#[test]
fn a_window_reset_early_ends_where_the_next_one_began_before_its_first_reading() {
    // the new window began at b - 5 h; it was first read 20 minutes later
    let a = NOW - 10 * HOUR;
    let b = a + HOUR;
    let w = build_windows(&[r(a - 5 * HOUR, 30.0, Some(a)), r(a - 4 * HOUR + 20 * MIN, 2.0, Some(b)), r(b - 10 * MIN, 61.0, Some(b))], FIVE, NOW);
    assert_eq!((w[0].end_ms, w[1].start_ms), (Some(a - 4 * HOUR), Some(a - 4 * HOUR)), "no time counts toward both");

    // a reset moved later by hours names no window that began before the earlier one's readings
    let moved = build_windows(&[r(a - 5 * HOUR, 30.0, Some(a)), r(a - HOUR, 80.0, Some(a)), r(a + 30 * MIN, 5.0, Some(a + 3 * HOUR))], FIVE, NOW);
    assert_eq!((moved[0].end_ms, moved[0].last_ms), (Some(a), a - HOUR), "its own readings stay in it");
}

#[test]
fn readings_that_contradict_the_reset_times_never_put_one_request_in_two_windows() {
    // the old window was still read 5 minutes after the new one's computed start, the new one
    // first 20 minutes after it, and one request came in between
    let a = NOW - 10 * HOUR;
    let b = a + HOUR;
    let start = b - FIVE;
    let reads = [r(a - 5 * HOUR, 30.0, Some(a)), r(start + 5 * MIN, 40.0, Some(a)), r(start + 20 * MIN, 12.0, Some(b))];
    let w = build_windows(&reads, FIVE, NOW);
    assert_eq!(w.len(), 2, "{w:#?}");
    assert_eq!((w[0].end_ms, w[1].start_ms), (Some(start + 20 * MIN), Some(start + 20 * MIN)));

    let mut store = store_with(reads.iter().map(|x| snap(x.ts_ms, Provider::Anthropic, "five_hour", x.used, x.resets_ms.unwrap(), None)).collect());
    let mut tx = store.transaction().unwrap();
    tx.upsert_events(&[usage("between", start + 10 * MIN, 1_000_000)]).unwrap();
    tx.commit().unwrap();
    let mut h = limit_history(&store, NOW, 7).unwrap();
    add_local_usage(&mut h, &store, &PriceBook::default_book()).unwrap();
    let s = h.series.iter().find(|s| s.window == "five_hour").unwrap();
    assert_eq!(s.windows.iter().map(|w| w.local.requests).sum::<u64>(), 1);
}

#[test]
fn an_unused_window_that_is_dropped_does_not_cut_the_next_one_short() {
    // the new window began at b - 5 h; an unused one was still read 4 minutes after that, and the
    // new one first 20 minutes after it
    let a = NOW - 10 * HOUR;
    let b = a + HOUR;
    let start = b - FIVE;
    let w = build_windows(&[r(start + 4 * MIN, 0.0, Some(a)), r(start + 20 * MIN, 12.0, Some(b))], FIVE, NOW);
    assert_eq!(w.len(), 1, "{w:#?}");
    assert_eq!(w[0].start_ms, Some(start), "its use from its start counts");
}

#[test]
fn an_unused_window_that_is_dropped_does_not_cut_the_one_before_it_short() {
    // a lone 0% reading naming another reset came between two readings of the used window, and
    // one request came after it
    let a = NOW - 12 * HOUR;
    let b = a + 6 * HOUR;
    let reads = [r(a - 5 * HOUR, 30.0, Some(a)), r(a - 3 * HOUR, 0.0, Some(a + 2 * HOUR)), r(a - HOUR, 55.0, Some(a)), r(b - 4 * HOUR, 20.0, Some(b))];
    let w = build_windows(&reads, FIVE, NOW);
    assert_eq!(w.len(), 2, "{w:#?}");
    assert_eq!(w[0].end_ms, Some(a), "it runs to its own reset");

    let mut store = store_with(reads.iter().map(|x| snap(x.ts_ms, Provider::Anthropic, "five_hour", x.used, x.resets_ms.unwrap(), None)).collect());
    let mut tx = store.transaction().unwrap();
    tx.upsert_events(&[usage("after-the-zero", a - 2 * HOUR, 1_000_000)]).unwrap();
    tx.commit().unwrap();
    let mut h = limit_history(&store, NOW, 7).unwrap();
    add_local_usage(&mut h, &store, &PriceBook::default_book()).unwrap();
    let s = h.series.iter().find(|s| s.window == "five_hour").unwrap();
    assert_eq!(s.windows.iter().map(|w| w.local.requests).collect::<Vec<_>>(), [1, 0]);
}

#[test]
fn a_reading_without_a_reset_after_a_new_window_read_at_zero_joins_the_new_window() {
    // the old window stood at 95% when another source read a new one at 0%; a request came, then
    // a reading at 25%, with or without the new reset
    let a = NOW - 10 * HOUR;
    let t0 = a - 3 * HOUR;
    let b = t0 + FIVE;
    for named in [Some(b), None] {
        let reads = [(a - 5 * HOUR, 40.0, Some(a)), (t0 - 10 * MIN, 95.0, Some(a)), (t0, 0.0, Some(b)), (t0 + HOUR, 25.0, named)];
        let snaps = reads.iter().map(|&(ts, used, reset)| LimitSnapshot { resets_at: reset.map(|r| r / 1000), ..snap(ts, Provider::Anthropic, "five_hour", used, 0, None) }).collect();
        let mut store = store_with(snaps);
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[usage("in-the-new-window", t0 + 30 * MIN, 1_000_000)]).unwrap();
        tx.commit().unwrap();
        let mut h = limit_history(&store, NOW, 7).unwrap();
        add_local_usage(&mut h, &store, &PriceBook::default_book()).unwrap();
        let s = h.series.iter().find(|s| s.window == "five_hour").unwrap();
        assert_eq!(s.windows.iter().map(|w| w.local.requests).collect::<Vec<_>>(), [0, 1], "named {named:?}: {:#?}", s.windows);
    }
    // a lower reading without a reset is no part of a window that stood higher before it
    let w = build_windows(&[r(a - 5 * HOUR, 90.0, Some(a)), r(a - 2 * HOUR, 30.0, None)], FIVE, NOW);
    let mut peaks: Vec<f64> = w.iter().map(|w| w.peak_pct).collect();
    peaks.sort_by(f64::total_cmp);
    assert_eq!(peaks, [30.0, 90.0], "two windows");
}

#[test]
fn a_window_restarted_early_at_zero_still_ends_where_the_next_one_was_first_read() {
    // the new window was first read at 0% and used after that
    let a = NOW - 10 * HOUR;
    let b = a + HOUR;
    let w = build_windows(&[r(a - 5 * HOUR, 30.0, Some(a)), r(a - 4 * HOUR, 0.0, Some(b)), r(a - 3 * HOUR, 40.0, Some(b))], FIVE, NOW);
    assert_eq!(w.len(), 2, "{w:#?}");
    assert_eq!((w[0].end_ms, w[1].start_ms), (Some(a - 4 * HOUR), Some(a - 4 * HOUR)));
}

#[test]
fn unused_windows_with_a_moving_reset_are_dropped() {
    // Codex names "now + 5 h" as the reset of a window nobody used yet
    let w = build_windows(&[r(NOW - 20 * MIN, 0.0, Some(NOW - 20 * MIN + FIVE)), r(NOW - 15 * MIN, 0.0, Some(NOW - 15 * MIN + FIVE))], FIVE, NOW);
    assert!(w.is_empty());
}

#[test]
fn readings_without_a_reset_join_their_window_or_split_where_the_value_drops() {
    let reset = NOW - HOUR;
    let w = build_windows(
        &[
            // Claude desktop history: no reset time
            r(NOW - 30 * HOUR, 10.0, None),
            r(NOW - 29 * HOUR, 25.0, None),
            r(NOW - 28 * HOUR + 50 * MIN, 31.0, None), // last reading of that window
            r(NOW - 28 * HOUR + 55 * MIN, 0.0, None),  // reset in between: the value dropped
            r(NOW - 27 * HOUR, 5.0, None),
            // inside a window whose reset another source named
            r(reset - 2 * HOUR, 50.0, None),
            r(reset - 30 * MIN, 64.0, Some(reset)),
        ],
        FIVE,
        NOW,
    );
    assert_eq!(w.len(), 3, "{w:#?}");
    assert_eq!((w[0].peak_pct, w[0].resets_at_ms), (31.0, None));
    assert!(w[0].complete, "the next reading came 5 minutes after the last one");
    assert_eq!(w[1].peak_pct, 5.0);
    assert!(!w[1].complete, "nothing was read near its end");
    assert_eq!((w[2].peak_pct, w[2].readings, w[2].resets_at_ms), (64.0, 2, Some(reset)));
}

fn snap(ts: i64, provider: Provider, window: &str, used: f64, resets_ms: i64, plan: Option<&str>) -> LimitSnapshot {
    LimitSnapshot {
        ts_ms: ts,
        provider,
        tool: if provider == Provider::OpenAI { Tool::Codex } else { Tool::ClaudeCode },
        account: None,
        limit_id: if provider == Provider::OpenAI { "codex".into() } else { String::new() },
        window: window.into(),
        used_pct: Some(used),
        resets_at: Some(resets_ms / 1000),
        status: None,
        plan: plan.map(Into::into),
        source: "test".into(),
        accuracy: Accuracy::Exact,
    }
}

fn store_with(snaps: Vec<LimitSnapshot>) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    let mut tx = store.transaction().unwrap();
    tx.insert_limits(&snaps).unwrap();
    tx.commit().unwrap();
    store
}

/// `weeks` weekly windows ending before NOW plus one five-hour window per day, each watched to
/// its end, at the given peaks.
fn claude_month(week_peak: f64, five_peak: f64, five_full_days: &[i64]) -> Vec<LimitSnapshot> {
    let mut v = Vec::new();
    for k in 0..4 {
        let reset = NOW - k * WEEK - DAY;
        v.push(snap(reset - 3 * DAY, Provider::Anthropic, "seven_day", week_peak / 2.0, reset, Some("max")));
        v.push(snap(reset - 2 * HOUR, Provider::Anthropic, "seven_day", week_peak, reset, Some("max")));
    }
    for d in 1..=27 {
        let reset = NOW - d * DAY;
        let peak = if five_full_days.contains(&d) { 100.0 } else { five_peak };
        v.push(snap(reset - 3 * HOUR, Provider::Anthropic, "five_hour", peak / 2.0, reset, Some("max")));
        v.push(snap(reset - 10 * MIN, Provider::Anthropic, "five_hour", peak, reset, Some("max")));
    }
    v
}

#[test]
fn history_covers_both_windows_and_counts_observed_days() {
    let store = store_with(claude_month(40.0, 30.0, &[]));
    let h = limit_history(&store, NOW, 28).unwrap();
    let five = h.series.iter().find(|s| s.window == "five_hour").unwrap();
    let week = h.series.iter().find(|s| s.window == "seven_day").unwrap();
    assert_eq!(five.windows.len(), 27);
    assert_eq!(week.windows.len(), 4);
    assert!(week.windows.iter().all(|w| w.complete && w.peak_pct == 40.0));
    assert!(h.observed_days[&Provider::Anthropic] >= 27);
}

#[test]
fn readings_every_few_hours_count_at_most_the_period_in_days() {
    // NOW is midday, so 28 days back the readings touch 29 calendar dates
    let snaps = (0..=28 * 6).map(|k| NOW - k * 4 * HOUR).map(|ts| snap(ts, Provider::Anthropic, "five_hour", 10.0, ts + HOUR, None)).collect();
    let h = limit_history(&store_with(snaps), NOW, 28).unwrap();
    assert_eq!(h.observed_days[&Provider::Anthropic], 28);
}

#[test]
fn a_weekly_window_cut_short_by_a_later_one_is_an_early_restart() {
    // one account's week filled up and stopped being read three days before its reset; another
    // account's week, resetting two days later, was read from then on
    let week = |old: i64, new: i64, switch: i64| {
        vec![
            snap(NOW - 4 * DAY, Provider::Anthropic, "seven_day", 70.0, old, None),
            snap(NOW - 3 * DAY, Provider::Anthropic, "seven_day", 100.0, old, None),
            snap(switch, Provider::Anthropic, "seven_day", 12.0, new, None),
            snap(NOW - HOUR, Provider::Anthropic, "seven_day", 20.0, new, None),
        ]
    };
    let (old, new) = (NOW + 2 * DAY, NOW + 4 * DAY);
    let h = limit_history(&store_with(week(old, new, NOW - DAY)), NOW, 14).unwrap();
    let since = NOW - 14 * DAY;
    assert_eq!(early_restart(&h, Provider::Anthropic, since), Some(EarlyRestart { at_ms: NOW - DAY, resets_at_ms: old, peak_pct: 100.0 }));
    assert_eq!(early_restart(&h, Provider::OpenAI, since), None);
    assert_eq!(early_restart(&h, Provider::Anthropic, NOW - HOUR), None, "before the period asked for");
    let mut apart = h.clone();
    for s in &mut apart.series {
        s.by_account = true;
    }
    assert_eq!(early_restart(&apart, Provider::Anthropic, since), None, "told-apart accounts never share a series");

    let moved = limit_history(&store_with(week(old, old + 3 * HOUR, NOW - DAY)), NOW, 14).unwrap();
    assert_eq!(early_restart(&moved, Provider::Anthropic, since), None, "a reset moved by hours");
    let last_day = limit_history(&store_with(week(NOW - DAY + 20 * HOUR, new, NOW - DAY)), NOW, 14).unwrap();
    assert_eq!(early_restart(&last_day, Provider::Anthropic, since), None, "cut short by less than a day");
    let steady = limit_history(&store_with(claude_month(40.0, 30.0, &[])), NOW, 14).unwrap();
    assert_eq!(early_restart(&steady, Provider::Anthropic, since), None);
}

#[test]
fn filled_limits_suggest_the_next_plan_with_its_published_ratio() {
    let store = store_with(claude_month(60.0, 50.0, &[2, 5, 9]));
    let h = limit_history(&store, NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Anthropic, Some("max5x"), &PlansFile::bundled(), NOW);
    assert_eq!(a.kind, AdviceKind::Upgrade);
    assert_eq!(a.suggested.as_deref(), Some("max20x"));
    assert_eq!(a.five_hour.full, 3);
    assert_eq!(a.five_hour.full_minutes, 30, "each was full for its last 10 minutes");
    // Ultra publishes a weekly multiple and no five-hour limit, so no session ratio
    assert_eq!((a.session_ratio, a.suggested_has_no_five_hour), (None, true));
    assert_eq!(a.monthly_delta_usd, Some(100.0));
    assert!(!a.strong);
    // already the largest personal plan
    let top = plan_advice(&h, Provider::Anthropic, Some("max20x"), &PlansFile::bundled(), NOW);
    assert_eq!(top.kind, AdviceKind::AtTop);
}

#[test]
fn low_use_on_a_large_plan_suggests_the_one_below_only_with_enough_room() {
    // Max 5x at 15 % (five-hour) and 12 % (weekly): ×5 on Pro = 75 % and 60 %
    let store = store_with(claude_month(12.0, 15.0, &[]));
    let h = limit_history(&store, NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Anthropic, Some("max5x"), &PlansFile::bundled(), NOW);
    assert_eq!(a.kind, AdviceKind::Downgrade, "{a:#?}");
    assert_eq!(a.suggested.as_deref(), Some("pro"));
    assert_eq!(a.projected_five_hour, Some(75.0));
    assert_eq!(a.projected_weekly_if_same_ratio, Some(60.0));
    assert_eq!(a.monthly_delta_usd, Some(-80.0));

    // at 20 % the plan below would be full (×5 = 100 %): the plan fits as it is
    let store = store_with(claude_month(12.0, 20.0, &[]));
    let h = limit_history(&store, NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Anthropic, Some("max5x"), &PlansFile::bundled(), NOW);
    assert_eq!(a.kind, AdviceKind::Fits);
    assert_eq!(a.projected_five_hour, Some(100.0));

    // Ultra has no five-hour limit to compare with Max 5x's, so it is never told to step down
    let store = store_with(claude_month(12.0, 15.0, &[]));
    let h = limit_history(&store, NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Anthropic, Some("max20x"), &PlansFile::bundled(), NOW);
    assert_eq!((a.kind, a.suggested.as_deref()), (AdviceKind::Fits, None));
}

#[test]
fn openai_gets_no_downgrade_because_no_ratio_is_published() {
    let mut v = Vec::new();
    for d in 1..=20 {
        let reset = NOW - d * DAY;
        v.push(snap(reset - 10 * MIN, Provider::OpenAI, "five_hour", 5.0, reset, Some("pro")));
    }
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::OpenAI, Some("pro"), &PlansFile::bundled(), NOW);
    assert_eq!(a.kind, AdviceKind::Fits);
    assert!(a.suggested.is_none() && a.session_ratio.is_none());
}

#[test]
fn plus_users_hitting_the_five_hour_limit_are_told_pro_has_none() {
    let mut v = Vec::new();
    for d in [1, 3, 6] {
        let reset = NOW - d * DAY;
        v.push(snap(reset - HOUR, Provider::OpenAI, "five_hour", 100.0, reset, Some("plus")));
    }
    // a window recorded under another plan is not counted
    v.push(snap(NOW - 2 * DAY - HOUR, Provider::OpenAI, "five_hour", 100.0, NOW - 2 * DAY, Some("go")));
    // readings on enough days for any advice
    for d in 1..=8 {
        let reset = NOW - d * DAY - 8 * HOUR;
        v.push(snap(reset - HOUR, Provider::OpenAI, "five_hour", 10.0, reset, Some("plus")));
    }
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::OpenAI, Some("plus"), &PlansFile::bundled(), NOW);
    assert_eq!(a.kind, AdviceKind::Upgrade);
    assert_eq!(a.five_hour.full, 3);
    assert_eq!(a.suggested.as_deref(), Some("pro"));
    assert!(a.suggested_has_no_five_hour);
}

#[test]
fn without_enough_days_or_a_plan_nothing_is_recommended() {
    let v = vec![snap(NOW - HOUR, Provider::Anthropic, "five_hour", 40.0, NOW + HOUR, Some("max"))];
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let plans = PlansFile::bundled();
    assert_eq!(plan_advice(&h, Provider::Anthropic, Some("max20x"), &plans, NOW).kind, AdviceKind::Insufficient);
    assert_eq!(plan_advice(&h, Provider::Anthropic, None, &plans, NOW).kind, AdviceKind::NoPlan);
    assert_eq!(plan_advice(&h, Provider::Anthropic, Some("team_premium"), &plans, NOW).kind, AdviceKind::NotApplicable);

    // three five-hour windows filled on one day are still too little to recommend anything
    let v: Vec<LimitSnapshot> = (0..3).map(|k| snap(NOW - (k * 6 + 1) * HOUR, Provider::Anthropic, "five_hour", 100.0, NOW - k * 6 * HOUR, Some("max"))).collect();
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Anthropic, Some("max5x"), &plans, NOW);
    assert_eq!((a.kind, a.five_hour.full, a.suggested.as_deref()), (AdviceKind::Insufficient, 3, None));
}

#[test]
fn a_window_read_on_two_plans_counts_for_neither() {
    let plans = PlansFile::bundled();
    for (before, after) in [("pro", "max"), ("max", "pro")] {
        let mut v = Vec::new();
        // one week Pro filled and then Max read at 10 % (or the other way round), the reset kept
        let mixed = NOW - DAY;
        v.push(snap(mixed - 6 * DAY, Provider::Anthropic, "seven_day", 100.0, mixed, Some(before)));
        for d in 0..5 {
            v.push(snap(mixed - 5 * DAY + d * DAY, Provider::Anthropic, "seven_day", 10.0, mixed, Some(after)));
        }
        // the week before, read on each plan alone and filled
        let pure = mixed - WEEK;
        v.push(snap(pure - 2 * DAY, Provider::Anthropic, "seven_day", 100.0, pure, Some("max")));
        let pro_week = pure - WEEK;
        v.push(snap(pro_week - 2 * DAY, Provider::Anthropic, "seven_day", 100.0, pro_week, Some("pro")));
        let h = limit_history(&store_with(v), NOW, 28).unwrap();
        let max = plan_advice(&h, Provider::Anthropic, Some("max5x"), &plans, NOW);
        assert_eq!((max.weekly.windows, max.weekly.full), (1, 1), "{before} then {after}: only the week read on Max alone");
        let pro = plan_advice(&h, Provider::Anthropic, Some("pro"), &plans, NOW);
        assert_eq!((pro.weekly.windows, pro.weekly.full), (1, 1), "{before} then {after}: only the week read on Pro alone");
    }
}

#[test]
fn a_plan_name_no_listed_plan_has_does_not_drop_the_window() {
    let mut v = Vec::new();
    let reset = NOW - DAY;
    for d in 0..5 {
        v.push(snap(reset - 6 * DAY + d * DAY, Provider::Anthropic, "seven_day", 20.0 * (d + 1) as f64, reset, Some("max")));
    }
    v.push(snap(reset - HOUR, Provider::Anthropic, "seven_day", 100.0, reset, Some("unknown")));
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let max = plan_advice(&h, Provider::Anthropic, Some("max5x"), &PlansFile::bundled(), NOW);
    assert_eq!((max.weekly.windows, max.weekly.full), (1, 1));
}

#[test]
fn codex_team_readings_count_for_the_business_plan() {
    let v = (1..=3)
        .map(|d| {
            let reset = NOW - d * DAY;
            snap(reset - 10 * MIN, Provider::OpenAI, "five_hour", 100.0, reset, Some("team"))
        })
        .collect();
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let plans = PlansFile::bundled();
    let business = plan_advice(&h, Provider::OpenAI, Some("business"), &plans, NOW);
    assert_eq!((business.five_hour.windows, business.five_hour.full), (3, 3));
    let plus = plan_advice(&h, Provider::OpenAI, Some("plus"), &plans, NOW);
    assert_eq!(plus.five_hour.windows, 0, "a Business window says nothing about Plus");
}

#[test]
fn claude_windows_from_another_plan_do_not_count() {
    let mut v = Vec::new();
    // Max now, at 10 % on ten days
    for d in 1..=10 {
        let reset = NOW - d * DAY;
        v.push(snap(reset - 10 * MIN, Provider::Anthropic, "five_hour", 10.0, reset, Some("max")));
    }
    // filled three times while still on Pro
    for d in 20..23 {
        let reset = NOW - d * DAY;
        v.push(snap(reset - 10 * MIN, Provider::Anthropic, "five_hour", 100.0, reset, Some("pro")));
    }
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let plans = PlansFile::bundled();
    let max = plan_advice(&h, Provider::Anthropic, Some("max5x"), &plans, NOW);
    assert_eq!((max.five_hour.windows, max.five_hour.full), (10, 0));
    assert_ne!(max.kind, AdviceKind::Upgrade);
    let pro = plan_advice(&h, Provider::Anthropic, Some("pro"), &plans, NOW);
    assert_eq!((pro.kind, pro.five_hour.full), (AdviceKind::Upgrade, 3));
}

fn usage(key: &str, ts: i64, input: u64) -> UsageEvent {
    UsageEvent {
        key: key.into(),
        ts_ms: ts,
        tool: Tool::ClaudeCode,
        client: None,
        model: "claude-sonnet-5".into(),
        project_path: None,
        session_id: None,
        tokens: Tokens { input, ..Default::default() },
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

#[test]
fn each_window_gets_the_local_use_inside_it_and_a_capacity_from_complete_windows() {
    // two weekly windows watched to their end: 20 % for $2 of use, 40 % for $3
    let w1 = NOW - 9 * DAY;
    let w2 = NOW - 2 * DAY;
    let mut store = store_with(vec![
        snap(w1 - 2 * HOUR, Provider::Anthropic, "seven_day", 20.0, w1, None),
        snap(w2 - 2 * HOUR, Provider::Anthropic, "seven_day", 40.0, w2, None),
        // still running: never part of the capacity
        snap(NOW - HOUR, Provider::Anthropic, "seven_day", 15.0, NOW + 5 * DAY, None),
    ]);
    let mut tx = store.transaction().unwrap();
    // Sonnet 5 input: $2 per 1M
    tx.upsert_events(&[
        usage("u1", w1 - 3 * DAY, 1_000_000),
        usage("u2", w1 - DAY, 0),
        usage("u2b", w1 - DAY + 1, 0),
        usage("u3", w2 - 4 * DAY, 1_500_000),
        usage("u4", w1 - 8 * DAY, 1_000_000), // before the first window
    ])
    .unwrap();
    tx.commit().unwrap();
    let mut h = limit_history(&store, NOW, 28).unwrap();
    add_local_usage(&mut h, &store, &PriceBook::default_book()).unwrap();
    let s = h.series.iter().find(|s| s.window == "seven_day").unwrap();
    let w: Vec<(u64, f64)> = s.windows.iter().map(|w| (w.local.requests, (w.local.cost_usd * 100.0).round() / 100.0)).collect();
    assert_eq!(w, vec![(3, 2.0), (1, 3.0), (0, 0.0)]);
    // $2 / 20 % × 100 = $10 and $3 / 40 % × 100 = $7.50 → median $8.75
    let c = s.capacity.as_ref().unwrap();
    assert_eq!(c.windows, 2);
    assert!((c.median_usd - 8.75).abs() < 1e-9 && (c.min_usd - 7.5).abs() < 1e-9 && (c.max_usd - 10.0).abs() < 1e-9);
}

#[test]
fn capacity_pairs_the_peak_with_the_use_up_to_that_reading() {
    // 50 % read with $1 of use; $1 more after the reading, before the window ended
    let w = NOW - 2 * DAY;
    let mut store = store_with(vec![snap(w - 2 * HOUR, Provider::Anthropic, "seven_day", 50.0, w, None)]);
    let mut tx = store.transaction().unwrap();
    tx.upsert_events(&[usage("before", w - 3 * DAY, 500_000), usage("after", w - HOUR, 500_000)]).unwrap();
    tx.commit().unwrap();
    let mut h = limit_history(&store, NOW, 28).unwrap();
    add_local_usage(&mut h, &store, &PriceBook::default_book()).unwrap();
    let s = h.series.iter().find(|s| s.window == "seven_day").unwrap();
    assert_eq!(s.windows[0].peak_ms, w - 2 * HOUR);
    // the window's own use still counts everything inside it
    assert_eq!(s.windows[0].local.requests, 2);
    assert!((s.windows[0].local.cost_usd - 2.0).abs() < 1e-9);
    // $1 at 50 %, not $2
    assert!((s.capacity.as_ref().unwrap().median_usd - 2.0).abs() < 1e-9);
}

fn antigravity(ts: i64, pool: &str, window: &str, used: f64, resets_ms: i64) -> LimitSnapshot {
    LimitSnapshot { tool: Tool::Antigravity, limit_id: pool.into(), ..snap(ts, Provider::Google, window, used, resets_ms, None) }
}

#[test]
fn antigravity_limits_get_plan_advice_from_either_pool() {
    let mut v = Vec::new();
    for d in 1..=10 {
        let reset = NOW - d * DAY;
        v.push(antigravity(reset - HOUR, "gemini", "five_hour", 30.0, reset));
        v.push(antigravity(reset - HOUR, "3p", "five_hour", 20.0, reset));
    }
    for d in [2, 4, 7] {
        let reset = NOW - d * DAY - 8 * HOUR;
        v.push(antigravity(reset - HOUR, "3p", "five_hour", 100.0, reset));
    }
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let plans = PlansFile::bundled();
    let a = plan_advice(&h, Provider::Google, Some("pro"), &plans, NOW);
    assert_eq!(a.kind, AdviceKind::Upgrade);
    assert_eq!((a.suggested.as_deref(), a.five_hour.full), (Some("ultra5x"), 3));
    assert!(!a.suggested_has_no_five_hour);

    let mut v = Vec::new();
    for d in 1..=10 {
        let reset = NOW - d * DAY;
        v.push(antigravity(reset - HOUR, "gemini", "seven_day", if d == 3 { 100.0 } else { 40.0 }, reset));
    }
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Google, Some("free"), &plans, NOW);
    assert_eq!((a.kind, a.suggested.as_deref()), (AdviceKind::Upgrade, Some("plus")));
    assert!(!a.suggested_has_no_five_hour, "neither plan has a five-hour window");
}

#[test]
fn both_antigravity_pools_full_in_one_week_are_one_full_week() {
    let reset = NOW - 2 * DAY;
    let v = vec![antigravity(reset - HOUR, "gemini", "seven_day", 100.0, reset), antigravity(reset - HOUR, "3p", "seven_day", 100.0, reset + 2 * HOUR)];
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Google, Some("pro"), &PlansFile::bundled(), NOW);
    assert_eq!((a.weekly.windows, a.weekly.full), (1, 1));
    assert!(!a.strong, "one full week, not two");
}

#[test]
fn readings_that_contradict_their_reset_times_neither_panic_nor_invert_a_window() {
    // a later window was first read before an earlier window began
    let n = NOW - 12 * HOUR;
    let mut odd = snap(n, Provider::Anthropic, "five_hour", 40.0, n + 5 * HOUR, None);
    odd.resets_at = Some(i64::MAX);
    let mut store = store_with(vec![
        snap(n - 2 * HOUR, Provider::Anthropic, "five_hour", 20.0, n - HOUR, None),
        snap(n, Provider::Anthropic, "five_hour", 30.0, n + 5 * HOUR, None),
        snap(n - HOUR, Provider::Anthropic, "five_hour", 10.0, n + 6 * HOUR, None),
        LimitSnapshot { ts_ms: n + 1, ..odd },
    ]);
    let mut tx = store.transaction().unwrap();
    tx.upsert_events(&[usage("u", n - 30 * MIN, 100_000)]).unwrap();
    tx.commit().unwrap();
    let mut h = limit_history(&store, NOW, 28).unwrap();
    add_local_usage(&mut h, &store, &PriceBook::default_book()).unwrap();
    let five = h.series.iter().find(|s| s.window == "five_hour").unwrap();
    assert!(five.windows.iter().all(|w| w.end_ms.zip(w.start_ms).is_none_or(|(e, s)| e >= s)), "{:#?}", five.windows);
}

/// One reading a day through a weekly window, rising to `peak` on its last day.
fn week_of(v: &mut Vec<LimitSnapshot>, pool: &str, reset: i64, peak: f64) {
    for k in 0..7 {
        v.push(antigravity(reset - WEEK + k * DAY + 4 * HOUR, pool, "seven_day", peak * (k + 1) as f64 / 7.0, reset));
    }
}

#[test]
fn antigravity_pools_full_in_different_weeks_are_two_full_weeks() {
    let mut v = Vec::new();
    week_of(&mut v, "gemini", NOW - 8 * DAY, 100.0);
    week_of(&mut v, "3p", NOW - 8 * DAY + 3 * HOUR, 25.0);
    week_of(&mut v, "gemini", NOW - DAY, 25.0);
    week_of(&mut v, "3p", NOW - DAY + 3 * HOUR, 100.0);
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Google, Some("pro"), &PlansFile::bundled(), NOW);
    assert_eq!((a.weekly.windows, a.weekly.full), (2, 2));
    assert_eq!((a.kind, a.strong), (AdviceKind::Upgrade, true));
}

#[test]
fn antigravity_five_hour_fills_of_the_two_pools_on_different_days_add_up() {
    let mut v = Vec::new();
    for d in 1..=10 {
        let reset = NOW - d * DAY;
        let gemini = if [1, 2].contains(&d) { 100.0 } else { 20.0 };
        let other = if [4, 5].contains(&d) { 100.0 } else { 20.0 };
        v.push(antigravity(reset - HOUR, "gemini", "five_hour", gemini, reset));
        v.push(antigravity(reset - HOUR, "3p", "five_hour", other, reset + 30 * MIN));
    }
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Google, Some("pro"), &PlansFile::bundled(), NOW);
    assert_eq!((a.five_hour.windows, a.five_hour.full), (10, 4));
    assert_eq!((a.kind, a.suggested.as_deref(), a.strong), (AdviceKind::Upgrade, Some("ultra5x"), false));
}

#[test]
fn antigravity_offset_pools_never_chain_one_pools_weeks_into_one() {
    // Gemini weeks end 15, 8 and 1 days ago; the other pool's 11 and 4 days ago (three days off)
    let mut v = Vec::new();
    week_of(&mut v, "gemini", NOW - 15 * DAY, 100.0);
    week_of(&mut v, "gemini", NOW - 8 * DAY, 30.0);
    week_of(&mut v, "gemini", NOW - DAY, 30.0);
    week_of(&mut v, "3p", NOW - 11 * DAY, 30.0);
    week_of(&mut v, "3p", NOW - 4 * DAY, 100.0);
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Google, Some("pro"), &PlansFile::bundled(), NOW);
    assert_eq!((a.weekly.windows, a.weekly.full), (3, 2));
    assert!(a.strong);
}

#[test]
fn antigravity_a_window_touching_two_of_the_other_pool_goes_with_the_one_it_shares_most_of() {
    // the other pool's week (ends 9 days ago) shares one day with Gemini's first week, six with its second
    let mut v = Vec::new();
    week_of(&mut v, "gemini", NOW - 15 * DAY, 100.0);
    week_of(&mut v, "gemini", NOW - 8 * DAY, 30.0);
    week_of(&mut v, "gemini", NOW - DAY, 30.0);
    week_of(&mut v, "3p", NOW - 9 * DAY, 100.0);
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Google, Some("pro"), &PlansFile::bundled(), NOW);
    assert_eq!((a.weekly.windows, a.weekly.full), (3, 2));
}

#[test]
fn antigravity_full_time_of_one_week_counts_the_two_pools_stretches_once() {
    let reset = NOW - 2 * DAY;
    let v = vec![
        antigravity(reset - 2 * DAY, "gemini", "seven_day", 100.0, reset),
        antigravity(reset - HOUR, "gemini", "seven_day", 100.0, reset),
        antigravity(reset - DAY, "3p", "seven_day", 100.0, reset + 2 * HOUR),
    ];
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::Google, Some("pro"), &PlansFile::bundled(), NOW);
    assert_eq!((a.weekly.windows, a.weekly.full), (1, 1));
    assert_eq!(a.weekly.full_minutes, 50 * 60, "two days to the reset, two hours more in the other pool");
}

#[test]
fn a_codex_models_own_pool_does_not_count_toward_plan_advice() {
    let mut v = Vec::new();
    for d in 1..=10 {
        let reset = NOW - d * DAY;
        let full = if [2, 5].contains(&d) { 100.0 } else { 30.0 };
        v.push(snap(reset - HOUR, Provider::OpenAI, "five_hour", full, reset, Some("plus")));
        v.push(LimitSnapshot { limit_id: "codex_bengalfox".into(), ..snap(reset - HOUR, Provider::OpenAI, "five_hour", full, reset, Some("plus")) });
    }
    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    let a = plan_advice(&h, Provider::OpenAI, Some("plus"), &PlansFile::bundled(), NOW);
    assert_eq!(a.five_hour.full, 2, "two full main windows");
}

#[test]
fn stale_replayed_readings_do_not_inflate_observed_days_or_newest_owner() {
    let reset = NOW - 5 * DAY;
    // One fresh reading inside its window, followed by six stale post-reset replays across later days.
    let mut v = vec![snap(reset - HOUR, Provider::Anthropic, "five_hour", 40.0, reset, Some("max"))];
    for d in 1..=4 {
        v.push(snap(NOW - d * DAY, Provider::Anthropic, "five_hour", 40.0, reset, Some("max")));
    }
    v.push(snap(NOW - 10 * MIN, Provider::Anthropic, "five_hour", 40.0, reset, Some("max")));
    // Also a provider with ONLY a stale post-reset replay: it must produce no observed day or window.
    v.push(snap(NOW - HOUR, Provider::OpenAI, "five_hour", 50.0, NOW - 2 * DAY, Some("plus")));

    let h = limit_history(&store_with(v), NOW, 28).unwrap();
    assert_eq!(h.observed_days.get(&Provider::Anthropic), Some(&1), "only the day with a real reading counts");
    assert_eq!(h.observed_days.get(&Provider::OpenAI), None, "provider with only stale replays has no observed days");
    let five = h.series.iter().find(|s| s.provider == Provider::Anthropic && s.window == "five_hour").unwrap();
    assert_eq!(five.windows.len(), 1);
    assert_eq!(five.windows[0].readings, 1, "replayed post-reset rows are skipped");
    assert!(h.series.iter().all(|s| s.provider != Provider::OpenAI));
}
