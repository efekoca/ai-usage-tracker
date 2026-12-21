mod common;

use common::*;
use serde_json::{json, Value};
use std::fs;
use tracker_core::analytics::{Filter, Range};
use tracker_core::model::Tool;
use tracker_core::pricing::PriceBook;
use tracker_core::store::Store;
use tracker_core::tips::{lower_model, tips, ModelPair, Tip, SHORT_TURN_CALLS, SHORT_TURN_REQUESTS};

const DAY: Range = Range { from_ms: 1_788_480_000_000, to_ms: 1_788_566_400_000 }; // 2026-09-04 UTC

fn user(session: &str, at: &str, prompt: &str) -> Value {
    json!({"type": "user", "sessionId": session, "timestamp": at, "cwd": "C:/Work/Quick", "promptId": prompt,
           "origin": {"kind": "human"}, "message": {"role": "user", "content": "never stored"}})
}

fn result(session: &str, at: &str, prompt: &str, call: &str) -> Value {
    json!({"type": "user", "sessionId": session, "timestamp": at, "cwd": "C:/Work/Quick", "promptId": prompt,
           "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": call, "is_error": false}]}})
}

/// 100K input and 10K output: $1.20 on Fable 5.2, $0.60 on Opus 5.5, $0.30 on Sonnet 5.5.
fn reply(session: &str, at: &str, id: &str, model: &str, calls: &[&str]) -> Value {
    let content: Vec<Value> = calls.iter().map(|c| json!({"type": "tool_use", "id": c, "name": "Bash"})).collect();
    json!({"type": "assistant", "sessionId": session, "timestamp": at, "cwd": "C:/Work/Quick",
           "message": {"id": id, "model": model, "content": content, "usage": {"input_tokens": 100_000, "output_tokens": 10_000}}})
}

fn fast(mut v: Value) -> Value {
    v["message"]["usage"]["speed"] = json!("fast");
    v
}

fn side(mut v: Value, agent: &str) -> Value {
    v["isSidechain"] = json!(true);
    v["agentId"] = json!(agent);
    v
}

fn t(time: &str) -> String {
    format!("2026-09-04T{time}.000Z")
}

/// A conversation of one question answered in `replies` responses of `model`.
fn quick(session: &str, hour: u32, model: &str, replies: usize) -> Vec<Value> {
    let mut lines = vec![user(session, &t(&format!("{hour:02}:00:00")), &format!("{session}-p1"))];
    for r in 0..replies {
        lines.push(reply(session, &t(&format!("{hour:02}:00:{:02}", 5 + r)), &format!("{session}-m{r}"), model, &[]));
    }
    lines
}

fn write(dir: &std::path::Path, name: &str, lines: &[Value]) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn smaller(store: &Store) -> Option<Tip> {
    tips(store, &PriceBook::default_book(), DAY, &Filter::default()).unwrap().tips.into_iter().find(|t| matches!(t, Tip::SmallerModel { .. }))
}

#[test]
fn the_model_below_is_the_newest_of_the_next_smaller_family() {
    let book = PriceBook::default_book();
    assert_eq!(lower_model(&book, "claude-fable-5-2").as_deref(), Some("claude-opus-5-6"));
    assert_eq!(lower_model(&book, "claude-mythos-5-1").as_deref(), Some("claude-opus-5-6"));
    assert_eq!(lower_model(&book, "claude-opus-5-6").as_deref(), Some("claude-sonnet-5-6"));
    assert_eq!(lower_model(&book, "claude-opus-4-6-thinking").as_deref(), Some("claude-sonnet-5-6"));
    assert_eq!(lower_model(&book, "claude-opus-4").as_deref(), Some("claude-sonnet-5-6"));
    assert_eq!(lower_model(&book, "claude-sonnet-5-6"), None);
    assert_eq!(lower_model(&book, "claude-sonnet-5-5"), None);
    assert_eq!(lower_model(&book, "claude-3-5-haiku-latest"), None);
    assert_eq!(lower_model(&book, "gpt-5.5"), None);
    assert_eq!(lower_model(&book, "claude-unknown-9"), None);
}

#[test]
fn only_conversations_made_of_short_turns_on_a_larger_model_count() {
    let m = machine();
    let dir = m.home.join(".claude/projects/C--Work-Quick");
    for (s, h) in [("s-a", 9), ("s-b", 10)] {
        write(&dir, &format!("{s}.jsonl"), &quick(s, h, "claude-fable-5-2", 1));
    }
    // two turns, each within the limits, with tool calls
    let mut c = quick("s-c", 11, "claude-opus-5-5", 0);
    let calls: Vec<String> = (0..SHORT_TURN_CALLS).map(|i| format!("toolu_c{i}")).collect();
    c.push(reply("s-c", &t("11:00:05"), "s-c-m0", "claude-opus-5-5", &calls.iter().map(String::as_str).collect::<Vec<_>>()));
    for (i, call) in calls.iter().enumerate() {
        c.push(result("s-c", &t(&format!("11:00:{:02}", 10 + i)), "s-c-p1", call));
    }
    c.push(reply("s-c", &t("11:00:30"), "s-c-m1", "claude-opus-5-5", &[]));
    c.push(user("s-c", &t("11:10:00"), "s-c-p2"));
    c.push(reply("s-c", &t("11:10:05"), "s-c-m2", "claude-opus-5-5", &[]));
    write(&dir, "s-c.jsonl", &c);
    // a short turn and then one with a request too many: the conversation was real work
    let mut long = quick("s-long", 12, "claude-fable-5-2", 1);
    long.push(user("s-long", &t("12:10:00"), "s-long-p2"));
    for r in 0..=SHORT_TURN_REQUESTS {
        long.push(reply("s-long", &t(&format!("12:10:{:02}", 5 + r)), &format!("s-long-x{r}"), "claude-fable-5-2", &[]));
    }
    write(&dir, "s-long.jsonl", &long);
    // a subagent makes the turn no quick question
    write(&dir, "s-agent.jsonl", &quick("s-agent", 13, "claude-fable-5-2", 1));
    write(&dir, "s-agent/subagents/agent-a1.jsonl", &[side(user("s-agent", &t("13:00:10"), "s-agent-p1"), "a1"), side(reply("s-agent", &t("13:00:20"), "s-agent-a", "claude-fable-5-2", &[]), "a1")]);
    // begun the day before: its first turn is outside the period
    let mut before = quick("s-before", 23, "claude-fable-5-2", 1);
    for l in &mut before {
        l["timestamp"] = json!(l["timestamp"].as_str().unwrap().replace("2026-09-04T23", "2026-09-03T23"));
    }
    before.push(user("s-before", &t("08:00:00"), "s-before-p2"));
    before.push(reply("s-before", &t("08:00:05"), "s-before-m9", "claude-fable-5-2", &[]));
    write(&dir, "s-before.jsonl", &before);
    // already on the smallest model the list suggests
    write(&dir, "s-sonnet.jsonl", &quick("s-sonnet", 14, "claude-sonnet-5-5", 1));

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let Some(Tip::SmallerModel { conversations, of, turns, cost_usd, alt_usd, extra_usd, pairs, max_requests, max_calls, .. }) = smaller(&store) else {
        panic!("no smaller-model tip")
    };
    // the conversation on Sonnet is not one of them: it has no smaller model to move to
    assert_eq!((conversations, of, turns), (3, 5, 4));
    assert_eq!((max_requests, max_calls), (SHORT_TURN_REQUESTS, SHORT_TURN_CALLS));
    assert!(close(cost_usd, 2.0 * 1.2 + 3.0 * 0.6), "{cost_usd}");
    assert!(close(alt_usd, 2.0 * 0.6 + 3.0 * 0.3), "{alt_usd}");
    assert!(close(extra_usd, 2.1), "{extra_usd}");
    assert_eq!(
        pairs,
        [
            ModelPair { model: "claude-fable-5-2".into(), alt: "claude-opus-5-6".into(), conversations: 2, cost_usd: pairs[0].cost_usd, alt_usd: pairs[0].alt_usd },
            ModelPair { model: "claude-opus-5-5".into(), alt: "claude-sonnet-5-6".into(), conversations: 1, cost_usd: pairs[1].cost_usd, alt_usd: pairs[1].alt_usd },
        ]
    );
    assert!(close(pairs[0].cost_usd - pairs[0].alt_usd, 1.2) && close(pairs[1].cost_usd - pairs[1].alt_usd, 0.9));

    // the filter picks what is priced, never what makes a turn short
    let only_opus = Filter { models: vec!["claude-opus-5-5".into()], ..Default::default() };
    let r = tips(&store, &PriceBook::default_book(), DAY, &only_opus).unwrap();
    assert!(!r.tips.iter().any(|t| matches!(t, Tip::SmallerModel { .. })), "one conversation is too few");
    let codex = Filter { tools: vec![Tool::Codex], ..Default::default() };
    assert!(!tips(&store, &PriceBook::default_book(), DAY, &codex).unwrap().tips.iter().any(|t| matches!(t, Tip::SmallerModel { .. })));
}

#[test]
fn a_fast_quick_question_counts_the_overlap_of_both_findings_once() {
    let m = machine();
    let dir = m.home.join(".claude/projects/C--Work-Quick");
    for (s, h) in [("s-1", 9), ("s-2", 10), ("s-3", 11)] {
        let mut lines = quick(s, h, "claude-fable-5-2", 0);
        lines.push(fast(reply(s, &t(&format!("{h:02}:00:05")), &format!("{s}-m"), "claude-fable-5-2", &[])));
        write(&dir, &format!("{s}.jsonl"), &lines);
    }
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let r = tips(&store, &PriceBook::default_book(), DAY, &Filter::default()).unwrap();
    let smaller = r.tips.iter().find_map(|t| if let Tip::SmallerModel { extra_usd, .. } = t { Some(*extra_usd) } else { None }).unwrap();
    let fast = r.tips.iter().find_map(|t| if let Tip::FastMode { extra_usd, .. } = t { Some(*extra_usd) } else { None }).unwrap();
    // both keep fast mode on the smaller model: 2 × ($1.20 − $0.60) and $2.40 − $1.20, three times
    assert!(close(smaller, 3.0 * 1.2) && close(fast, 3.0 * 1.2), "{smaller} {fast}");
    assert!(close(r.avoidable_usd, 3.0 * (2.4 - 0.6)), "{}", r.avoidable_usd);
}

#[test]
fn non_saving_conversations_are_excluded_from_model_pair_totals() {
    let m = machine();
    let dir = m.home.join(".claude/projects/C--Work-Quick");
    for (s, h) in [("s-1", 9), ("s-2", 10), ("s-3", 11)] {
        write(&dir, &format!("{s}.jsonl"), &quick(s, h, "claude-fable-5-2", 1));
    }
    // A zero-token conversation on the same model has now == 0.0 <= alt == 0.0 and must not be counted in pairs.
    write(
        &dir,
        "s-zero.jsonl",
        &[
            user("s-zero", &t("12:00:00"), "s-zero-p1"),
            json!({"type": "assistant", "sessionId": "s-zero", "timestamp": t("12:00:05"), "cwd": "C:/Work/Quick",
                   "message": {"id": "s-zero-m0", "model": "claude-fable-5-2", "content": [], "usage": {"input_tokens": 0, "output_tokens": 0}}}),
        ],
    );
    // A mixed conversation with a small Fable->Opus saving and a larger Opus->Sonnet loss under a
    // custom book where Sonnet costs more than Opus (overall now <= alt).
    write(
        &dir,
        "s-mixed.jsonl",
        &[
            user("s-mixed", &t("13:00:00"), "s-mixed-p1"),
            json!({"type": "assistant", "sessionId": "s-mixed", "timestamp": t("13:00:05"), "cwd": "C:/Work/Quick",
                   "message": {"id": "s-mixed-m0", "model": "claude-fable-5-2", "content": [], "usage": {"input_tokens": 10_000, "output_tokens": 1_000}}}),
            reply("s-mixed", &t("13:00:10"), "s-mixed-m1", "claude-opus-5-5", &[]),
        ],
    );

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);

    // Build a PriceBook where claude-sonnet-5-6 is more expensive than claude-opus-5-5 so s-mixed has now < alt.
    let mut pricing = PriceBook::default_book().file().clone();
    for model in &mut pricing.models {
        if model.id == "claude-sonnet-5-6" {
            model.rates.input = 100.0;
            model.rates.output = 500.0;
        }
    }
    let custom_book = PriceBook::from_file(pricing).unwrap();
    let Some(Tip::SmallerModel { conversations, cost_usd, alt_usd, pairs, .. }) =
        tips(&store, &custom_book, DAY, &Filter::default()).unwrap().tips.into_iter().find(|t| matches!(t, Tip::SmallerModel { .. }))
    else {
        panic!("no smaller-model tip");
    };
    assert_eq!(conversations, 3, "only the 3 saving conversations count");
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].model, "claude-fable-5-2");
    assert_eq!(pairs[0].alt, "claude-opus-5-6");
    assert_eq!(pairs[0].conversations, 3, "skipped conversations (s-zero, s-mixed) must not inflate pair counts");
    assert!(close(pairs[0].cost_usd, cost_usd) && close(pairs[0].alt_usd, alt_usd), "pair totals must match tip totals: {pairs:?} vs ({cost_usd}, {alt_usd})");
}
