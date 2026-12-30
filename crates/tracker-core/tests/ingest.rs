mod common;

use common::*;
use std::fs;
use std::io::Write;
use tracker_core::discovery::{detect, enumerate_files, file_identity, DiscoveredFile, Env, ExtraPaths, SourceId};
use tracker_core::store::Store;

#[derive(Debug, PartialEq, Default)]
struct Sums {
    events: i64,
    input: i64,
    cache_read: i64,
    cache_write: i64,
    cache_write_1h: i64,
    output: i64,
    reasoning: i64,
    web_search: i64,
}

fn sums(store: &Store, tool: &str) -> Sums {
    store
        .conn()
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(input),0), COALESCE(SUM(cache_read),0), COALESCE(SUM(cache_write),0),
                    COALESCE(SUM(cache_write_1h),0), COALESCE(SUM(output),0), COALESCE(SUM(reasoning),0),
                    COALESCE(SUM(web_search),0)
             FROM usage_event WHERE tool = ?1 AND (?2 = '' OR source = ?2)",
            [tool.split(':').next().unwrap(), tool.split(':').nth(1).unwrap_or("")],
            |r| {
                Ok(Sums {
                    events: r.get(0)?,
                    input: r.get(1)?,
                    cache_read: r.get(2)?,
                    cache_write: r.get(3)?,
                    cache_write_1h: r.get(4)?,
                    output: r.get(5)?,
                    reasoning: r.get(6)?,
                    web_search: r.get(7)?,
                })
            },
        )
        .unwrap()
}

#[test]
fn detects_installed_tools_for_any_user_name() {
    let m = machine();
    let st = detect(&m.env, &ExtraPaths::default());
    let found = |id| st.iter().find(|s| s.id == id).unwrap();
    assert!(found(SourceId::ClaudeCode).found);
    assert_eq!(found(SourceId::ClaudeCode).file_count, 2);
    assert!(found(SourceId::Cowork).found);
    assert_eq!(found(SourceId::Cowork).file_count, 2); // transcript + audit
    assert!(found(SourceId::ClaudeDesktop).found);
    assert_eq!(found(SourceId::Codex).file_count, 2);
    assert!(!found(SourceId::ChatgptDesktop).found);
    assert!(!found(SourceId::ChatgptDesktop).supported);
    assert!(!found(SourceId::Cowork).cloud_only);
}

#[test]
fn cowork_with_only_cloud_sessions_is_cloud_only() {
    let m = machine();
    let user = m.roaming.join("Claude").join("local-agent-mode-sessions").join("org-1").join("user-1");
    fs::write(user.join("remote-session-spaces.json"), r#"{"entries":[{"sessionId":"session_x","folders":[]}]}"#).unwrap();
    let cowork = |env: &Env| detect(env, &ExtraPaths::default()).into_iter().find(|s| s.id == SourceId::Cowork).unwrap();
    assert!(!cowork(&m.env).cloud_only, "local logs still exist");

    fs::remove_dir_all(user.join("local_s1")).unwrap();
    let st = cowork(&m.env);
    assert!(st.found && st.cloud_only && st.file_count == 0);

    fs::write(user.join("remote-session-spaces.json"), r#"{"entries":[]}"#).unwrap();
    assert!(!cowork(&m.env).cloud_only);
}

#[test]
fn ingests_exact_totals_without_double_counting() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    let rep = run(&mut store, &m.env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);

    // Claude Code: msg a1 (streamed twice, output 10→120), a2 (zeroed copy + real copy, and
    // again in the resumed session b), b1. Synthetic/error lines are ignored.
    assert_eq!(
        sums(&store, "claude_code:claude_code_jsonl"),
        Sums { events: 3, input: 15, cache_read: 5500, cache_write: 1200, cache_write_1h: 1000, output: 240, reasoning: 30, web_search: 1 }
    );
    // Cowork transcript only; the duplicate assistant line in audit.jsonl must not count.
    assert_eq!(
        sums(&store, "claude_code:cowork_jsonl"),
        Sums { events: 1, input: 2, cache_read: 100, cache_write: 50, output: 30, ..Default::default() }
    );
    // Codex: 4 distinct requests in the main rollout (one repeated snapshot skipped, totals
    // reset after compaction) + 1 in the archived sub-agent rollout.
    assert_eq!(
        sums(&store, "codex"),
        Sums { events: 5, input: 1700, cache_read: 2800, cache_write: 100, output: 440, reasoning: 110, ..Default::default() }
    );
    // Limits: 1 Claude Code rejection + 2 Cowork windows + 5 plan-history values + 4 Codex windows.
    assert_eq!(store.limit_count().unwrap(), 12);

    // the malformed line is reported, content-free
    assert!(rep.warnings.iter().any(|(p, w)| p.ends_with("session-a.jsonl") && w.starts_with("invalid_json_at:")));
}

#[test]
fn codex_models_follow_turn_context_and_cached_input_is_split_out() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let rows: Vec<(String, i64, i64, i64)> = store
        .conn()
        .prepare("SELECT model, input, cache_read, request_input FROM usage_event WHERE tool='codex' ORDER BY ts_ms")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("gpt-5.6-sol".into(), 400, 600, 1000),
            ("gpt-5.6-sol".into(), 500, 1400, 2000),
            ("codex-auto-review".into(), 100, 0, 100),
            ("gpt-5.6-sol".into(), 500, 0, 500),
            ("gpt-5.6-terra".into(), 200, 800, 1000),
        ]
    );
}

#[test]
fn projects_are_merged_case_insensitively_and_keep_a_readable_name() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let names: Vec<String> = store.projects().unwrap().into_iter().map(|p| p.name).collect();
    // "C:\Projects\demo-app" and "c:/projects/demo-app" are one project
    assert_eq!(names, vec!["Cowork".to_string(), "demo-app".to_string()]);
}

/// macOS keeps Roaming and Local data in the same `~/Library/Application Support` folder.
#[test]
fn a_macos_layout_is_found_and_its_projects_keep_their_names() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Users").join("me");
    let support = home.join("Library").join("Application Support");
    let env = Env { home: Some(home.clone()), roaming: Some(support.clone()), local: Some(support.clone()), ..Default::default() };
    let session = fs::read_to_string(std::path::Path::new(FIX).join("claude/session-a.jsonl")).unwrap().replace(r"C:\\Projects\\demo-app", "/Users/me/Projects/demo-app");
    assert!(session.contains("/Users/me/Projects/demo-app") && !session.contains(r"C:\\"), "the fixture now uses a macOS path");
    let proj = home.join(".claude/projects/-Users-me-Projects-demo-app");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("session-a.jsonl"), session).unwrap();
    let cw = support.join("Claude/local-agent-mode-sessions/org-1/user-1/local_s1");
    put("cowork/c1.jsonl", &cw.join(".claude/projects/-sessions-notes/c1.jsonl"));
    put("claude_desktop/plan-usage-history.json", &support.join("Claude/plan-usage-history.json"));

    let st = detect(&env, &ExtraPaths::default());
    let of = |id| st.iter().find(|s| s.id == id).unwrap();
    assert_eq!((of(SourceId::ClaudeCode).found, of(SourceId::ClaudeCode).file_count), (true, 1));
    assert_eq!((of(SourceId::Cowork).found, of(SourceId::Cowork).file_count, of(SourceId::Cowork).cloud_only), (true, 1, false));
    assert_eq!((of(SourceId::ClaudeDesktop).found, of(SourceId::ClaudeDesktop).file_count), (true, 1));
    assert!(!of(SourceId::ChatgptDesktop).found);

    let mut store = Store::open_in_memory().unwrap();
    let rep = run(&mut store, &env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let names: Vec<String> = store.projects().unwrap().into_iter().map(|p| p.name).collect();
    assert_eq!(names, vec!["Cowork".to_string(), "demo-app".to_string()]);
}

#[test]
fn second_run_is_a_no_op() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.files_read, 0);
    assert_eq!(rep.new_events(), 0);
    assert_eq!(rep.limits_after, rep.limits_before);
}

#[test]
fn a_record_dated_ahead_of_the_clock_is_read_again_until_the_clock_reaches_it() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let file = m.home.join(".claude/projects/C--Projects-demo-app/session-b.jsonl");
    let at = |days: i64| (chrono::Utc::now() + chrono::Duration::days(days)).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    let line = |id: &str, ts: String| format!(r#"{{"type":"assistant","sessionId":"s-b","timestamp":"{ts}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":9}}}}}}"#);
    let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
    writeln!(f, "{}", line("msg_ahead", at(2))).unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.new_events(), 0);
    assert!(rep.warnings.iter().any(|(_, w)| w == "future_records"), "{:?}", rep.warnings);
    assert_eq!(run(&mut store, &m.env).files_read, 0, "an unchanged held file waits for the clock instead of re-reading every scan");

    // appending a current record to the held file still ingests it immediately while keeping the hold
    writeln!(f, "{}", line("msg_now", at(0))).unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!((rep.files_read, rep.new_events()), (1, 1));
    assert_eq!(run(&mut store, &m.env).files_read, 0, "still held after ingesting the current line");

    // a date far beyond any clock error is damage: dropped, and the file is not held for it
    let other = m.home.join(".claude/projects/C--Projects-demo-app/session-a.jsonl");
    writeln!(fs::OpenOptions::new().append(true).open(&other).unwrap(), "{}", line("msg_far", at(4000))).unwrap();
    run(&mut store, &m.env);
    assert_eq!(run(&mut store, &m.env).files_read, 0);

    // once the clock reaches it, only the held file is read, the future record is stored, and the hold clears
    tracker_core::store::shift_clock_for_tests(3 * 86_400_000);
    let rep = run(&mut store, &m.env);
    assert_eq!((rep.files_read, rep.new_events()), (1, 1), "only the held file is read once the clock reaches it");
    assert!(rep.warnings.iter().all(|(_, w)| w != "future_records"), "{:?}", rep.warnings);
    assert_eq!(run(&mut store, &m.env).files_read, 0);
    tracker_core::store::shift_clock_for_tests(0);
}

#[test]
fn a_claude_desktop_reading_dated_ahead_of_the_clock_is_read_once_the_clock_reaches_it() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let ahead = (chrono::Utc::now() + chrono::Duration::days(2)).timestamp_millis();
    let doc = format!(r#"{{"version":2,"samples":[{{"t":{ahead},"org":"o","u":{{"fh":12}}}}]}}"#);
    fs::write(m.roaming.join("Claude").join("plan-usage-history.json"), doc).unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.limits_after, rep.limits_before);
    assert!(rep.warnings.iter().any(|(_, w)| w == "future_records"), "{:?}", rep.warnings);
    assert_eq!(run(&mut store, &m.env).files_read, 0, "the unchanged held file waits for the clock");
    tracker_core::store::shift_clock_for_tests(3 * 86_400_000);
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.files_read, 1, "the held file is read once the clock reaches it");
    assert_eq!(rep.limits_after, rep.limits_before + 1);
    assert_eq!(run(&mut store, &m.env).files_read, 0);
    tracker_core::store::shift_clock_for_tests(0);
}

#[test]
fn a_log_rewritten_in_place_past_its_old_end_is_read_from_the_start() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    let file = m.home.join(".claude/projects/C--Projects-demo-app/session-c.jsonl");
    let line = |id: &str, pad: usize| {
        format!(r#"{{"type":"assistant","sessionId":"s-c","timestamp":"2026-09-03T10:00:00.000Z","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":2}}}},"pad":"{}"}}"#, "x".repeat(pad)) + "\n"
    };
    fs::write(&file, line("msg_c1", 0) + &line("msg_c2", 0)).unwrap();
    run(&mut store, &m.env);
    // the same file, truncated and written again (a sync tool, a copy over it): longer than before
    fs::OpenOptions::new().write(true).truncate(true).open(&file).unwrap().write_all((line("msg_c3", 50) + &line("msg_c4", 50) + &line("msg_c5", 50)).as_bytes()).unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.new_events(), 3, "{:?}", rep.warnings);
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);

    // plain appends still resume where the last read stopped
    fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(line("msg_c6", 0).as_bytes()).unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!((rep.new_events(), rep.warning_count), (1, 0));
}

#[test]
fn a_log_that_shrank_below_its_read_offset_is_read_again_without_counting_twice() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    let file = m.home.join(".claude/projects/C--Projects-demo-app/session-d.jsonl");
    let line = |id: &str| format!(r#"{{"type":"assistant","sessionId":"s-d","timestamp":"2026-09-03T10:00:00.000Z","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":2}}}}}}"#) + "\n";
    fs::write(&file, line("msg_d1") + &line("msg_d2")).unwrap();
    run(&mut store, &m.env);
    let before = sums(&store, "claude_code").events;
    fs::write(&file, line("msg_d1")).unwrap();
    let rep = run(&mut store, &m.env);
    assert!(rep.errors.is_empty() && rep.warnings.is_empty(), "{:?} {:?}", rep.errors, rep.warnings);
    assert_eq!(sums(&store, "claude_code").events, before, "what was counted stays, and nothing twice");
    fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(line("msg_d3").as_bytes()).unwrap();
    assert_eq!(run(&mut store, &m.env).new_events(), 1);
}

#[cfg(unix)]
#[test]
fn a_log_that_cannot_be_opened_is_reported_and_read_once_it_can() {
    use std::os::unix::fs::PermissionsExt;
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    let file = m.home.join(".claude/projects/C--Projects-demo-app/session-a.jsonl");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    // a test run as root can read it anyway
    if fs::File::open(&file).is_ok() {
        return;
    }
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].0.ends_with("session-a.jsonl"));
    assert!(rep.files_read > 0, "the other files are read");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!((rep.errors.len(), rep.files_read), (0, 1));
}

#[test]
fn a_compressed_rollout_damaged_partway_keeps_the_records_before_the_damage() {
    let h = codex_home();
    let lines = parent_log(PARENT_TS);
    let frame = |l: &[String]| zstd::encode_all((l.join("\n") + "\n").as_bytes(), 3).unwrap();
    let mut packed = frame(&lines[..3]);
    packed.extend([0xab; 32]);
    packed.extend(frame(&lines[3..]));
    fs::write(h.day.join(format!("rollout-2026-09-10T10-00-00-{P}.jsonl.zst")), packed).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let rep = run(&mut store, &h.env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert!(rep.warnings.iter().any(|(_, w)| w.starts_with("damaged_compressed:")), "{:?}", rep.warnings);
    assert_eq!(codex_rows(&store).len(), 1, "the request before the damage");
    assert_eq!(count(&store, "SELECT count(*) FROM limit_snapshot WHERE source = 'codex_rollout'"), 1);
    assert_eq!(run(&mut store, &h.env).files_read, 0, "not read again until it changes");
}

#[test]
fn rows_of_a_tool_this_version_does_not_know_are_kept_but_never_counted_as_another() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("newer.db");
    {
        let newer = Store::open(&backup).unwrap();
        newer
            .conn()
            .execute_batch(
                "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output,
                     reasoning, request_input, web_search, accuracy, source) VALUES
                 ('known', 5000, 'codex', 'gpt-5.6-terra', 'Q', 10, 0, 0, 0, 1, 0, 10, 0, 'exact', 'codex_rollout'),
                 ('gx:1', 1000, 'gemini_cli', 'gemini-3.7-flash', 'G', 10, 0, 0, 0, 1, 0, 10, 0, 'exact', 'gemini_cli');
                 INSERT INTO limit_snapshot(ts_ms, provider, tool, window, used_pct, source, accuracy) VALUES
                 (5000, 'openai', 'codex', 'five_hour', 40.0, 'codex_rollout', 'exact'),
                 (5000, 'xai', 'grok', 'five_hour', 90.0, 'grok', 'exact'),
                 (6000, 'google', 'gemini_cli', 'five_hour', 70.0, 'gemini_cli', 'exact');
                 INSERT INTO tool_call(key, ts_ms, tool, session_id, name) VALUES ('gxt:1', 1000, 'gemini_cli', 'G', 'shell');",
            )
            .unwrap();
    }
    let mut store = Store::open_in_memory().unwrap();
    store.merge_from(&backup).unwrap();
    assert_eq!(count(&store, "SELECT count(*) FROM usage_event"), 2, "kept for a version that knows the tool");
    let events = store.events_between(0, i64::MAX).unwrap();
    assert_eq!(events.iter().map(|e| e.model.as_str()).collect::<Vec<_>>(), ["gpt-5.6-terra"]);
    assert!(store.tool_calls_between(0, i64::MAX).unwrap().is_empty());
    let limits = store.limits_between(0, i64::MAX).unwrap();
    assert_eq!(limits.iter().map(|l| l.used_pct).collect::<Vec<_>>(), [Some(40.0)]);
    assert_eq!(store.latest_limits().unwrap().len(), 1);
    assert_eq!(store.first_event_ms().unwrap(), Some(5000), "the unknown tool's older row does not stretch all time");
}

#[test]
fn appended_lines_are_read_incrementally_and_partial_lines_wait() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let file = m.home.join(".claude/projects/C--Projects-demo-app/session-b.jsonl");
    let line = r#"{"type":"assistant","sessionId":"s-b","uuid":"u-9","timestamp":"2026-09-02T11:00:00.000Z","cwd":"c:/projects/demo-app","message":{"id":"msg_test_b2","model":"claude-opus-5-5","usage":{"input_tokens":1,"output_tokens":9}}}"#;

    // write without the trailing newline: still being written → not consumed
    let (head, tail) = line.split_at(40);
    let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
    f.write_all(head.as_bytes()).unwrap();
    f.flush().unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.new_events(), 0);
    // unchanged partial line must not trigger repeated reads or checkpoint writes
    let again = run(&mut store, &m.env);
    assert_eq!(again.files_read, 0);

    f.write_all(tail.as_bytes()).unwrap();
    f.write_all(b"\n").unwrap();
    f.flush().unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.files_read, 1);
    assert_eq!(rep.new_events(), 1);
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    assert_eq!(sums(&store, "claude_code:claude_code_jsonl").output, 249);
}

#[test]
fn archiving_a_codex_rollout_does_not_double_count() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let before = sums(&store, "codex");
    let from = m.home.join(".codex/sessions/2026/09/01").join(CODEX_MAIN);
    let to = m.home.join(".codex/archived_sessions/2026/09/01").join(CODEX_MAIN);
    fs::rename(&from, &to).unwrap();
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.files_read, 1); // new path is read …
    assert_eq!(sums(&store, "codex"), before); // … but nothing is added
}

/// Replaces a rollout with the `.jsonl.zst` copy newer Codex leaves behind; returns its path.
fn compress(path: &std::path::Path) -> std::path::PathBuf {
    let packed = path.with_extension("jsonl.zst");
    fs::write(&packed, zstd::encode_all(&fs::read(path).unwrap()[..], 3).unwrap()).unwrap();
    fs::remove_file(path).unwrap();
    packed
}

fn counts(store: &Store) -> (i64, i64) {
    let n = |t: &str| store.conn().query_row(&format!("SELECT COUNT(*) FROM {t} WHERE tool = 'codex'"), [], |r| r.get(0)).unwrap();
    (n("limit_snapshot"), n("tool_call"))
}

#[test]
fn compressed_codex_rollouts_are_read_like_plain_ones() {
    let plain = machine();
    let mut a = Store::open_in_memory().unwrap();
    run(&mut a, &plain.env);

    let m = machine();
    compress(&m.home.join(".codex/sessions/2026/09/01").join(CODEX_MAIN));
    compress(&m.home.join(".codex/archived_sessions/2026/09/01").join(CODEX_SUB));
    let mut b = Store::open_in_memory().unwrap();
    let rep = run(&mut b, &m.env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert!(!rep.warnings.iter().any(|(p, _)| p.contains(".codex")), "{:?}", rep.warnings);
    assert_eq!(sums(&b, "codex"), sums(&a, "codex"));
    assert_eq!(counts(&b), counts(&a));
    assert_eq!(run(&mut b, &m.env).files_read, 0, "an unchanged compressed file is skipped");
}

#[test]
fn compressing_a_rollout_already_read_adds_nothing() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let before = (sums(&store, "codex"), counts(&store));
    compress(&m.home.join(".codex/sessions/2026/09/01").join(CODEX_MAIN));
    let rep = run(&mut store, &m.env);
    assert_eq!(rep.files_read, 1);
    assert_eq!((sums(&store, "codex"), counts(&store)), before);
}

#[test]
fn a_rollout_being_compressed_is_read_once_it_is_whole() {
    let m = machine();
    let file = m.home.join(".codex/sessions/2026/09/01").join(CODEX_MAIN);
    let whole = zstd::encode_all(&fs::read(&file).unwrap()[..], 3).unwrap();
    let packed = file.with_extension("jsonl.zst");
    fs::write(&packed, &whole[..whole.len() / 2]).unwrap();
    let files = enumerate_files(&m.env, &ExtraPaths::default(), &all_sources());
    assert!(!files.iter().any(|f| f.path == packed), "the plain copy is still there");

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let expected = sums(&store, "codex");
    fs::remove_file(&file).unwrap();
    let rep = run(&mut store, &m.env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    fs::write(&packed, &whole).unwrap();
    run(&mut store, &m.env);
    assert_eq!(sums(&store, "codex"), expected);
}

#[test]
fn deleted_source_logs_stay_in_the_archive() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    fs::remove_dir_all(m.home.join(".claude")).unwrap();
    run(&mut store, &m.env);
    assert_eq!(sums(&store, "claude_code:claude_code_jsonl").events, 3);
}

#[test]
fn msix_alias_of_the_same_file_is_read_once() {
    let m = machine();
    // MSIX exposes %APPDATA%\Claude also under the package's LocalCache; simulate with a hard link.
    let local = m.env.local.clone().unwrap();
    let pkg = local.join("Packages").join("Claude_test123").join("LocalCache").join("Roaming").join("Claude");
    fs::create_dir_all(&pkg).unwrap();
    fs::hard_link(m.roaming.join("Claude").join("plan-usage-history.json"), pkg.join("plan-usage-history.json")).unwrap();
    let files = enumerate_files(&m.env, &ExtraPaths::default(), &all_sources());
    assert_eq!(files.iter().filter(|f| f.source == SourceId::ClaudeDesktop).count(), 1);
}

#[test]
fn claude_config_dir_overrides_the_default_location() {
    let m = machine();
    let alt = m.home.join("alt-claude");
    put("claude/session-b.jsonl", &alt.join("projects").join("x").join("only.jsonl"));
    let env = Env { claude_config_dir: Some(alt.to_string_lossy().into_owned()), ..m.env.clone() };
    let files = enumerate_files(&env, &ExtraPaths::default(), &[SourceId::ClaudeCode].into_iter().collect());
    assert_eq!(files.len(), 1);
    assert!(files[0].path.ends_with("only.jsonl"));
}

#[test]
fn a_claude_config_dir_with_a_comma_in_its_name_stays_one_folder() {
    let m = machine();
    let alt = m.home.join("Doe, John").join(".claude");
    put("claude/session-b.jsonl", &alt.join("projects").join("x").join("only.jsonl"));
    let env = Env { claude_config_dir: Some(alt.to_string_lossy().into_owned()), ..m.env.clone() };
    let files = enumerate_files(&env, &ExtraPaths::default(), &[SourceId::ClaudeCode].into_iter().collect());
    assert_eq!(files.len(), 1);
}

#[test]
fn user_added_paths_are_scanned() {
    let m = machine();
    let extra_dir = m.home.join("portable-codex");
    put(&format!("codex/{CODEX_SUB}"), &extra_dir.join("sessions").join("other").join(CODEX_SUB.replace("0002", "0003")));
    let extra = ExtraPaths { codex_homes: vec![extra_dir], ..Default::default() };
    let files = enumerate_files(&m.env, &extra, &[SourceId::Codex].into_iter().collect());
    assert_eq!(files.len(), 3);
}

#[test]
fn disabled_sources_are_not_read() {
    let m = machine();
    let files = enumerate_files(&m.env, &ExtraPaths::default(), &[SourceId::Codex].into_iter().collect());
    assert!(files.iter().all(|f| f.source == SourceId::Codex));
}

#[test]
fn a_machine_without_any_ai_tool_works() {
    let dir = tempfile::tempdir().unwrap();
    let env = Env {
        home: Some(dir.path().join("home")),
        roaming: Some(dir.path().join("roaming")),
        local: Some(dir.path().join("local")),
        ..Default::default()
    };
    assert!(detect(&env, &ExtraPaths::default()).iter().all(|s| !s.found && s.file_count == 0));
    let mut store = Store::open_in_memory().unwrap();
    let rep = run(&mut store, &env);
    assert_eq!((rep.files_seen, rep.new_events()), (0, 0));
    assert!(enumerate_files(&Env::default(), &ExtraPaths::default(), &all_sources()).is_empty());
}

#[test]
fn garbage_and_unknown_formats_warn_instead_of_failing() {
    let m = machine();
    let p = m.home.join(".claude/projects/junk/garbage.jsonl");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    let mut s = String::new();
    for i in 0..25 {
        s.push_str(&format!("{{\"no_type_here\":{i}}}\n"));
    }
    s.push_str("\u{0}\u{1}binary?\n");
    fs::write(&p, s).unwrap();
    fs::write(m.roaming.join("Claude").join("plan-usage-history.json"), r#"{"version":99,"other":[]}"#).unwrap();

    let mut store = Store::open_in_memory().unwrap();
    let rep = run(&mut store, &m.env);
    assert!(rep.errors.is_empty());
    assert!(rep.warnings.iter().any(|(_, w)| w == "unrecognised_no_type"));
    assert!(rep.warnings.iter().any(|(_, w)| w.starts_with("claude_plan_unknown_version:")));
    assert!(!store.files_with_warnings().unwrap().is_empty());
}

#[test]
fn archive_survives_reopen_and_backup_and_wipe() {
    let m = machine();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("tracker.db");
    {
        let mut store = Store::open(&db).unwrap();
        run(&mut store, &m.env);
        store.backup_to(&dir.path().join("backup.db")).unwrap();
    }
    let store = Store::open(&db).unwrap();
    assert_eq!(store.event_count().unwrap(), 9);
    let backup = Store::open(&dir.path().join("backup.db")).unwrap();
    assert_eq!(backup.event_count().unwrap(), 9);
    store.wipe_data().unwrap();
    assert_eq!(store.event_count().unwrap(), 0);
    assert_eq!(store.limit_count().unwrap(), 0);
}

#[test]
fn importing_a_backup_that_went_missing_makes_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("tracker.db")).unwrap();
    let missing = dir.path().join("missing.db");
    assert!(store.merge_from(&missing).is_err());
    assert!(!missing.exists());
}

#[test]
fn a_wipe_that_fails_leaves_the_data_and_the_connection_usable() {
    let store = Store::open_in_memory().unwrap();
    store.conn().execute("INSERT INTO project(path, name) VALUES('/w', 'W')", []).unwrap();
    // stands in for another program holding the write lock past the busy wait
    store.conn().execute_batch("CREATE TEMP TRIGGER stop BEFORE DELETE ON main.project BEGIN SELECT RAISE(ABORT, 'locked'); END;").unwrap();
    assert!(store.wipe_data().is_err());
    assert!(store.conn().is_autocommit(), "no transaction left open");
    store.conn().execute_batch("DROP TRIGGER temp.stop").unwrap();
    assert_eq!(store.projects().unwrap().len(), 1, "nothing deleted");
    // what is written with it goes or stays with the data
    let failed = store.wipe_data_and(|s| {
        s.set_setting("settings.v1", "{}")?;
        Err(tracker_core::rusqlite::Error::InvalidQuery)
    });
    assert!(failed.is_err() && store.conn().is_autocommit());
    assert_eq!((store.projects().unwrap().len(), store.setting("settings.v1").unwrap()), (1, None));
    store.wipe_data_and(|s| s.set_setting("settings.v1", "{}")).unwrap();
    assert_eq!((store.projects().unwrap().len(), store.setting("settings.v1").unwrap()), (0, Some("{}".into())));
}

#[test]
fn a_session_that_changes_directory_stays_one_project() {
    let m = machine();
    let p = m.home.join(".claude/projects/C--Work-site/s.jsonl");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    let line = |id: &str, cwd: &str| {
        format!(
            r#"{{"type":"assistant","sessionId":"s-cd","timestamp":"2026-09-05T10:00:00.000Z","cwd":"{cwd}","message":{{"id":"{id}","model":"claude-sonnet-5","usage":{{"input_tokens":1,"output_tokens":1}}}}}}"#
        )
    };
    fs::write(&p, format!("{}\n{}\n", line("msg_cd1", "C:/Work/Site"), line("msg_cd2", "C:/Work/Site/src/ui"))).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let names: Vec<(String, String)> = store.projects().unwrap().into_iter().map(|p| (p.name, p.path)).collect();
    assert!(names.contains(&("Site".to_string(), "C:/Work/Site".to_string())), "{names:?}");
    assert!(!names.iter().any(|(n, _)| n == "ui"));
}

#[test]
fn a_pricing_modifier_on_a_later_copy_of_a_message_is_kept() {
    let m = machine();
    let p = m.home.join(".claude/projects/C--Work-fast/f.jsonl");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    // the first streaming copy has no speed; only the final copy says "fast"
    let first = r#"{"type":"assistant","sessionId":"s-f","timestamp":"2026-09-05T10:00:00.000Z","cwd":"C:/Work/Fast","message":{"id":"msg_f1","model":"claude-opus-5-5","usage":{"input_tokens":10,"output_tokens":1}}}"#;
    let last = r#"{"type":"assistant","sessionId":"s-f","timestamp":"2026-09-05T10:00:01.000Z","cwd":"C:/Work/Fast","message":{"id":"msg_f1","model":"claude-opus-5-5","usage":{"input_tokens":10,"output_tokens":50,"speed":"fast","service_tier":"standard","inference_geo":"us"}}}"#;
    fs::write(&p, format!("{first}\n{last}\n")).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let row: (String, Option<String>, i64) = store
        .conn()
        .query_row("SELECT speed, inference_geo, output FROM usage_event WHERE key = 'cc:msg_f1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!(row, ("fast".to_string(), Some("us".to_string()), 50));
}

#[test]
fn a_subagent_started_in_a_sub_directory_belongs_to_the_session_project() {
    let m = machine();
    let dir = m.home.join(".claude/projects/C--Work-Site");
    let sub = dir.join("s-sub/subagents/agent-1.jsonl");
    fs::create_dir_all(sub.parent().unwrap()).unwrap();
    let line = |id: &str, cwd: &str| {
        format!(
            r#"{{"type":"assistant","sessionId":"s-sub","timestamp":"2026-09-05T10:00:00.000Z","cwd":"{cwd}","message":{{"id":"{id}","model":"claude-sonnet-5","usage":{{"input_tokens":1,"output_tokens":1}}}}}}"#
        )
    };
    fs::write(dir.join("s-sub.jsonl"), format!("{}\n", line("msg_main", "C:/Work/Site"))).unwrap();
    // the agent was launched while the shell sat in a sub-directory
    fs::write(&sub, format!("{}\n", line("msg_agent", "C:/Work/Site/ui"))).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    let names: Vec<String> = store.projects().unwrap().into_iter().map(|p| p.name).collect();
    assert!(names.contains(&"Site".to_string()), "{names:?}");
    assert!(!names.contains(&"ui".to_string()), "{names:?}");
    let n: i64 = store.conn().query_row("SELECT count(*) FROM usage_event WHERE key = 'cc:msg_agent' AND project_id IS NOT NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "the subagent transcript is read");
}

fn claude_line(kind: &str, session: &str, id: &str, extra: &str, content: &str) -> String {
    let message = if kind == "assistant" {
        format!(r#"{{"id":"{id}","model":"claude-sonnet-5","content":{content},"usage":{{"input_tokens":1,"output_tokens":1}}}}"#)
    } else {
        format!(r#"{{"role":"user","content":{content}}}"#)
    };
    format!(r#"{{"type":"{kind}","sessionId":"{session}","timestamp":"2026-09-05T10:00:00.000Z","cwd":"C:/Work/Repo"{extra},"message":{message}}}"#)
}

#[test]
fn claude_branch_subagent_and_tool_calls_are_recorded_without_content() {
    let m = machine();
    let dir = m.home.join(".claude/projects/C--Work-Repo");
    fs::create_dir_all(dir.join("s-t/subagents")).unwrap();
    let branch = r#","gitBranch":"feature/login""#;
    let main = [
        claude_line("assistant", "s-t", "msg_t1", branch, r#"[{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"secret"}}]"#),
        claude_line("user", "s-t", "", branch, r#"[{"type":"tool_result","tool_use_id":"toolu_1","is_error":true,"content":"secret"}]"#),
        claude_line("assistant", "s-t", "msg_t2", branch, r#"[{"type":"tool_use","id":"toolu_2","name":"mcp__browser__navigate","input":{}}]"#),
        claude_line("user", "s-t", "", branch, r#"[{"type":"tool_result","tool_use_id":"toolu_2","content":"ok"}]"#),
        // outside a repository the branch is empty
        claude_line("assistant", "s-t", "msg_t3", r#","gitBranch":"""#, "[]"),
    ];
    fs::write(dir.join("s-t.jsonl"), main.join("\n") + "\n").unwrap();
    // a resumed session copies the first call and its result
    fs::write(dir.join("s-copy.jsonl"), format!("{}\n{}\n", main[0].replace("\"s-t\"", "\"s-copy\""), main[1])).unwrap();
    let sub = claude_line(
        "assistant",
        "s-t",
        "msg_t4",
        r#","gitBranch":"feature/login","isSidechain":true,"agentId":"agent-7","attributionAgent":"Explore""#,
        r#"[{"type":"tool_use","id":"toolu_3","name":"Grep","input":{}}]"#,
    );
    fs::write(dir.join("s-t/subagents/agent-7.jsonl"), sub + "\n").unwrap();

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    type Row = (Option<String>, Option<String>, Option<String>, Option<String>);
    let row = |key: &str| -> Row {
        store
            .conn()
            .query_row("SELECT branch, agent, thread_id, session_id FROM usage_event WHERE key = ?1", [key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap()
    };
    assert_eq!(row("cc:msg_t2"), (Some("feature/login".into()), None, None, Some("s-t".into())));
    assert_eq!(row("cc:msg_t3").0, None, "no branch outside a repository");
    assert_eq!(row("cc:msg_t4"), (Some("feature/login".into()), Some("Explore".into()), Some("agent-7".into()), Some("s-t".into())));

    let calls: Vec<(String, String, Option<String>, Option<i64>)> = {
        let mut st = store.conn().prepare("SELECT key, name, agent, failed FROM tool_call ORDER BY key").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(
        calls,
        vec![
            ("cct:toolu_1".into(), "Bash".into(), None, Some(1)),
            ("cct:toolu_2".into(), "mcp__browser__navigate".into(), None, Some(0)),
            ("cct:toolu_3".into(), "Grep".into(), Some("Explore".into()), None),
        ],
        "one row per call however often it was copied; outcome from tool_result"
    );
    // nothing of the call's input or output is stored anywhere
    let dump: String = store
        .conn()
        .query_row("SELECT group_concat(key || name || COALESCE(agent,'') || COALESCE(session_id,''), '|') FROM tool_call", [], |r| r.get(0))
        .unwrap();
    assert!(!dump.contains("secret"));
    let projects: i64 = store.conn().query_row("SELECT count(*) FROM tool_call WHERE project_id IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(projects, 0, "tool calls belong to the session's project");
}

#[test]
fn codex_subagents_count_toward_their_parent_and_actions_are_recorded() {
    let m = machine();
    let dir = m.home.join(".codex/sessions/2026/09/05");
    fs::create_dir_all(&dir).unwrap();
    let name = "rollout-2026-09-05T10-00-00-0199aaaa-bbbb-7ccc-8ddd-eeeeffff0009.jsonl";
    let lines = [
        r#"{"timestamp":"2026-09-05T10:00:00.000Z","type":"session_meta","payload":{"id":"0199aaaa-bbbb-7ccc-8ddd-eeeeffff0009","cwd":"C:\\Work\\Repo","originator":"codex_cli_rs","source":"cli","git":{"commit_hash":"abc","branch":"main","repository_url":"https://example.invalid/r.git"}}}"#,
        r#"{"timestamp":"2026-09-05T10:00:01.000Z","type":"turn_context","payload":{"model":"gpt-5.6-sol"}}"#,
        r#"{"timestamp":"2026-09-05T10:00:02.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10,"output_tokens":1},"last_token_usage":{"input_tokens":10,"output_tokens":1}}}}"#,
        r#"{"timestamp":"2026-09-05T10:00:03.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"i1","command":["secret"],"status":"failed","exit_code":1}}}"#,
        r#"{"timestamp":"2026-09-05T10:00:04.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"FileChange","id":"i2","status":"completed","changes":{}}}}"#,
        r#"{"timestamp":"2026-09-05T10:00:05.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"McpToolCall","id":"i3","server":"node_repl","tool":"js","status":"completed","result":{"isError":false}}}}"#,
        r#"{"timestamp":"2026-09-05T10:00:06.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"Extension","id":"i4","kind":"web.search","query":"secret"}}}"#,
        r#"{"timestamp":"2026-09-05T10:00:07.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"Reasoning","id":"i5","summary_text":["secret"]}}}"#,
    ];
    fs::write(dir.join(name), lines.join("\n") + "\n").unwrap();

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    // the fixture's guardian rollout counts toward its parent session
    let (session, agent, thread): (String, Option<String>, Option<String>) = store
        .conn()
        .query_row(
            "SELECT session_id, agent, thread_id FROM usage_event WHERE key LIKE 'cx:0199aaaa-bbbb-7ccc-8ddd-eeeeffff0002:%'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(session, "0199aaaa-bbbb-7ccc-8ddd-eeeeffff0001");
    assert_eq!(agent.as_deref(), Some("guardian"));
    assert_eq!(thread.as_deref(), Some("0199aaaa-bbbb-7ccc-8ddd-eeeeffff0002"));
    let branch: Option<String> = store
        .conn()
        .query_row("SELECT branch FROM usage_event WHERE key LIKE 'cx:0199aaaa-bbbb-7ccc-8ddd-eeeeffff0009:%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(branch.as_deref(), Some("main"));

    let calls: Vec<(String, Option<i64>)> = {
        let mut st = store.conn().prepare("SELECT name, failed FROM tool_call WHERE tool = 'codex' ORDER BY ts_ms").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(
        calls,
        vec![("shell".into(), Some(1)), ("apply_patch".into(), Some(0)), ("mcp__node_repl__js".into(), Some(0)), ("web_search".into(), None)]
    );
}

#[test]
fn rows_read_before_this_version_learn_their_subagent_session_on_the_next_read() {
    let m = machine();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    // what an older version stored: the subagent's own id as the session, no agent or thread
    store
        .conn()
        .execute(
            "UPDATE usage_event SET session_id = '0199aaaa-bbbb-7ccc-8ddd-eeeeffff0002', agent = NULL, thread_id = NULL, branch = NULL
             WHERE key LIKE 'cx:0199aaaa-bbbb-7ccc-8ddd-eeeeffff0002:%'",
            [],
        )
        .unwrap();
    store.conn().execute("DELETE FROM file_checkpoint", []).unwrap();
    run(&mut store, &m.env);
    let (session, agent): (String, Option<String>) = store
        .conn()
        .query_row("SELECT session_id, agent FROM usage_event WHERE key LIKE 'cx:0199aaaa-bbbb-7ccc-8ddd-eeeeffff0002:%'", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((session.as_str(), agent.as_deref()), ("0199aaaa-bbbb-7ccc-8ddd-eeeeffff0001", Some("guardian")));
    assert_eq!(sums(&store, "codex").events, 5, "re-reading adds nothing");
}

const P: &str = "0199bbbb-0000-7000-8000-00000000000a";
const F: &str = "0199bbbb-0000-7000-8000-00000000000b";
const S2: &str = "0199bbbb-0000-7000-8000-00000000000c";

fn cx_meta(ts: &str, id: &str, extra: &str) -> String {
    format!(r#"{{"timestamp":"{ts}","type":"session_meta","payload":{{"id":"{id}","session_id":"{id}","cwd":"C:\\Work\\Repo","originator":"codex_cli_rs","source":"cli"{extra}}}}}"#)
}

fn cx_turn(ts: &str, model: &str) -> String {
    format!(r#"{{"timestamp":"{ts}","type":"turn_context","payload":{{"model":"{model}"}}}}"#)
}

fn cx_usage(i: u64, c: u64, o: u64) -> String {
    format!(r#"{{"input_tokens":{i},"cached_input_tokens":{c},"output_tokens":{o},"reasoning_output_tokens":0,"total_tokens":{}}}"#, i + o)
}

fn cx_tokens(ts: &str, total: (u64, u64, u64), last: (u64, u64, u64), limits: bool) -> String {
    let rl = if limits {
        r#"{"limit_id":"codex","plan_type":"plus","primary":{"used_percent":40.0,"window_minutes":300,"resets_at":1789300000}}"#
    } else {
        "null"
    };
    format!(
        r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{},"last_token_usage":{}}},"rate_limits":{rl}}}}}"#,
        cx_usage(total.0, total.1, total.2),
        cx_usage(last.0, last.1, last.2)
    )
}

fn cx_action(ts: &str, call: &str) -> String {
    format!(r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"CommandExecution","id":"{call}","status":"completed","exit_code":0}}}}}}"#)
}

fn cx_settings(ts: &str, thread: &str) -> String {
    format!(r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"thread_settings_applied","thread_id":"{thread}","thread_settings":{{}}}}}}"#)
}

/// The settings Codex 0.171 writes before each turn; its model list names the `priority` tier Fast.
fn cx_tier(ts: &str, thread: &str, tier: &str) -> String {
    format!(
        r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"thread_settings_applied","thread_id":"{thread}","thread_settings":{{"model":"gpt-6.2-sol","model_provider_id":"openai","service_tier":"{tier}","reasoning_effort":"high"}}}}}}"#
    )
}

fn codex_tiers(store: &Store) -> Vec<(Option<String>, Option<String>)> {
    let mut st = store.conn().prepare("SELECT speed, service_tier FROM usage_event WHERE tool = 'codex' ORDER BY ts_ms").unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

fn cx_subagent_meta(ts: &str, id: &str, parent: &str, root: &str, depth: u32, role: &str) -> String {
    format!(
        r#"{{"timestamp":"{ts}","type":"session_meta","payload":{{"id":"{id}","session_id":"{root}","cwd":"C:\\Work\\Repo","originator":"codex_cli_rs","source":{{"subagent":{{"thread_spawn":{{"parent_thread_id":"{parent}","depth":{depth},"agent_role":"{role}"}}}}}},"parent_thread_id":"{parent}"}}}}"#
    )
}

/// The parent thread's own log: two requests, a limit reading and one action.
fn parent_log(ts: [&str; 5]) -> Vec<String> {
    vec![
        cx_meta(ts[0], P, ""),
        cx_turn(ts[1], "gpt-5.6-sol"),
        cx_tokens(ts[2], (100_000, 80_000, 2_000), (100_000, 80_000, 2_000), true),
        cx_action(ts[3], "call_1"),
        cx_tokens(ts[4], (220_000, 180_000, 5_000), (120_000, 100_000, 3_000), false),
    ]
}

const PARENT_TS: [&str; 5] =
    ["2026-09-10T10:00:00.000Z", "2026-09-10T10:00:01.000Z", "2026-09-10T10:01:00.000Z", "2026-09-10T10:01:30.000Z", "2026-09-10T10:02:00.000Z"];
const COPY_TS: [&str; 5] =
    ["2026-09-10T11:00:00.001Z", "2026-09-10T11:00:00.002Z", "2026-09-10T11:00:00.003Z", "2026-09-10T11:00:00.004Z", "2026-09-10T11:00:00.005Z"];

struct CodexHome {
    _dir: tempfile::TempDir,
    env: Env,
    day: std::path::PathBuf,
}

fn codex_home() -> CodexHome {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let day = home.join(".codex/sessions/2026/09/10");
    fs::create_dir_all(&day).unwrap();
    let env = Env { home: Some(home.clone()), roaming: Some(home.join("AppData/Roaming")), local: Some(home.join("AppData/Local")), ..Default::default() };
    CodexHome { _dir: dir, env, day }
}

fn write_rollout(h: &CodexHome, id: &str, lines: &[String]) {
    fs::write(h.day.join(format!("rollout-2026-09-10T10-00-00-{id}.jsonl")), lines.join("\n") + "\n").unwrap();
}

type CodexRow = (i64, String, Option<String>, Option<String>, i64);

fn codex_rows(store: &Store) -> Vec<CodexRow> {
    let mut st = store
        .conn()
        .prepare("SELECT ts_ms, session_id, agent, thread_id, input + cache_read + cache_write + output FROM usage_event WHERE tool = 'codex' ORDER BY ts_ms")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap().map(Result::unwrap).collect()
}

fn count(store: &Store, sql: &str) -> i64 {
    store.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn ms(ts: &str) -> i64 {
    tracker_core::model::parse_ts_ms(ts).unwrap()
}

fn fork_log(own_marker: bool) -> Vec<String> {
    let mut fork = vec![cx_meta("2026-09-10T11:00:00.000Z", F, &format!(r#","forked_from_id":"{P}""#))];
    fork.extend(parent_log(COPY_TS));
    if own_marker {
        fork.push(cx_settings("2026-09-10T11:00:00.006Z", F));
    }
    fork.push(cx_turn("2026-09-10T11:00:30.000Z", "gpt-5.6-sol"));
    fork.push(cx_tokens("2026-09-10T11:01:00.000Z", (350_000, 290_000, 6_000), (130_000, 110_000, 1_000), true));
    fork.push(cx_action("2026-09-10T11:01:10.000Z", "call_2"));
    fork
}

#[test]
fn a_codex_fork_does_not_count_the_copied_history_again() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    write_rollout(&h, F, &fork_log(true));

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 3, "two parent requests and the fork's own one");
    assert_eq!(rows.iter().map(|r| r.4).sum::<i64>(), 102_000 + 123_000 + 131_000);
    assert_eq!(rows[0].0, ms(PARENT_TS[2]), "the original time is kept, not the copy's");
    assert_eq!(rows[1].0, ms(PARENT_TS[4]));
    assert_eq!((rows[0].1.as_str(), rows[2].1.as_str()), (P, F));
    assert_eq!(count(&store, "SELECT count(*) FROM tool_call WHERE tool = 'codex'"), 2);
    assert_eq!(count(&store, "SELECT count(*) FROM limit_snapshot WHERE source = 'codex_rollout'"), 2, "a copied reading is not a new reading");

    let before = codex_rows(&store);
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store), before, "re-reading adds nothing");
}

#[test]
fn a_fork_without_an_owner_marker_ends_its_copy_at_the_first_pause() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    write_rollout(&h, F, &fork_log(false));
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].1, F);
}

#[test]
fn a_subagent_with_forked_context_keeps_its_own_label() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    let mut sub = vec![cx_subagent_meta("2026-09-10T11:00:00.000Z", F, P, P, 1, "explorer")];
    sub.extend(parent_log(COPY_TS));
    sub.push(cx_turn("2026-09-10T11:00:00.006Z", "gpt-5.6-terra"));
    sub.push(cx_tokens("2026-09-10T11:00:05.000Z", (230_000, 180_000, 5_500), (10_000, 0, 500), false));
    write_rollout(&h, F, &sub);

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.iter().filter(|r| r.2.is_none()).count(), 2, "the parent's requests stay main-agent requests");
    let own = &rows[2];
    assert_eq!((own.1.as_str(), own.2.as_deref(), own.3.as_deref()), (P, Some("explorer"), Some(F)));
}

#[test]
fn a_fork_read_before_its_parent_ends_up_the_same() {
    let h = codex_home();
    write_rollout(&h, F, &fork_log(true));
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 3, "the copy is the only record of the parent so far");

    write_rollout(&h, P, &parent_log(PARENT_TS));
    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, ms(PARENT_TS[2]), "the parent's own log moves the request back to its real time");
}

#[test]
fn a_resumed_codex_session_and_a_full_context_add_no_requests() {
    let h = codex_home();
    let resent = cx_tokens("2026-09-11T09:00:00.000Z", (100_000, 80_000, 2_000), (100_000, 80_000, 2_000), false)
        .replace(r#""cached_input_tokens":80000,"#, r#""cached_input_tokens":80000,"cache_write_input_tokens":0,"#);
    let lines = vec![
        cx_meta(PARENT_TS[0], P, ""),
        cx_turn(PARENT_TS[1], "gpt-5.6-sol"),
        cx_tokens(PARENT_TS[2], (100_000, 80_000, 2_000), (100_000, 80_000, 2_000), false),
        resent,
        cx_tokens("2026-09-11T09:01:00.000Z", (220_000, 180_000, 5_000), (120_000, 100_000, 3_000), false),
        cx_tokens("2026-09-11T09:02:00.000Z", (258_400, 180_000, 5_000), (0, 0, 0), false),
    ];
    write_rollout(&h, P, &lines);
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 2);
}

#[test]
fn a_nested_subagent_counts_toward_the_root_session() {
    let h = codex_home();
    let meta = cx_subagent_meta(PARENT_TS[0], S2, F, P, 2, "worker");
    write_rollout(&h, S2, &[meta, cx_turn(PARENT_TS[1], "gpt-5.6-terra"), cx_tokens(PARENT_TS[2], (1_000, 0, 10), (1_000, 0, 10), false)]);
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store)[0].1, P);
}

/// Byte offsets of the lines with the given payload type, as an older version keyed them.
fn offsets_of(lines: &[String], kind: &str) -> Vec<usize> {
    let mut at = 0;
    let mut out = Vec::new();
    for l in lines {
        if l.contains(&format!(r#""type":"{kind}""#)) {
            out.push(at);
        }
        at += l.len() + 1;
    }
    out
}

/// Rows an older version stored for the parent's log: offset keys, real times.
fn store_offset_rows(store: &Store, thread: &str, lines: &[String], times: &[&str]) {
    let usages = [(20_000i64, 80_000i64, 2_000i64), (20_000, 100_000, 3_000)];
    for ((off, ts), (input, cached, out)) in offsets_of(lines, "token_count").iter().zip(times).zip(usages) {
        store
            .conn()
            .execute(
                "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output,
                     reasoning, request_input, web_search, accuracy, source)
                 VALUES(?1, ?2, 'codex', 'gpt-5.6-sol', ?3, ?4, ?5, 0, 0, ?6, 0, ?4 + ?5, 0, 'exact', 'codex_rollout')",
                rusqlite::params![format!("cx:{thread}:{off}"), ms(ts), thread, input, cached, out],
            )
            .unwrap();
    }
    for off in offsets_of(lines, "item_completed") {
        store
            .conn()
            .execute(
                "INSERT INTO tool_call(key, ts_ms, tool, session_id, name, failed) VALUES(?1, 1, 'codex', ?2, 'shell', 0)",
                rusqlite::params![format!("cxt:{thread}:{off}"), thread],
            )
            .unwrap();
    }
}

#[test]
fn rows_an_older_version_keyed_by_offset_are_replaced_file_by_file() {
    let h = codex_home();
    let parent = parent_log(PARENT_TS);
    write_rollout(&h, P, &parent);
    let mut store = Store::open_in_memory().unwrap();
    store_offset_rows(&store, P, &parent, &[PARENT_TS[2], PARENT_TS[4]]);
    store
        .conn()
        .execute(
            "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output, reasoning,
                 request_input, web_search, accuracy, source)
             VALUES('cx:0199dead-0000-7000-8000-000000000000:42', 1, 'codex', 'gpt-5.6-sol', 'gone', 7, 0, 0, 0, 1, 0, 7, 0, 'exact', 'codex_rollout')",
            [],
        )
        .unwrap();
    assert_eq!(codex_rows(&store).len(), 3);

    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 3, "the parent's two requests once, and the row of a log that is gone");
    assert!(rows.iter().any(|r| r.1 == "gone"));
    assert_eq!(count(&store, "SELECT count(*) FROM tool_call WHERE tool = 'codex'"), 1);
}

#[test]
fn a_copy_takes_over_an_original_whose_log_is_gone() {
    let h = codex_home();
    let mut store = Store::open_in_memory().unwrap();
    store_offset_rows(&store, P, &parent_log(PARENT_TS), &[PARENT_TS[2], PARENT_TS[4]]);
    write_rollout(&h, F, &fork_log(true));

    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 3, "the parent's requests are not counted again from the copy");
    assert_eq!((rows[0].0, rows[1].0), (ms(PARENT_TS[2]), ms(PARENT_TS[4])), "and keep their real times");
}

#[test]
fn a_fork_of_a_fork_counts_each_request_once() {
    let h = codex_home();
    let f2: &str = "0199bbbb-0000-7000-8000-00000000000d";
    write_rollout(&h, P, &parent_log(PARENT_TS));
    let fork = fork_log(false);
    write_rollout(&h, F, &fork);
    let burst = |i: usize| format!("2026-09-10T12:00:00.{:03}Z", i + 1);
    let mut f2_log = vec![cx_meta("2026-09-10T12:00:00.000Z", f2, &format!(r#","forked_from_id":"{F}""#))];
    for (i, line) in fork.iter().enumerate() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        f2_log.push(line.replace(v["timestamp"].as_str().unwrap(), &burst(i)));
    }
    f2_log.push(cx_tokens("2026-09-10T12:05:00.000Z", (360_000, 300_000, 6_500), (10_000, 10_000, 500), false));
    write_rollout(&h, f2, &f2_log);

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 4);
}

#[test]
fn a_copy_ends_at_the_first_model_pause_even_with_lines_in_between() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    let item = |ts: &str| format!(r#"{{"timestamp":"{ts}","type":"response_item","payload":{{"type":"message","role":"assistant"}}}}"#);
    let mut sub = vec![cx_subagent_meta("2026-09-10T11:00:00.000Z", F, P, P, 1, "explorer")];
    sub.extend(parent_log(COPY_TS));
    sub.push(cx_turn("2026-09-10T11:00:00.006Z", "gpt-5.6-terra"));
    sub.push(item("2026-09-10T11:00:01.500Z"));
    sub.push(cx_tokens("2026-09-10T11:00:01.520Z", (230_000, 180_000, 5_500), (10_000, 0, 500), true));
    write_rollout(&h, F, &sub);

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].2.as_deref(), Some("explorer"));
    assert_eq!(count(&store, "SELECT count(*) FROM limit_snapshot WHERE source = 'codex_rollout'"), 2, "the subagent's own reading is kept");
}

#[test]
fn a_reviewers_forwarded_items_do_not_take_over_the_parents_log() {
    let h = codex_home();
    let forwarded = r#"{"timestamp":"2026-09-10T10:01:40.000Z","type":"event_msg","payload":{"type":"item_completed","thread_id":"0199ffff-0000-7000-8000-000000000001","item":{"type":"CommandExecution","id":"call_r","status":"completed","exit_code":0}}}"#;
    let mut lines = parent_log(PARENT_TS);
    lines.insert(4, forwarded.to_owned());
    write_rollout(&h, P, &lines);
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert!(codex_rows(&store).iter().all(|r| r.1 == P));
    assert_eq!(count(&store, "SELECT count(*) FROM limit_snapshot WHERE source = 'codex_rollout'"), 1);
}

#[test]
fn a_model_missing_in_a_copy_is_learned_from_the_original() {
    let h = codex_home();
    let mut fork = vec![cx_meta("2026-09-10T11:00:00.000Z", F, &format!(r#","forked_from_id":"{P}""#))];
    fork.extend(parent_log(COPY_TS).into_iter().filter(|l| !l.contains("turn_context")));
    write_rollout(&h, F, &fork);
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(count(&store, "SELECT count(*) FROM usage_event WHERE model = 'unknown'"), 2);

    write_rollout(&h, P, &parent_log(PARENT_TS));
    run(&mut store, &h.env);
    assert_eq!(count(&store, "SELECT count(*) FROM usage_event WHERE model = 'unknown'"), 0);
}

#[test]
fn an_old_backup_brings_its_tool_calls_for_new_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("old.db");
    {
        let old = Store::open(&backup).unwrap();
        old.conn()
            .execute_batch(
                "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output,
                     reasoning, request_input, web_search, accuracy, source)
                 VALUES('cx:Q:100', 1, 'codex', 'gpt-5.6-sol', 'Q', 10, 0, 0, 0, 1, 0, 10, 0, 'exact', 'codex_rollout');
                 INSERT INTO tool_call(key, ts_ms, tool, session_id, name, failed) VALUES('cxt:Q:800', 1, 'codex', 'Q', 'shell', 0);
                 PRAGMA user_version = 8;",
            )
            .unwrap();
    }
    let mut store = Store::open_in_memory().unwrap();
    store.merge_from(&backup).unwrap();
    assert_eq!(count(&store, "SELECT count(*) FROM usage_event WHERE session_id = 'Q'"), 1);
    assert_eq!(count(&store, "SELECT count(*) FROM tool_call WHERE session_id = 'Q'"), 1);
}

/// Offset-keyed rows an older version stored for one log, every token_count line under the id
/// that was current there (the last `session_meta` seen).
fn store_offset_rows_of(store: &Store, lines: &[String], usages: &[(i64, i64, i64)], times: &[&str]) {
    let mut at = 0usize;
    let mut sid = String::new();
    let mut n = 0;
    for l in lines {
        let v: serde_json::Value = serde_json::from_str(l).unwrap();
        if v["type"] == "session_meta" {
            sid = v["payload"]["id"].as_str().unwrap().to_owned();
        }
        if v["payload"]["type"] == "token_count" {
            let (input, cached, out) = usages[n];
            store
                .conn()
                .execute(
                    "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output,
                         reasoning, request_input, web_search, accuracy, source)
                     VALUES(?1, ?2, 'codex', 'gpt-5.6-sol', ?3, ?4, ?5, 0, 0, ?6, 0, ?4 + ?5, 0, 'exact', 'codex_rollout')",
                    rusqlite::params![format!("cx:{sid}:{at}"), ms(times[n]), sid, input, cached, out],
                )
                .unwrap();
            n += 1;
        }
        at += l.len() + 1;
    }
}

const P_USAGES: [(i64, i64, i64); 2] = [(20_000, 80_000, 2_000), (20_000, 100_000, 3_000)];
const F_OWN: (i64, i64, i64) = (20_000, 110_000, 1_000);

fn fork_of_fork(f2: &str, fork: &[String]) -> Vec<String> {
    let mut out = vec![cx_meta("2026-09-10T12:00:00.000Z", f2, &format!(r#","forked_from_id":"{F}""#))];
    for (i, line) in fork.iter().enumerate() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        out.push(line.replace(v["timestamp"].as_str().unwrap(), &format!("2026-09-10T12:00:00.{:03}Z", i + 1)));
    }
    out.push(cx_settings("2026-09-10T12:00:00.900Z", f2));
    out.push(cx_tokens("2026-09-10T12:05:00.000Z", (360_000, 300_000, 6_500), (10_000, 10_000, 500), false));
    out
}

#[test]
fn old_rows_of_two_vanished_logs_are_counted_once_from_a_later_copy() {
    let h = codex_home();
    let f2 = "0199bbbb-0000-7000-8000-00000000000d";
    let fork = fork_log(true);
    let mut store = Store::open_in_memory().unwrap();
    store_offset_rows_of(&store, &parent_log(PARENT_TS), &P_USAGES, &[PARENT_TS[2], PARENT_TS[4]]);
    store_offset_rows_of(&store, &fork, &[P_USAGES[0], P_USAGES[1], F_OWN], &[COPY_TS[2], COPY_TS[4], "2026-09-10T11:01:00.000Z"]);
    assert_eq!(codex_rows(&store).len(), 5, "what the old version stored: the parent's requests twice");
    write_rollout(&h, f2, &fork_of_fork(f2, &fork));

    run(&mut store, &h.env);
    let rows = codex_rows(&store);
    assert_eq!(rows.len(), 4, "the parent's two requests, the fork's own and the second fork's own");
    assert_eq!((rows[0].0, rows[1].0), (ms(PARENT_TS[2]), ms(PARENT_TS[4])));
    assert_eq!(rows[2].0, ms("2026-09-10T11:01:00.000Z"));
}

#[test]
fn forks_from_codex_versions_without_forked_from_id_count_once() {
    let h = codex_home();
    let f2 = "0199bbbb-0000-7000-8000-00000000000d";
    write_rollout(&h, P, &parent_log(PARENT_TS));
    let fork: Vec<String> = fork_log(false).into_iter().map(|l| l.replace(&format!(r#","forked_from_id":"{P}""#), "")).collect();
    write_rollout(&h, F, &fork);
    let f2_log: Vec<String> = fork_of_fork(f2, &fork)
        .into_iter()
        .filter(|l| !l.contains("thread_settings_applied"))
        .map(|l| l.replace(&format!(r#","forked_from_id":"{F}""#), ""))
        .collect();
    write_rollout(&h, f2, &f2_log);

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 4);
}

#[test]
fn sibling_forks_keep_identical_requests_apart() {
    let h = codex_home();
    let f3 = "0199bbbb-0000-7000-8000-00000000000e";
    write_rollout(&h, P, &parent_log(PARENT_TS));
    write_rollout(&h, F, &fork_log(true));
    let sibling: Vec<String> = fork_log(true).into_iter().map(|l| l.replace(F, f3)).collect();
    write_rollout(&h, f3, &sibling);

    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 4, "each fork's own request counts, even with identical usage");
}

#[test]
fn readings_an_older_version_copied_into_a_fork_are_removed() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    write_rollout(&h, F, &fork_log(true));
    let mut store = Store::open_in_memory().unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO limit_snapshot(ts_ms, provider, tool, limit_id, window, used_pct, resets_at, source, accuracy)
             VALUES(?1, 'openai', 'codex', 'codex', 'five_hour', 40.0, 1789300000, 'codex_rollout', 'exact')",
            [ms(COPY_TS[2])],
        )
        .unwrap();
    // other logs' readings of the same millisecond: another pool, and the weekly window
    store
        .conn()
        .execute(
            "INSERT INTO limit_snapshot(ts_ms, provider, tool, limit_id, window, used_pct, resets_at, source, accuracy)
             VALUES(?1, 'openai', 'codex', 'codex_other', 'five_hour', 7.0, 1789300000, 'codex_rollout', 'exact'),
                   (?1, 'openai', 'codex', 'codex', 'seven_day', 55.0, 1789900000, 'codex_rollout', 'exact')",
            [ms(COPY_TS[2])],
        )
        .unwrap();
    run(&mut store, &h.env);
    assert_eq!(count(&store, "SELECT count(*) FROM limit_snapshot WHERE source = 'codex_rollout'"), 4, "the parent's, the fork's own and the other logs' two");
    assert_eq!(count(&store, "SELECT count(*) FROM limit_snapshot WHERE window = 'five_hour' AND limit_id = 'codex' AND used_pct = 40.0"), 2, "not the copy");
}

#[test]
fn a_session_less_row_does_not_block_an_old_backup() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("old.db");
    {
        let old = Store::open(&backup).unwrap();
        old.conn()
            .execute_batch(
                "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output,
                     reasoning, request_input, web_search, accuracy, source)
                 VALUES('cx:Q:100', 1, 'codex', 'gpt-5.6-sol', 'Q', 10, 0, 0, 0, 1, 0, 10, 0, 'exact', 'codex_rollout');
                 PRAGMA user_version = 8;",
            )
            .unwrap();
    }
    let mut store = Store::open_in_memory().unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output, reasoning,
                 request_input, web_search, accuracy, source)
             VALUES('cx:Z:1', 1, 'codex', 'gpt-5.6-sol', NULL, 1, 0, 0, 0, 1, 0, 1, 0, 'exact', 'codex_rollout')",
            [],
        )
        .unwrap();
    store.merge_from(&backup).unwrap();
    assert_eq!(count(&store, "SELECT count(*) FROM usage_event WHERE session_id = 'Q'"), 1);
}

#[test]
fn codex_requests_with_a_null_total_are_not_taken_for_repeats() {
    let h = codex_home();
    let no_total = |ts: &str, last: (u64, u64, u64)| {
        format!(
            r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":null,"last_token_usage":{}}},"rate_limits":null}}}}"#,
            cx_usage(last.0, last.1, last.2)
        )
    };
    let lines = vec![
        cx_meta(PARENT_TS[0], P, ""),
        cx_turn(PARENT_TS[1], "gpt-5.6-sol"),
        no_total(PARENT_TS[2], (1_000, 0, 10)),
        no_total(PARENT_TS[4], (2_000, 0, 20)),
    ];
    write_rollout(&h, P, &lines);
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 2);
}

#[test]
fn a_complete_last_line_without_a_newline_is_read_once() {
    let h = codex_home();
    let path = h.day.join(format!("rollout-2026-09-10T10-00-00-{P}.jsonl"));
    fs::write(&path, parent_log(PARENT_TS).join("\n")).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 2);
    assert_eq!(run(&mut store, &h.env).files_read, 0, "nothing is left waiting");

    let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(f).unwrap();
    writeln!(f, "{}", cx_tokens("2026-09-10T10:03:00.000Z", (230_000, 180_000, 5_500), (10_000, 0, 500), false)).unwrap();
    let rep = run(&mut store, &h.env);
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    assert_eq!(codex_rows(&store).len(), 3);
}

#[test]
fn projects_are_found_again_after_a_wipe_or_a_rolled_back_write() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    let mut store = Store::open_in_memory().unwrap();
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_tool_calls(&[tracker_core::model::ToolCall {
            key: "cxt:iprobe".into(),
            ts_ms: 1,
            tool: tracker_core::model::Tool::Codex,
            session_id: None,
            project_path: Some(r"C:\Work\Repo".into()),
            agent: None,
            name: "shell".into(),
            failed: None,
            turn: None,
            request: None,
        }])
        .unwrap();
    }
    let rep = run(&mut store, &h.env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(codex_rows(&store).len(), 2);

    store.wipe_data().unwrap();
    let rep = run(&mut store, &h.env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(codex_rows(&store).len(), 2);
    assert_eq!(store.projects().unwrap().len(), 1);
}

#[test]
fn a_wipe_on_another_connection_does_not_leave_stale_project_ids() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("tracker.db");
    let mut worker = Store::open(&db).unwrap();
    let mut tx = worker.transaction().unwrap();
    tx.upsert_tool_calls(&[tracker_core::model::ToolCall {
        key: "cxt:iprobe".into(),
        ts_ms: 1,
        tool: tracker_core::model::Tool::Codex,
        session_id: None,
        project_path: Some(r"C:\Work\Repo".into()),
        agent: None,
        name: "shell".into(),
        failed: None,
        turn: None,
        request: None,
    }])
    .unwrap();
    tx.commit().unwrap();
    let ui = Store::open(&db).unwrap();
    ui.wipe_data().unwrap();
    ui.conn().execute("INSERT INTO project(path, name) VALUES('other-root', 'Other')", []).unwrap();

    let rep = run(&mut worker, &h.env);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(codex_rows(&worker).len(), 2);
    assert_eq!(count(&worker, "SELECT count(*) FROM usage_event u JOIN project p ON p.id = u.project_id WHERE p.path = 'other-root'"), 0);
}

#[test]
fn a_backup_replaces_the_old_one_only_when_complete_and_never_the_live_database() {
    let h = codex_home();
    write_rollout(&h, P, &parent_log(PARENT_TS));
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("tracker.db");
    let mut store = Store::open(&db).unwrap();
    run(&mut store, &h.env);

    let backup = dir.path().join("backup.db");
    fs::write(&backup, b"an older backup").unwrap();
    store.backup_to(&backup).unwrap();
    assert_eq!(Store::open(&backup).unwrap().event_count().unwrap(), 2);

    let blocked = dir.path().join("blocked.db");
    fs::create_dir(&blocked).unwrap();
    assert!(store.backup_to(&blocked).is_err());
    assert!(blocked.is_dir());

    for live in ["tracker.db", "TRACKER.DB-wal", "tracker.db-shm"] {
        assert!(store.backup_to(&dir.path().join(live)).is_err(), "{live}");
    }
    assert_eq!(store.event_count().unwrap(), 2);
    let names: Vec<String> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
}

#[test]
fn an_imported_backup_cannot_bring_negative_or_absurd_counts() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("odd.db");
    {
        let old = Store::open(&backup).unwrap();
        old.conn()
            .execute_batch(
                "INSERT INTO usage_event(key, ts_ms, tool, model, session_id, input, cache_read, cache_write, cache_write_1h, output,
                     reasoning, request_input, web_search, accuracy, source) VALUES
                 ('ok', 1, 'codex', 'm', 'Q', 10, 0, 0, 0, 1, 0, 10, 0, 'exact', 'codex_rollout'),
                 ('negative', 2, 'codex', 'm', 'Q', -5, 0, 0, 0, 1, 0, 10, 0, 'exact', 'codex_rollout'),
                 ('huge', 3, 'codex', 'm', 'Q', 10, 0, 0, 0, 9000000000000000000, 0, 10, 0, 'exact', 'codex_rollout'),
                 ('text', 'later', 'codex', 'm', 'Q', 10, 0, 0, 0, 1, 0, 10, 0, 'exact', 'codex_rollout'),
                 ('real', 5, 'codex', 'm', 'Q', 10.5, 0, 0, 0, 1, 0, 10, 0, 'exact', 'codex_rollout');
                 INSERT INTO limit_snapshot(ts_ms, provider, tool, window, used_pct, resets_at, source, accuracy) VALUES
                 (1, 'openai', 'codex', 'five_hour', 40.0, 100, 'codex_rollout', 'exact'),
                 (2, 'openai', 'codex', 'five_hour', 9e999, 100, 'codex_rollout', 'exact'),
                 (3, 'openai', 'codex', 'five_hour', 40.0, 'soon', 'codex_rollout', 'exact');",
            )
            .unwrap();
    }
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(store.merge_from(&backup).unwrap(), (1, 1));
    assert_eq!(store.events_between(0, i64::MAX).unwrap().len(), 1);
    assert_eq!(store.limits_between(0, i64::MAX).unwrap().len(), 1);
}

#[test]
fn old_rows_of_a_later_vanished_copy_are_taken_by_an_earlier_copy() {
    let h = codex_home();
    let f2 = "0199bbbb-0000-7000-8000-00000000000d";
    let mut store = Store::open_in_memory().unwrap();
    store_offset_rows_of(&store, &parent_log(PARENT_TS), &P_USAGES, &[PARENT_TS[2], PARENT_TS[4]]);
    let mut later: Vec<String> = fork_log(true).into_iter().map(|l| l.replace(F, f2).replace("2026-09-10T11:", "2026-09-10T12:")).collect();
    later.insert(1, cx_turn("2026-09-10T12:00:00.000Z", "gpt-5.6-sol"));
    store_offset_rows_of(&store, &later, &[P_USAGES[0], P_USAGES[1], F_OWN], &["2026-09-10T12:00:00.003Z", "2026-09-10T12:00:00.005Z", "2026-09-10T12:01:00.000Z"]);
    write_rollout(&h, F, &fork_log(true));

    run(&mut store, &h.env);
    assert_eq!(codex_rows(&store).len(), 4, "the parent's two requests, the fork's own and the vanished fork's own");
}

#[test]
fn the_status_lines_cache_misses_are_stored_with_their_largest_counts() {
    use serde_json::json;
    use tracker_core::capture::statusline;
    let dir = tempfile::tempdir().unwrap();
    let report = |misses: u64, causes: serde_json::Value| json!({"session_id": "s-1", "prompt_cache": {"requests": 20, "misses": misses, "expected_rebuilds": 0, "miss_recache_tokens": misses * 1000, "miss_causes": causes}});
    assert!(statusline::record_cache_misses(dir.path(), &report(1, json!({"tools_changed": 1})), 1_000));
    assert!(statusline::record_cache_misses(dir.path(), &report(2, json!({"tools_changed": 1, "likely_server_side": 1})), 2_000));
    let path = statusline::capture_file(dir.path());
    let files = [DiscoveredFile { file_id: file_identity(&path), path, parser: tracker_core::sources::ParserKind::StatuslineCapture, source: SourceId::ClaudeCode }];
    let mut store = Store::open_in_memory().unwrap();
    tracker_core::ingest::ingest(&mut store, &files, |_| {});
    let got = store.cache_miss_reports(0, 10_000).unwrap();
    assert_eq!(got.iter().map(|r| (r.ts_ms, r.misses, r.recached_tokens)).collect::<Vec<_>>(), [(1_000, 1, 1_000), (2_000, 2, 2_000)]);
    assert_eq!(got[1].causes, [("tools_changed".to_owned(), 1), ("likely_server_side".to_owned(), 1)]);
    // the same log read again adds nothing
    let mut again = Store::open_in_memory().unwrap();
    tracker_core::ingest::ingest(&mut again, &files, |_| {});
    tracker_core::ingest::ingest(&mut again, &files, |_| {});
    assert_eq!(again.cache_miss_reports(0, 10_000).unwrap().len(), 2);
}

#[test]
fn a_cache_miss_report_dated_ahead_of_the_clock_is_read_once_the_clock_reaches_it() {
    use serde_json::json;
    use tracker_core::capture::statusline;
    let dir = tempfile::tempdir().unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let report = |session: &str, misses: u64| json!({"session_id": session, "prompt_cache": {"requests": 20, "misses": misses, "expected_rebuilds": 0, "miss_recache_tokens": 1000}});
    assert!(statusline::record_cache_misses(dir.path(), &report("s-now", 1), now - 60_000));
    assert!(statusline::record_cache_misses(dir.path(), &report("s-ahead", 1), now + 2 * 86_400_000));
    assert!(statusline::record_cache_misses(dir.path(), &report("s-far", 1), now + 4000 * 86_400_000));
    let path = statusline::capture_file(dir.path());
    let files = [DiscoveredFile { file_id: file_identity(&path), path, parser: tracker_core::sources::ParserKind::StatuslineCapture, source: SourceId::ClaudeCode }];
    let mut store = Store::open_in_memory().unwrap();
    let stored = |store: &Store| store.cache_miss_reports(0, i64::MAX).unwrap().into_iter().map(|r| r.session_id).collect::<Vec<_>>();
    tracker_core::ingest::ingest(&mut store, &files, |_| {});
    assert_eq!(stored(&store), ["s-now"]);
    tracker_core::store::shift_clock_for_tests(3 * 86_400_000);
    tracker_core::ingest::ingest(&mut store, &files, |_| {});
    tracker_core::store::shift_clock_for_tests(0);
    assert_eq!(stored(&store), ["s-ahead", "s-now"], "the one a clock error can explain; the damaged one stays out");
}

#[test]
fn a_limit_stop_is_kept_with_the_conversation_it_stopped() {
    let m = machine();
    let p = m.home.join(".claude/projects/C--Work-stop/s.jsonl");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    let line = |session: &str, time: &str, status: &str, reset: &str| {
        format!(r#"{{"type":"assistant","sessionId":"{session}","timestamp":"2026-09-05T{time}.000Z","isApiErrorMessage":true,"message":{{"model":"<synthetic>"}},"quotaLimits":{{"status":"{status}","rateLimitType":"five_hour"{reset}}}}}"#)
    };
    fs::write(
        &p,
        [
            line("stop-a", "10:00:00", "rejected", r#","resetsAt":1788613200"#),
            line("stop-b", "10:00:01", "rejected", r#","resetsAt":1788600000"#),
            line("stop-a", "10:05:00", "allowed_warning", r#","resetsAt":1788613200"#),
            line("stop-a", "10:06:00", "rejected", ""),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &m.env);
    run(&mut store, &m.env);
    let got: Vec<(String, i64)> = store.limit_stops("stop-a", 0, i64::MAX).unwrap().into_iter().map(|s| (s.window, s.resets_at)).collect();
    assert_eq!(got, [("five_hour".to_owned(), 1_788_613_200)], "its own stop that names a reset, once");
    assert_eq!(store.limit_stops("stop-b", 0, i64::MAX).unwrap().len(), 1);
    store.wipe_data().unwrap();
    assert!(store.limit_stops("stop-a", 0, i64::MAX).unwrap().is_empty());
}

#[test]
fn a_report_an_earlier_build_passed_over_is_read_from_the_status_line_file_again() {
    use serde_json::json;
    use tracker_core::capture::statusline;
    let dir = tempfile::tempdir().unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let report = json!({"session_id": "s-old", "prompt_cache": {"requests": 20, "misses": 1, "expected_rebuilds": 0, "miss_recache_tokens": 1000}});
    assert!(statusline::record_cache_misses(dir.path(), &report, now - 60_000));
    let path = statusline::capture_file(dir.path());
    let files = [DiscoveredFile { file_id: file_identity(&path), path, parser: tracker_core::sources::ParserKind::StatuslineCapture, source: SourceId::ClaudeCode }];
    let db = dir.path().join("tracker.db");
    {
        let mut store = Store::open(&db).unwrap();
        tracker_core::ingest::ingest(&mut store, &files, |_| {});
        // the earlier build read past the report without keeping it
        store.conn().execute_batch("DELETE FROM cache_miss_report; ALTER TABLE usage_event DROP COLUMN effort; PRAGMA user_version = 17;").unwrap();
    }
    let mut store = Store::open(&db).unwrap();
    tracker_core::ingest::ingest(&mut store, &files, |_| {});
    assert_eq!(store.cache_miss_reports(0, i64::MAX).unwrap().len(), 1);
    tracker_core::ingest::ingest(&mut store, &files, |_| {});
    assert_eq!(store.cache_miss_reports(0, i64::MAX).unwrap().len(), 1);
}

#[test]
fn a_conversation_is_found_by_its_own_transcript() {
    let mut store = Store::open_in_memory().unwrap();
    let id = "0199aaaa-0000-4000-8000-000000000001";
    let root = std::path::Path::new("/home/u/.claude/projects/-p-app");
    let mut tx = store.transaction().unwrap();
    for (path, parser, at) in [
        (root.join(id).join("subagents").join("agent-a.jsonl"), "claude_code_jsonl", 3),
        (root.join(format!("x{id}.jsonl")), "claude_code_jsonl", 3),
        (root.join(format!("{id}.jsonl")), "codex_rollout", 3),
        (root.join(format!("{id}.jsonl")).with_extension("jsonl.bak"), "claude_code_jsonl", 3),
        (std::path::Path::new("/home/u/claude-work/projects/-p-app").join(format!("{id}.jsonl")), "claude_code_jsonl", 1),
        (root.join(format!("{id}.jsonl")), "claude_code_jsonl", 2),
    ] {
        tx.set_checkpoint(&path.to_string_lossy(), &format!("{at}"), parser, 1, at, 1, &serde_json::Value::Null, 0, None).unwrap();
    }
    tx.commit().unwrap();
    assert_eq!(store.claude_transcript(id).unwrap(), Some(root.join(format!("{id}.jsonl"))));
    assert_eq!(store.claude_transcript("0199aaaa-0000-4000-8000-000000000002").unwrap(), None);
    // the older copy is there to fall back on when the latest is gone from the disk
    assert_eq!(store.claude_transcripts(id).unwrap(), [root.join(format!("{id}.jsonl")), std::path::Path::new("/home/u/claude-work/projects/-p-app").join(format!("{id}.jsonl"))]);
}

#[test]
fn a_codex_request_at_the_fast_tier_is_priced_as_fast_mode() {
    let h = codex_home();
    let mut lines = vec![
        cx_meta("2026-09-10T10:00:00.000Z", P, ""),
        cx_tier("2026-09-10T10:00:01.000Z", P, "priority"),
        cx_turn("2026-09-10T10:00:01.100Z", "gpt-6.2-sol"),
        cx_tokens("2026-09-10T10:01:00.000Z", (1_000, 0, 10), (1_000, 0, 10), false),
        cx_tier("2026-09-10T10:02:00.000Z", P, "default"),
        cx_tokens("2026-09-10T10:03:00.000Z", (2_000, 0, 20), (1_000, 0, 10), false),
        cx_tier("2026-09-10T10:04:00.000Z", P, "priority"),
    ];
    write_rollout(&h, P, &lines);
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    // the turn's request arrives in a later read than its settings
    lines.push(cx_tokens("2026-09-10T10:05:00.000Z", (3_000, 0, 30), (1_000, 0, 10), false));
    write_rollout(&h, P, &lines);
    run(&mut store, &h.env);
    let fast = (Some("fast".to_owned()), Some("priority".to_owned()));
    assert_eq!(codex_tiers(&store), [fast.clone(), (None, Some("default".to_owned())), fast]);

    let book = tracker_core::pricing::PriceBook::default_book();
    let t = tracker_core::model::Tokens { input: 1_000_000, ..Default::default() };
    let cost = |speed| {
        let c = tracker_core::pricing::CostInput { model: "gpt-6.2-sol", tokens: &t, request_input: 0, web_search_requests: 0, speed, inference_geo: None, ts_ms: Some(ms("2026-09-10T10:01:00.000Z")) };
        book.cost(&c).unwrap().total()
    };
    assert!((cost(Some("fast")) - 2.0 * cost(None)).abs() < 1e-9, "the list's Fast price");
}

#[test]
fn a_codex_request_whose_tier_is_rewritten_takes_the_new_price() {
    let h = codex_home();
    let lines = |tier: &str| {
        vec![
            cx_meta("2026-09-10T10:00:00.000Z", P, ""),
            cx_tier("2026-09-10T10:00:01.000Z", P, tier),
            cx_tokens("2026-09-10T10:01:00.000Z", (1_000, 0, 10), (1_000, 0, 10), false),
        ]
    };
    write_rollout(&h, P, &lines("priority"));
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_tiers(&store), [(Some("fast".to_owned()), Some("priority".to_owned()))]);
    write_rollout(&h, P, &lines("default"));
    run(&mut store, &h.env);
    assert_eq!(codex_tiers(&store), [(None, Some("default".to_owned()))], "Standard, not the Fast price it had");
}

#[test]
fn a_fork_copy_without_its_tier_leaves_the_original_price_in_either_order() {
    let with_tier = |mut lines: Vec<String>, at: &str| {
        lines.insert(1, cx_tier(at, P, "priority"));
        lines
    };
    let parent = with_tier(parent_log(PARENT_TS), PARENT_TS[0]);
    // the copy carries no settings line, so it names no tier
    let fork = fork_log(true);
    for parent_first in [true, false] {
        let h = codex_home();
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = if parent_first { ((P, &parent), (F, &fork)) } else { ((F, &fork), (P, &parent)) };
        write_rollout(&h, a.0, a.1);
        run(&mut store, &h.env);
        write_rollout(&h, b.0, b.1);
        run(&mut store, &h.env);
        let fast = (Some("fast".to_owned()), Some("priority".to_owned()));
        assert_eq!(codex_tiers(&store)[..2], [fast.clone(), fast], "parent read first: {parent_first}");
    }
}

#[test]
fn codex_requests_read_before_this_version_learn_their_tier() {
    let h = codex_home();
    write_rollout(
        &h,
        P,
        &[
            cx_meta("2026-09-10T10:00:00.000Z", P, ""),
            cx_tier("2026-09-10T10:00:01.000Z", P, "priority"),
            cx_tokens("2026-09-10T10:01:00.000Z", (1_000, 0, 10), (1_000, 0, 10), false),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.db");
    {
        let mut store = Store::open(&path).unwrap();
        run(&mut store, &h.env);
        // what a build before v21 stored, with the log marked as read
        store.conn().execute_batch("UPDATE usage_event SET speed = NULL, service_tier = NULL; ALTER TABLE usage_event DROP COLUMN effort; PRAGMA user_version = 20;").unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    run(&mut store, &h.env);
    assert_eq!(codex_tiers(&store), [(Some("fast".to_owned()), Some("priority".to_owned()))]);
}

#[test]
fn v23_migration_and_upsert_normalize_k2_and_t3_clients_without_losing_history() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let env = Env { home: Some(home.clone()), ..Default::default() };
    let write = |p: std::path::PathBuf, text: String| {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    let claude_line = |id: &str, ep: Option<&str>| {
        let ep_field = ep.map_or(String::new(), |e| format!(r#","entrypoint":"{e}""#));
        format!(
            r#"{{"type":"assistant","sessionId":"s-k2","uuid":"u-{id}","requestId":"req_{id}","timestamp":"2026-12-19T10:00:00.000Z","cwd":"/work/app"{ep_field},"message":{{"id":"msg_{id}","model":"claude-sonnet-5","role":"assistant","content":[],"usage":{{"input_tokens":10,"output_tokens":5}}}}}}"#
        )
    };
    // regular ~/.claude and ~/.codex logs + K2 managed Claude and Codex shadow logs
    let path_in = |parts: &[&str]| parts.iter().fold(home.clone(), |p, s| p.join(s));
    let regular_claude = path_in(&[".claude", "projects", "-work-app", "s-reg.jsonl"]);
    write(regular_claude.clone(), format!("{}\n", claude_line("reg", Some("cli"))));
    let k2_claude = path_in(&[".k2", "userdata", "providers", "claudeAgent", "c1", "home", "projects", "-work-app", "s-k2.jsonl"]);
    write(k2_claude, format!("{}\n{}\n", claude_line("sdk", Some("sdk-ts")), claude_line("t3", Some("t3-code"))));

    let regular_codex = path_in(&[".codex", "sessions", "2026", "12", "19", "rollout-2026-12-19T10-00-00-0199aaaa-bbbb-7ccc-8ddd-eeeeffff0021.jsonl"]);
    write(
        regular_codex,
        [
            r#"{"timestamp":"2026-12-19T10:00:00.000Z","type":"session_meta","payload":{"id":"0199aaaa-bbbb-7ccc-8ddd-eeeeffff0021","cwd":"/work/app","originator":"K2 Code","source":"cli"}}"#.into(),
            cx_turn("2026-12-19T10:00:01.000Z", "gpt-5.4"),
            cx_tokens("2026-12-19T10:00:02.000Z", (100, 0, 10), (100, 0, 10), false),
        ]
        .join("\n")
            + "\n",
    );
    let k2_shadow_codex = path_in(&[".k2", "userdata", "providers", "codex", "c1", "shadow", "sessions", "2026", "12", "19", "rollout-2026-12-19T10-05-00-0199aaaa-bbbb-7ccc-8ddd-eeeeffff0022.jsonl"]);
    write(
        k2_shadow_codex,
        [
            r#"{"timestamp":"2026-12-19T10:05:00.000Z","type":"session_meta","payload":{"id":"0199aaaa-bbbb-7ccc-8ddd-eeeeffff0022","cwd":"/work/app","originator":"codex_cli_rs","source":"cli"}}"#.into(),
            cx_turn("2026-12-19T10:05:01.000Z", "gpt-5.4"),
            cx_tokens("2026-12-19T10:05:02.000Z", (200, 0, 20), (200, 0, 20), false),
        ]
        .join("\n")
            + "\n",
    );

    let win_reg_claude = r"C:\Users\u\.claude\projects\-work-app\win-reg.jsonl";
    let win_reg_codex = r"C:\Users\u\.codex\sessions\2026\12\19\rollout-reg.jsonl";
    let win_k2_claude = r"C:\Users\u\.k2\userdata\providers\claudeAgent\c1\home\projects\-work-app\s.jsonl";
    let win_wf_claude = r"C:\Users\u\.claude\projects\-work-app\sess\subagents\workflows\wf-1\agent.jsonl";
    let win_k2_codex = r"C:\Users\u\.k2\userdata\providers\codex\c1\shadow\sessions\2026\12\19\rollout-x.jsonl";
    let win_k2_ag = r"C:\Users\u\.k2\userdata\providers\antigravity\a1\antigravity-acp\conversations\id.db";

    let db = dir.path().join("archive.db");
    {
        let mut store = Store::open(&db).unwrap();
        run(&mut store, &env);
        assert_eq!(store.event_count().unwrap(), 5);
        // Add Windows-backslash checkpoints to verify v23 SQLite LIKE clauses on every OS.
        {
            let mut tx = store.transaction().unwrap();
            for (path, parser) in [
                (win_reg_claude, "claude_code_jsonl"),
                (win_reg_codex, "codex_rollout"),
                (win_k2_claude, "claude_code_jsonl"),
                (win_wf_claude, "claude_code_jsonl"),
                (win_k2_codex, "codex_rollout"),
                (win_k2_ag, "antigravity_db"),
            ] {
                tx.set_checkpoint(path, path, parser, 1, 1, 1, &serde_json::Value::Null, 0, None).unwrap();
            }
            tx.commit().unwrap();
        }
        // Simulate pre-v23 stored clients & version 22.
        store
            .conn()
            .execute_batch(
                "UPDATE usage_event SET client = 'sdk-ts' WHERE key = 'cc:msg_sdk';
                 UPDATE usage_event SET client = 't3-code' WHERE key = 'cc:msg_t3';
                 UPDATE usage_event SET client = 'K2 Code' WHERE session_id = '0199aaaa-bbbb-7ccc-8ddd-eeeeffff0021';
                 UPDATE usage_event SET client = 'codex_cli_rs' WHERE session_id = '0199aaaa-bbbb-7ccc-8ddd-eeeeffff0022';
                 ALTER TABLE usage_event DROP COLUMN effort; PRAGMA user_version = 22;",
            )
            .unwrap();
    }

    let mut store = Store::open(&db).unwrap();
    // v23 resets the K2 managed and workflow subagent checkpoints, and v24 every other Claude and Codex one.
    let has_cp = |store: &Store, p: &str| -> i64 { store.conn().query_row("SELECT COUNT(*) FROM file_checkpoint WHERE path = ?1", [p], |r| r.get(0)).unwrap() };
    assert_eq!(has_cp(&store, &tracker_core::discovery::file_key(&regular_claude)), 0, "regular ~/.claude checkpoint is reset");
    assert_eq!(has_cp(&store, win_reg_claude), 0, "Windows regular ~/.claude checkpoint is reset");
    assert_eq!(has_cp(&store, win_reg_codex), 0, "Windows regular ~/.codex checkpoint is reset");
    assert_eq!(has_cp(&store, win_k2_claude), 0, "Windows K2 Claude checkpoint is reset");
    assert_eq!(has_cp(&store, win_wf_claude), 0, "Windows Claude workflow subagent checkpoint is reset");
    assert_eq!(has_cp(&store, win_k2_codex), 0, "Windows K2 Codex shadow checkpoint is reset");
    assert_eq!(has_cp(&store, win_k2_ag), 0, "Windows K2 Antigravity checkpoint is reset");
    let regular_codex_client: String = store
        .conn()
        .query_row("SELECT client FROM usage_event WHERE session_id = '0199aaaa-bbbb-7ccc-8ddd-eeeeffff0021'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(regular_codex_client, "k2-code", "SQL migration normalized 'K2 Code' directly");

    run(&mut store, &env);
    assert_eq!(store.event_count().unwrap(), 5, "no duplicates");
    let client_of = |store: &Store, key: &str| -> Option<String> { store.conn().query_row("SELECT client FROM usage_event WHERE key = ?1", [key], |r| r.get(0)).unwrap() };
    assert_eq!(client_of(&store, "cc:msg_reg").as_deref(), Some("cli"));
    assert_eq!(client_of(&store, "cc:msg_sdk").as_deref(), Some("k2-code"));
    assert_eq!(client_of(&store, "cc:msg_t3").as_deref(), Some("k2-code"));
    let shadow_client: String = store
        .conn()
        .query_row("SELECT client FROM usage_event WHERE session_id = '0199aaaa-bbbb-7ccc-8ddd-eeeeffff0022'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(shadow_client, "k2-code");

    // Merging an older backup with 'sdk-ts' / 'K2 Code' does not downgrade 'k2-code', and normalizes new rows.
    let backup = dir.path().join("old-backup.db");
    store.backup_to(&backup).unwrap();
    {
        let conn = rusqlite::Connection::open(&backup).unwrap();
        conn.execute_batch(
            "UPDATE usage_event SET client = 'sdk-ts' WHERE key = 'cc:msg_sdk';
             INSERT INTO usage_event(key, ts_ms, tool, client, model, session_id, input, output, accuracy, source)
             VALUES('cx:old:t1', 1797674400000, 'codex', 'T3 Code', 'gpt-5.4', 'old-s', 50, 5, 'exact', 'codex_rollout');",
        )
        .unwrap();
    }
    store.merge_from(&backup).unwrap();
    assert_eq!(client_of(&store, "cc:msg_sdk").as_deref(), Some("k2-code"), "backup does not downgrade k2-code");
    assert_eq!(client_of(&store, "cx:old:t1").as_deref(), Some("t3-code"), "imported 'T3 Code' is normalized");
}

#[test]
fn ingest_records_written_counts_turns_limit_stops_and_carried_sessions() {
    use std::io::Write;
    use tracker_core::discovery::{file_identity, DiscoveredFile, SourceId};
    use tracker_core::ingest::ingest_file;
    use tracker_core::sources::ParserKind;

    let dir = tempfile::tempdir().unwrap();
    let id = "0199aaaa-bbbb-7ccc-8ddd-eeeeffff0099";
    let path = dir.path().join(format!("rollout-2026-11-09T09-50-00-{id}.jsonl"));
    let append = |line: &str| {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).unwrap();
        writeln!(f, "{line}").unwrap();
    };
    let discover = || DiscoveredFile {
        file_id: file_identity(&path),
        path: path.clone(),
        parser: ParserKind::CodexRollout,
        source: SourceId::Codex,
    };

    let mut store = Store::open_in_memory().unwrap();

    // 1. Forked session_meta writes only `carried` (no usage events).
    append(&format!(
        r#"{{"timestamp":"2026-11-09T09:50:00.000Z","type":"session_meta","payload":{{"id":"{id}","cwd":"/work/app","forked_from_id":"0199aaaa-bbbb-7ccc-8ddd-eeeeffff0001"}}}}"#
    ));
    let r1 = ingest_file(&mut store, &discover()).unwrap().unwrap();
    assert_eq!(r1.records, 1, "carried session marker increments read.records");
    assert!(store.carried_sessions().unwrap().contains(&("codex".into(), id.into())));

    // 2. task_started writes only `turns` (no usage events).
    append(r#"{"timestamp":"2026-11-09T09:51:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-1","started_at":1794217860}}"#);
    let r2 = ingest_file(&mut store, &discover()).unwrap().unwrap();
    assert_eq!(r2.records, 1, "turn record increments read.records");

    // 3. Emit a full rate_limits reading so the rollout knows which window was full.
    append(r#"{"timestamp":"2026-11-09T09:52:00.000Z","type":"turn_context","payload":{"model":"gpt-5.5"}}"#);
    append(r#"{"timestamp":"2026-11-09T09:52:30.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"output_tokens":10},"last_token_usage":{"input_tokens":100,"output_tokens":10}},"rate_limits":{"limit_id":"codex","primary":{"used_percent":100.0,"window_minutes":300,"resets_at":1794228269}}}}"#);
    let r3 = ingest_file(&mut store, &discover()).unwrap().unwrap();
    assert!(r3.records >= 2);

    // 4. turn_aborted with usage_limit_exceeded writes only `stops` (no usage events).
    append(r#"{"timestamp":"2026-11-09T09:53:16.655Z","type":"event_msg","payload":{"type":"turn_aborted","error":{"codex_error_info":"usage_limit_exceeded"}}}"#);
    let r4 = ingest_file(&mut store, &discover()).unwrap().unwrap();
    assert_eq!(r4.records, 1, "limit stop increments read.records");
    assert_eq!(store.limit_stops(id, 0, i64::MAX).unwrap().len(), 1);
}

#[test]
fn pruned_project_ids_are_never_reused_by_new_projects_or_backup_merge() {
    use tracker_core::model::{Accuracy, Tokens, Tool, UsageEvent};

    let ev = |key: &str, path: &str| UsageEvent {
        key: key.into(),
        ts_ms: 1_794_217_860_000,
        tool: Tool::ClaudeCode,
        client: Some("cli".into()),
        model: "claude-sonnet-4-5".into(),
        project_path: Some(path.into()),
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
        creator: None,
        turn: None,
        effort: None,
    };

    let mut store = Store::open_in_memory().unwrap();
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[ev("e1", "/work/alpha"), ev("e2", "/work/beta")]).unwrap();
        tx.commit().unwrap();
    }
    let id_of = |s: &Store, path: &str| -> i64 { s.conn().query_row("SELECT id FROM project WHERE path = ?1", [path], |r| r.get(0)).unwrap() };
    let id_a = id_of(&store, "/work/alpha");
    let id_b = id_of(&store, "/work/beta");
    assert_eq!((id_a, id_b), (1, 2));

    // Delete beta's events and prune the empty project (highest id = 2).
    store.conn().execute("DELETE FROM usage_event WHERE key = 'e2'", []).unwrap();
    store.prune_projects().unwrap();

    // Inserting a new unrelated project must NOT reuse id 2 (which may still be referenced by a budget or marker).
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[ev("e3", "/work/gamma")]).unwrap();
        tx.commit().unwrap();
    }
    let id_c = id_of(&store, "/work/gamma");
    assert_eq!(id_c, 3, "new project skips pruned id 2");

    // Merging a backup with another unseen project after pruning gamma must also respect the high-water mark.
    store.conn().execute("DELETE FROM usage_event WHERE key = 'e3'", []).unwrap();
    store.prune_projects().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("backup.db");
    {
        let mut src = Store::open(&backup).unwrap();
        let mut tx = src.transaction().unwrap();
        tx.upsert_events(&[ev("e4", "/work/delta")]).unwrap();
        tx.commit().unwrap();
    }
    store.merge_from(&backup).unwrap();
    let id_d = id_of(&store, "/work/delta");
    assert_eq!(id_d, 4, "merged project skips pruned id 3 too");

    // Wiping all data resets the high-water mark cleanly.
    store.wipe_data_and(|_| Ok(())).unwrap();
    {
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[ev("e5", "/work/fresh")]).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(id_of(&store, "/work/fresh"), 1);
}

fn efforts(store: &Store) -> Vec<(String, Option<String>)> {
    let mut st = store.conn().prepare("SELECT key, effort FROM usage_event ORDER BY ts_ms, key").unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

fn cx_turn_at(ts: &str, effort: Option<&str>) -> String {
    let effort = effort.map(|e| format!(r#","effort":"{e}""#)).unwrap_or_default();
    format!(r#"{{"timestamp":"{ts}","type":"turn_context","payload":{{"model":"gpt-5.6-sol"{effort}}}}}"#)
}

#[test]
fn a_claude_request_keeps_the_effort_its_line_names_and_its_advisor_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let project = home.join(".claude/projects/C--Work-Effort");
    fs::create_dir_all(&project).unwrap();
    let line = |ts: &str, id: &str, effort: &str, iterations: &str| {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-01T10:0{ts}.000Z","sessionId":"s","cwd":"C:\\Work\\Effort"{effort},"message":{{"id":"{id}","model":"claude-opus-5-6","usage":{{"input_tokens":10,"output_tokens":5{iterations}}}}}}}"#
        )
    };
    let advisor = r#","iterations":[{"type":"message","input_tokens":10,"output_tokens":5},{"type":"advisor_message","model":"claude-fable-5-2","input_tokens":7,"output_tokens":3}]"#;
    let lines = [
        line("0:00", "m1", r#","effort":"max","perTurnEffort":"max""#, ""),
        line("0:01", "m1", r#","effort":"max","perTurnEffort":"max""#, ""),
        line("1:00", "m2", r#","effort":" XHigh ""#, advisor),
        line("2:00", "m3", r#","effort":null"#, ""),
        line("3:00", "m4", "", ""),
        line("4:00", "m5", r#","effort":"""#, ""),
    ];
    fs::write(project.join("s.jsonl"), lines.join("\n") + "\n").unwrap();
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &Env { home: Some(home), ..Default::default() });
    let some = |s: &str| Some(s.to_owned());
    assert_eq!(
        efforts(&store),
        [
            ("cc:m1".to_owned(), some("max")),
            ("cc:m2".to_owned(), some("xhigh")),
            ("cc:m2:claude-fable-5-2".to_owned(), None),
            ("cc:m3".to_owned(), None),
            ("cc:m4".to_owned(), None),
            ("cc:m5".to_owned(), None),
        ]
    );
}

#[test]
fn a_codex_request_has_the_effort_of_its_turn() {
    let h = codex_home();
    write_rollout(
        &h,
        P,
        &[
            cx_meta("2026-09-10T10:00:00.000Z", P, ""),
            // before the first turn context, the settings say it
            cx_tier("2026-09-10T10:00:01.000Z", P, "default"),
            cx_tokens("2026-09-10T10:01:00.000Z", (1_000, 0, 10), (1_000, 0, 10), false),
            cx_turn_at("2026-09-10T10:02:00.000Z", Some("max")),
            cx_tokens("2026-09-10T10:03:00.000Z", (2_000, 0, 20), (1_000, 0, 10), false),
            // a turn that names none does not keep the one before it
            cx_turn_at("2026-09-10T10:04:00.000Z", None),
            cx_tokens("2026-09-10T10:05:00.000Z", (3_000, 0, 30), (1_000, 0, 10), false),
        ],
    );
    let mut store = Store::open_in_memory().unwrap();
    run(&mut store, &h.env);
    let got: Vec<_> = efforts(&store).into_iter().map(|(_, e)| e).collect();
    assert_eq!(got, [Some("high".to_owned()), Some("max".to_owned()), None]);
}

#[test]
fn a_codex_fork_keeps_the_effort_of_the_requests_it_copied() {
    let log = |ts: [&str; 3], id: &str, extra: &str| vec![cx_meta(ts[0], id, extra), cx_turn_at(ts[1], Some("low")), cx_tokens(ts[2], (1_000, 0, 10), (1_000, 0, 10), false)];
    let parent = log(["2026-09-10T10:00:00.000Z", "2026-09-10T10:00:01.000Z", "2026-09-10T10:01:00.000Z"], P, "");
    let mut fork = vec![cx_meta("2026-09-10T11:00:00.000Z", F, &format!(r#","forked_from_id":"{P}""#))];
    fork.extend(log(["2026-09-10T11:00:00.001Z", "2026-09-10T11:00:00.002Z", "2026-09-10T11:00:00.003Z"], P, ""));
    fork.push(cx_settings("2026-09-10T11:05:00.000Z", F));
    fork.push(cx_turn_at("2026-09-10T11:05:01.000Z", Some("max")));
    fork.push(cx_tokens("2026-09-10T11:06:00.000Z", (2_000, 0, 20), (1_000, 0, 10), false));
    for parent_first in [true, false] {
        let h = codex_home();
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = if parent_first { ((P, &parent), (F, &fork)) } else { ((F, &fork), (P, &parent)) };
        for (id, lines) in [a, b] {
            write_rollout(&h, id, lines);
            run(&mut store, &h.env);
        }
        let got: Vec<_> = efforts(&store).into_iter().map(|(_, e)| e).collect();
        assert_eq!(got, [Some("low".to_owned()), Some("max".to_owned())], "parent read first: {parent_first}");
    }
}

#[test]
fn requests_read_before_efforts_were_kept_learn_them_and_a_backup_brings_them() {
    let h = codex_home();
    let log = [
        cx_meta("2026-09-10T10:00:00.000Z", P, ""),
        cx_turn_at("2026-09-10T10:00:01.000Z", Some("max")),
        cx_tokens("2026-09-10T10:01:00.000Z", (1_000, 0, 10), (1_000, 0, 10), false),
    ];
    write_rollout(&h, P, &log);
    let dir = tempfile::tempdir().unwrap();
    let (path, old) = (dir.path().join("archive.db"), dir.path().join("old.db"));
    {
        let mut store = Store::open(&path).unwrap();
        run(&mut store, &h.env);
        store.conn().execute_batch("ALTER TABLE usage_event DROP COLUMN effort; PRAGMA user_version = 23; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    }
    fs::copy(&path, &old).unwrap();
    // the log that is gone leaves its request without one
    let mut from_old = Store::open_in_memory().unwrap();
    from_old.merge_from(&old).unwrap();
    assert_eq!(efforts(&from_old).into_iter().map(|(_, e)| e).collect::<Vec<_>>(), [None]);
    {
        let mut store = Store::open(&path).unwrap();
        assert_eq!(efforts(&store)[0].1, None);
        run(&mut store, &h.env);
        assert_eq!(efforts(&store)[0].1.as_deref(), Some("max"));
        store.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    }
    from_old.merge_from(&path).unwrap();
    assert_eq!(efforts(&from_old).into_iter().map(|(_, e)| e).collect::<Vec<_>>(), [Some("max".to_owned())]);
}

#[test]
fn a_codex_request_logged_after_the_last_read_still_has_its_turns_effort() {
    let h = codex_home();
    let mut log = vec![
        cx_meta("2026-09-10T10:00:00.000Z", P, ""),
        cx_turn_at("2026-09-10T10:00:01.000Z", Some("max")),
        cx_tokens("2026-09-10T10:01:00.000Z", (1_000, 0, 10), (1_000, 0, 10), false),
    ];
    let mut store = Store::open_in_memory().unwrap();
    write_rollout(&h, P, &log);
    run(&mut store, &h.env);
    log.push(cx_tokens("2026-09-10T10:02:00.000Z", (2_000, 0, 20), (1_000, 0, 10), false));
    write_rollout(&h, P, &log);
    run(&mut store, &h.env);
    assert_eq!(efforts(&store).into_iter().map(|(_, e)| e).collect::<Vec<_>>(), [Some("max".to_owned()), Some("max".to_owned())]);
}

#[test]
fn an_effort_once_known_is_kept_when_a_copy_names_another_or_none() {
    let log = |effort| [cx_meta("2026-09-10T10:00:00.000Z", P, ""), cx_turn_at("2026-09-10T10:00:01.000Z", effort), cx_tokens("2026-09-10T10:01:00.000Z", (1_000, 0, 10), (1_000, 0, 10), false)];
    let h = codex_home();
    let mut store = Store::open_in_memory().unwrap();
    for (effort, want) in [(None, None), (Some("max"), Some("max")), (Some("low"), Some("max")), (None, Some("max"))] {
        write_rollout(&h, P, &log(effort));
        store.conn().execute_batch("DELETE FROM file_checkpoint;").unwrap();
        run(&mut store, &h.env);
        assert_eq!(efforts(&store).into_iter().map(|(_, e)| e).collect::<Vec<_>>(), [want.map(str::to_owned)], "after a copy with {effort:?}");
    }
}

#[test]
fn a_backups_effort_is_cleaned_like_the_logs_own() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("damaged.db");
    let values = ["'max'", "' MAX '", "''", "'   '", "x'6d6178'", "NULL", "printf('%.*c', 33, 'x')"];
    {
        let old = Store::open(&backup).unwrap();
        for (i, v) in values.iter().enumerate() {
            old.conn()
                .execute_batch(&format!(
                    "INSERT INTO usage_event(key, ts_ms, tool, model, input, cache_read, cache_write, cache_write_1h, output, reasoning, request_input, web_search, accuracy, source, effort)
                     VALUES('cc:{i}', {i}, 'claude_code', 'claude-opus-5-6', 10, 0, 0, 0, 1, 0, 10, 0, 'exact', 'claude_code_jsonl', {v});"
                ))
                .unwrap();
        }
    }
    let mut store = Store::open_in_memory().unwrap();
    store.merge_from(&backup).unwrap();
    let max = || Some("max".to_owned());
    assert_eq!(efforts(&store).into_iter().map(|(_, e)| e).collect::<Vec<_>>(), [max(), max(), None, None, None, None, None]);
}
