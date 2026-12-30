mod common;

use common::*;
use std::fs;
use std::path::{Path, PathBuf};
use tracker_core::discovery::{detect, enumerate_files, Env, ExtraPaths, SourceId};
use tracker_core::pricing::{CostInput, PriceBook};
use tracker_core::rusqlite::{params, Connection};
use tracker_core::store::Store;

fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn int(field: u64, v: u64) -> Vec<u8> {
    let mut o = Vec::new();
    varint(field << 3, &mut o);
    varint(v, &mut o);
    o
}

fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    varint(field << 3 | 2, &mut o);
    varint(b.len() as u64, &mut o);
    o.extend_from_slice(b);
    o
}

fn s(field: u64, v: &str) -> Vec<u8> {
    bytes(field, v.as_bytes())
}

fn m(field: u64, parts: &[Vec<u8>]) -> Vec<u8> {
    bytes(field, &parts.concat())
}

fn ts(field: u64, secs: u64) -> Vec<u8> {
    m(field, &[int(1, secs), int(2, 250_000_000)])
}

/// `(input, output, cache_read, thinking, response)`; zero fields are left out like Antigravity does.
fn usage(field: u64, u: (u64, u64, u64, u64, u64)) -> Vec<u8> {
    let mut p = vec![int(1, 1318)];
    for (f, v) in [(2, u.0), (3, u.1), (5, u.2), (9, u.3), (10, u.4)] {
        if v > 0 {
            p.push(int(f, v));
        }
    }
    p.push(int(6, 24));
    m(field, &p)
}

fn kv(k: &str, v: &str) -> Vec<u8> {
    m(20, &[s(1, k), s(2, v)])
}

fn generation(model: &str, total: (u64, u64, u64, u64, u64), calls: &[(u64, u64, u64, u64, u64)], last_step: i64) -> Vec<u8> {
    let mut inner = vec![int(3, 1318), usage(4, total)];
    for c in calls {
        inner.push(m(17, &[usage(2, *c)]));
    }
    inner.push(s(19, model));
    inner.push(kv("model_enum", "MODEL_PLACEHOLDER_M318"));
    inner.push(kv("last_step_index", &last_step.to_string()));
    m(1, &inner)
}

fn step_meta(secs: u64, call: Option<(&str, &str)>) -> Vec<u8> {
    let mut p = vec![ts(1, secs), int(3, 2)];
    if let Some((id, name)) = call {
        p.push(m(4, &[s(1, id), s(2, name), s(9, name)]));
    }
    p.concat()
}

const T0: u64 = 1_791_192_252; // 2026-10-05T09:24:12Z

fn workspace(uri: &str, branch: &str) -> Vec<u8> {
    [m(1, &[s(1, uri), s(2, uri), s(4, branch)]), ts(2, T0 - 60), s(7, uri)].concat()
}

/// A conversation database with the real schema, left open so new rows stay in the WAL.
fn conversation(dir: &Path, id: &str, ws: &[u8]) -> Connection {
    fs::create_dir_all(dir.join("conversations")).unwrap();
    let c = Connection::open(dir.join("conversations").join(format!("{id}.db"))).unwrap();
    c.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE `trajectory_meta` (`trajectory_id` text,`cascade_id` text,`trajectory_type` integer,`source` integer,PRIMARY KEY (`trajectory_id`));
         CREATE TABLE `steps` (`idx` integer,`step_type` integer NOT NULL DEFAULT 0,`status` integer NOT NULL DEFAULT 0,`has_subtrajectory` numeric NOT NULL DEFAULT false,`metadata` blob,`error_details` blob,`permissions` blob,`task_details` blob,`render_info` blob,`step_payload` blob,`step_format` integer NOT NULL DEFAULT 0,PRIMARY KEY (`idx`));
         CREATE TABLE `gen_metadata` (`idx` integer,`data` blob,`size` integer NOT NULL DEFAULT 0,PRIMARY KEY (`idx`));
         CREATE TABLE `trajectory_metadata_blob` (`id` text DEFAULT \"main\",`data` blob,PRIMARY KEY (`id`));",
    )
    .unwrap();
    c.execute("INSERT INTO trajectory_metadata_blob (id, data) VALUES ('main', ?1)", [ws]).unwrap();
    c
}

fn add_step(c: &Connection, idx: i64, step_type: i64, status: i64, meta: Vec<u8>, error: Option<&[u8]>) {
    c.execute(
        "INSERT INTO steps (idx, step_type, status, metadata, error_details) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![idx, step_type, status, meta, error],
    )
    .unwrap();
}

fn add_gen(c: &Connection, idx: i64, data: Vec<u8>) {
    c.execute("INSERT INTO gen_metadata (idx, data, size) VALUES (?1, ?2, ?3)", params![idx, data, 0]).unwrap();
}

struct Gemini {
    _dir: tempfile::TempDir,
    env: Env,
    gemini: PathBuf,
    /// Open connections: Antigravity is "running", so recent rows are still in the WALs.
    conns: Vec<Connection>,
}

const APP_ID: &str = "f607803a-0e2c-4833-a5c4-b4ed8cb94227";
const IDE_ID: &str = "31c31050-3302-4d51-b363-c7ca17ac4243";
const CLI_ID: &str = "0a1b2c3d-0000-4000-8000-000000000001";
const SUB_ID: &str = "0a1b2c3d-0000-4000-8000-000000000002";

fn gemini() -> Gemini {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Users").join("Başka Kullanıcı");
    let gemini = home.join(".gemini");

    // Antigravity 2.0: a Gemini conversation on Windows with a retried generation and three tool calls
    let app = conversation(&gemini.join("antigravity"), APP_ID, &workspace("file:///c%3A/Users/Ba%C5%9Fka/Desktop/app", "main"));
    add_step(&app, 0, 14, 3, step_meta(T0, None), None);
    add_step(&app, 1, 15, 3, step_meta(T0 + 5, None), None);
    add_step(&app, 2, 8, 3, step_meta(T0 + 6, Some(("toolu_1", "view_file"))), None);
    add_step(&app, 3, 21, 7, step_meta(T0 + 7, Some(("toolu_2", "run_command"))), Some(b"\x0a\x04fail"));
    add_step(&app, 4, 15, 3, step_meta(T0 + 20, None), None);
    add_step(&app, 5, 85, 2, step_meta(T0 + 21, Some(("toolu_3", "ask_question"))), None);
    add_gen(&app, 0, generation("gemini-3.8-flash-n", (12_463, 267, 0, 200, 67), &[], 0));
    add_gen(&app, 1, generation("gemini-3.8-flash-n", (5_000, 300, 30_000, 100, 200), &[(2_000, 100, 20_000, 40, 60), (3_000, 200, 10_000, 60, 140)], 3));
    // failed before the model answered: no usage
    add_gen(&app, 2, m(1, &[int(3, 1318), s(19, "gemini-3.8-flash-n"), kv("last_step_index", "5")]));

    // IDE: a Claude model on macOS; output reported only as thinking + response
    let ide = conversation(&gemini.join("antigravity-ide"), IDE_ID, &workspace("file:///Users/u/My%20App/", "feature/x"));
    add_step(&ide, 0, 14, 3, step_meta(T0 + 100, None), None);
    add_step(&ide, 1, 15, 3, step_meta(T0 + 104, None), None);
    add_gen(&ide, 0, generation("claude-opus-4-6-thinking", (1_532, 0, 18_164, 300, 118), &[], 0));

    // CLI: a conversation and a subagent it started
    let cli_dir = gemini.join("antigravity-cli");
    let cli = conversation(&cli_dir, CLI_ID, &workspace("file:///home/u/proj", ""));
    add_step(&cli, 0, 14, 3, step_meta(T0 + 200, None), None);
    add_step(&cli, 1, 15, 3, step_meta(T0 + 201, None), None);
    add_gen(&cli, 0, generation("gemini-3.6-flash", (1_000, 50, 0, 0, 50), &[], 0));
    let sub = conversation(&cli_dir, SUB_ID, &workspace("file:///home/u/proj", ""));
    add_step(&sub, 0, 14, 3, step_meta(T0 + 210, None), None);
    add_step(&sub, 1, 15, 3, step_meta(T0 + 211, None), None);
    add_gen(&sub, 0, generation("gemini-3.6-flash", (400, 20, 0, 0, 20), &[], 0));
    let summaries = Connection::open(cli_dir.join("conversation_summaries.db")).unwrap();
    summaries
        .execute_batch(&format!(
            "CREATE TABLE `conversation_summaries` (`conversation_id` text,`parent_conversation_id` text NOT NULL DEFAULT \"\",`agent_name` text NOT NULL DEFAULT \"\",PRIMARY KEY (`conversation_id`));
             INSERT INTO conversation_summaries VALUES ('{CLI_ID}', '', ''), ('{SUB_ID}', '{CLI_ID}', 'research');"
        ))
        .unwrap();
    drop(summaries);

    // a browser profile is not a data folder
    fs::create_dir_all(gemini.join("antigravity-browser-profile").join("Default")).unwrap();

    let env = Env { home: Some(home), ..Default::default() };
    Gemini { _dir: dir, env, gemini, conns: vec![app, ide, cli, sub] }
}

fn antigravity_only() -> std::collections::HashSet<SourceId> {
    [SourceId::Antigravity].into_iter().collect()
}

fn run_ag(store: &mut Store, env: &Env) -> tracker_core::ingest::IngestReport {
    use_test_round();
    let files = enumerate_files(env, &ExtraPaths::default(), &antigravity_only());
    tracker_core::ingest::ingest(store, &files, |_| {})
}

#[derive(Debug)]
struct Ev {
    key: String,
    ts_ms: i64,
    client: String,
    model: String,
    path: Option<String>,
    session: String,
    input: i64,
    cache_read: i64,
    cache_write: i64,
    output: i64,
    reasoning: i64,
    request_input: i64,
    branch: Option<String>,
    agent: Option<String>,
    thread: Option<String>,
}

fn rows(store: &Store) -> Vec<Ev> {
    let mut q = store
        .conn()
        .prepare(
            "SELECT e.key, e.ts_ms, e.client, e.model, p.display_path, e.session_id, e.input, e.cache_read, e.cache_write, e.output,
                    e.reasoning, e.request_input, e.branch, e.agent, e.thread_id
             FROM usage_event e LEFT JOIN project p ON p.id = e.project_id WHERE e.tool = 'antigravity' ORDER BY e.ts_ms",
        )
        .unwrap();
    q.query_map([], |r| {
        Ok(Ev {
            key: r.get(0)?,
            ts_ms: r.get(1)?,
            client: r.get(2)?,
            model: r.get(3)?,
            path: r.get(4)?,
            session: r.get(5)?,
            input: r.get(6)?,
            cache_read: r.get(7)?,
            cache_write: r.get(8)?,
            output: r.get(9)?,
            reasoning: r.get(10)?,
            request_input: r.get(11)?,
            branch: r.get(12)?,
            agent: r.get(13)?,
            thread: r.get(14)?,
        })
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

#[test]
fn reads_the_app_ide_and_cli_with_exact_tokens() {
    let g = gemini();
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.errors, vec![]);
    assert_eq!(rep.files_seen, 5, "four conversations and the CLI's summary");
    let r = rows(&store);
    assert_eq!(r.len(), 5, "{r:#?}");
    let ms = |secs: u64| (secs * 1000 + 250) as i64;

    let e = &r[0];
    assert_eq!(e.key, format!("ag:{APP_ID}:0"));
    assert_eq!(e.ts_ms, ms(T0 + 5), "a generation is dated by the step it wrote");
    assert_eq!((e.client.as_str(), e.model.as_str()), ("antigravity", "gemini-3.8-flash-n"));
    assert_eq!(e.path.as_deref(), Some(r"c:\Users\Başka\Desktop\app"));
    assert_eq!(e.session, APP_ID);
    assert_eq!((e.input, e.cache_read, e.cache_write, e.output, e.reasoning, e.request_input), (12_463, 0, 0, 267, 200, 12_463));
    assert_eq!((e.branch.as_deref(), &e.agent, &e.thread), (Some("main"), &None, &None));

    let e = &r[1];
    assert_eq!(e.ts_ms, ms(T0 + 20));
    assert_eq!((e.input, e.cache_read, e.output, e.reasoning), (5_000, 30_000, 300, 100), "a retried generation counts every call");
    assert_eq!(e.request_input, 22_000, "the long-context tier follows the largest single request");

    let e = &r[2];
    assert_eq!((e.client.as_str(), e.model.as_str()), ("antigravity_ide", "claude-opus-4-6-thinking"));
    assert_eq!(e.path.as_deref(), Some("/Users/u/My App"));
    assert_eq!((e.input, e.cache_read, e.output, e.reasoning), (1_532, 18_164, 418, 300), "output falls back to thinking + response");
    assert_eq!(e.branch.as_deref(), Some("feature/x"));

    let e = &r[3];
    assert_eq!((e.client.as_str(), e.path.as_deref(), e.session.as_str()), ("antigravity_cli", Some("/home/u/proj"), CLI_ID));
    assert_eq!((&e.branch, &e.agent, &e.thread), (&None, &None, &None));

    let e = &r[4];
    assert_eq!(e.input, 400);
    assert_eq!(e.session, CLI_ID, "a subagent counts toward the conversation that started it");
    assert_eq!((e.agent.as_deref(), e.thread.as_deref()), (Some("research"), Some(SUB_ID)));
    drop(g.conns);
}

#[test]
fn a_row_of_another_type_skips_only_itself() {
    let g = gemini();
    g.conns[0].execute("INSERT INTO gen_metadata (idx, data, size) VALUES (99, 'not a blob', 0)", []).unwrap();
    g.conns[0].execute("INSERT INTO steps (idx, status, metadata) VALUES (98, 3, 'not a blob')", []).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.errors, vec![]);
    assert_eq!(rows(&store).len(), 5, "the conversation's other generations are still read");
}

#[test]
fn tool_calls_keep_names_and_outcomes_only() {
    let g = gemini();
    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &g.env);
    let mut q = store
        .conn()
        .prepare("SELECT key, name, failed FROM tool_call WHERE tool = 'antigravity' ORDER BY ts_ms")
        .unwrap();
    let calls: Vec<(String, String, Option<bool>)> =
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(
        calls,
        vec![
            (format!("agt:{APP_ID}:toolu_1"), "view_file".into(), Some(false)),
            (format!("agt:{APP_ID}:toolu_2"), "run_command".into(), Some(true)),
            (format!("agt:{APP_ID}:toolu_3"), "ask_question".into(), None),
        ]
    );
}

#[test]
fn rows_still_in_the_wal_are_read_once_and_new_ones_are_picked_up() {
    let g = gemini();
    let app_db = g.gemini.join("antigravity").join("conversations").join(format!("{APP_ID}.db"));
    let mut wal = app_db.clone().into_os_string();
    wal.push("-wal");
    assert!(fs::metadata(&wal).unwrap().len() > 0, "the fixture keeps its rows in the WAL");

    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &g.env);
    assert_eq!(rows(&store).len(), 5);
    let again = run_ag(&mut store, &g.env);
    assert_eq!((again.files_read, again.records_written), (0, 0), "unchanged databases are skipped");

    add_step(&g.conns[0], 6, 15, 3, step_meta(T0 + 40, None), None);
    add_gen(&g.conns[0], 3, generation("gemini-3.8-flash-n", (700, 70, 0, 0, 70), &[], 5));
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.files_read, 1, "only the database that changed is read");
    let r = rows(&store);
    assert_eq!(r.len(), 6);
    assert_eq!(r.iter().map(|x| x.input).sum::<i64>(), 12_463 + 5_000 + 1_532 + 1_000 + 400 + 700);

    // a checkpoint moves the rows into the database file without changing them
    g.conns[0].execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    run_ag(&mut store, &g.env);
    assert_eq!(rows(&store).len(), 6);
}

#[test]
fn the_live_database_is_left_untouched() {
    let g = gemini();
    let dir = g.gemini.join("antigravity").join("conversations");
    let listing = |d: &Path| {
        let mut v: Vec<(String, u64)> =
            fs::read_dir(d).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().unwrap().len())).collect();
        v.sort();
        v
    };
    let before = listing(&dir);
    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &g.env);
    assert_eq!(listing(&dir), before);
}

#[test]
fn detection_finds_each_surface_and_ignores_the_browser_profile() {
    let g = gemini();
    let st = detect(&g.env, &ExtraPaths::default());
    let ag = st.iter().find(|s| s.id == SourceId::Antigravity).unwrap();
    assert!(ag.found && ag.supported);
    assert_eq!(ag.file_count, 4);
    let names: Vec<String> = ag.roots.iter().map(|r| r.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["antigravity", "antigravity-ide", "antigravity-cli"]);

    // a CLI that is set up but has no conversations yet still counts as installed
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".gemini").join("antigravity-cli")).unwrap();
    fs::write(dir.path().join(".gemini").join("antigravity-cli").join("settings.json"), "{}").unwrap();
    let env = Env { home: Some(dir.path().to_owned()), ..Default::default() };
    let ag = detect(&env, &ExtraPaths::default()).into_iter().find(|s| s.id == SourceId::Antigravity).unwrap();
    assert!(ag.found && ag.file_count == 0);

    let none = Env { home: Some(tempfile::tempdir().unwrap().path().to_owned()), ..Default::default() };
    let ag = detect(&none, &ExtraPaths::default()).into_iter().find(|s| s.id == SourceId::Antigravity).unwrap();
    assert!(!ag.found);
}

#[test]
fn a_custom_data_folder_is_scanned() {
    let g = gemini();
    let other = g._dir.path().join("elsewhere").join("agy-data");
    let c = conversation(&other, "11111111-0000-4000-8000-000000000000", &workspace("file:///srv/x", ""));
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_step(&c, 1, 15, 3, step_meta(T0 + 1, None), None);
    add_gen(&c, 0, generation("gemini-3.6-flash", (10, 1, 0, 0, 1), &[], 0));
    let env = Env { antigravity_data_dir: Some(other.to_string_lossy().into_owned()), ..g.env.clone() };
    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &env);
    let r = rows(&store);
    assert_eq!(r.len(), 6);
    assert!(r.iter().any(|x| x.client == "agy_data" && x.path.as_deref() == Some("/srv/x")));
}

/// A conversation with one generation of `input` uncached tokens.
fn one_generation(dir: &Path, id: &str, uri: &str, secs: u64, input: u64) -> Connection {
    let c = conversation(dir, id, &workspace(uri, ""));
    add_step(&c, 0, 14, 3, step_meta(secs, None), None);
    add_step(&c, 1, 15, 3, step_meta(secs + 1, None), None);
    add_gen(&c, 0, generation("gemini-3.6-flash", (input, 1, 0, 0, 1), &[], 0));
    c
}

#[test]
fn reads_antigravity_that_t3_code_and_other_acp_hosts_run() {
    const T3_ID: &str = "0a1b2c3d-0000-4000-8000-0000000000a1";
    const TEXT_ID: &str = "0a1b2c3d-0000-4000-8000-0000000000a2";
    const ACP_ID: &str = "0a1b2c3d-0000-4000-8000-0000000000a3";
    const MOVED_ID: &str = "0a1b2c3d-0000-4000-8000-0000000000a4";
    const K2_ID: &str = "0a1b2c3d-0000-4000-8000-0000000000a5";
    const K2_DEV_ID: &str = "0a1b2c3d-0000-4000-8000-0000000000a6";
    let g = gemini();
    let home = g.env.home.clone().unwrap();
    let profile_in = |base: &Path, state: &str, key: &str| base.join(state).join("providers").join("antigravity").join(key).join("antigravity-acp");
    // T3 Code and K2 Code run agy with a home of its own for each Antigravity instance
    let profile = profile_in(&home.join(".t3"), "userdata", "9f86d081884c7d65");
    let k2_profile = profile_in(&home.join(".k2"), "userdata", "ac0a3dfd6dddb209");
    let k2_dev_profile = profile_in(&home.join(".k2"), "dev", "ac0a3dfd6dddb209");
    let t3 = one_generation(&profile, T3_ID, "file:///home/u/t3proj", T0 + 300, 700);
    let k2 = one_generation(&k2_profile, K2_ID, "file:///home/u/k2proj", T0 + 302, 800);
    let k2_dev = one_generation(&k2_dev_profile, K2_DEV_ID, "file:///home/u/k2dev", T0 + 304, 150);
    // titles and commit messages run in a throwaway folder T3 Code deletes right after
    let text = one_generation(&profile, TEXT_ID, "file:///c%3A/Users/u/AppData/Local/Temp/t3-antigravity-text-AbC123", T0 + 310, 90);
    // another editor running agy over ACP with the default home
    let acp = one_generation(&g.gemini.join("antigravity-acp"), ACP_ID, "file:///home/u/zedproj", T0 + 320, 60);

    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.errors, vec![]);
    let r = rows(&store);
    let find = |id: &str| r.iter().find(|e| e.session == id).unwrap_or_else(|| panic!("{id} was not read: {r:#?}"));
    let e = find(T3_ID);
    assert_eq!((e.client.as_str(), e.path.as_deref(), e.input), ("t3-code", Some("/home/u/t3proj"), 700));
    let e = find(K2_ID);
    assert_eq!((e.client.as_str(), e.path.as_deref(), e.input), ("k2-code", Some("/home/u/k2proj"), 800));
    let e = find(K2_DEV_ID);
    assert_eq!((e.client.as_str(), e.path.as_deref(), e.input), ("k2-code", Some("/home/u/k2dev"), 150));
    let e = find(TEXT_ID);
    assert_eq!((e.client.as_str(), e.path.as_deref(), e.input), ("t3-code", None, 90), "its tokens count, its throwaway folder is no project");
    let e = find(ACP_ID);
    assert_eq!((e.client.as_str(), e.path.as_deref()), ("antigravity_acp", Some("/home/u/zedproj")));

    let ag = detect(&g.env, &ExtraPaths::default()).into_iter().find(|s| s.id == SourceId::Antigravity).unwrap();
    assert_eq!(ag.file_count, 9);
    assert!(
        ag.roots.contains(&profile)
            && ag.roots.contains(&k2_profile)
            && ag.roots.contains(&k2_dev_profile)
            && ag.roots.contains(&g.gemini.join("antigravity-acp")),
        "{:?}",
        ag.roots
    );

    // `T3CODE_HOME` moves T3/K2 Code's home
    let custom = g._dir.path().join("t3 home");
    let moved = one_generation(&profile_in(&custom, "userdata", "abc"), MOVED_ID, "file:///home/u/other", T0 + 330, 40);
    let env = Env { t3code_home: Some(custom.to_string_lossy().into_owned()), ..g.env.clone() };
    let files = conversations(enumerate_files(&env, &ExtraPaths::default(), &antigravity_only()));
    assert!(files.iter().any(|f| f.path.starts_with(&custom)));
    assert!(
        !files.iter().any(|f| f.path.starts_with(home.join(".t3")) || f.path.starts_with(home.join(".k2"))),
        "T3CODE_HOME takes the place of ~/.t3 and ~/.k2"
    );
    drop((t3, k2, k2_dev, text, acp, moved, g.conns));
}

#[test]
fn a_conversation_deleted_after_it_was_listed_is_no_error() {
    let mut g = gemini();
    use_test_round();
    let files = enumerate_files(&g.env, &ExtraPaths::default(), &antigravity_only());
    // T3 Code deletes its title conversations seconds after writing them
    drop(g.conns.remove(0));
    let db = g.gemini.join("antigravity").join("conversations").join(format!("{APP_ID}.db"));
    for suffix in ["", "-wal", "-shm"] {
        let mut p = db.clone().into_os_string();
        p.push(suffix);
        let _ = fs::remove_file(p);
    }
    let mut store = Store::open_in_memory().unwrap();
    let rep = tracker_core::ingest::ingest(&mut store, &files, |_| {});
    assert_eq!(rep.errors, vec![]);
    assert_eq!(rows(&store).len(), 3, "the other conversations are read");
}

#[test]
fn backups_and_copies_of_a_conversation_are_not_read_again() {
    let g = gemini();
    copy_dir(&g.gemini.join("antigravity"), &g.gemini.join("antigravity-backup"));
    let copy = g._dir.path().join("elsewhere");
    copy_dir(&g.gemini.join("antigravity-ide"), &copy);
    // a copy no newer than the conversation it was made from
    written_at(&copy, std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400));
    let env = Env { antigravity_data_dir: Some(copy.to_string_lossy().into_owned()), ..g.env.clone() };
    let files = conversations(enumerate_files(&env, &ExtraPaths::default(), &antigravity_only()));
    assert_eq!(files.len(), 4);
    assert!(files.iter().all(|f| !f.path.starts_with(g.gemini.join("antigravity-backup")) && !f.path.starts_with(&copy)));
    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &env);
    let r = rows(&store);
    assert_eq!(r.len(), 5);
    assert!(r.iter().all(|x| x.client != "antigravity_backup" && x.client != "elsewhere"));
}

#[test]
fn unreadable_or_foreign_databases_do_not_stop_the_scan() {
    let g = gemini();
    let conv = g.gemini.join("antigravity").join("conversations");
    fs::write(conv.join("broken.db"), b"not a database at all, just bytes").unwrap();
    Connection::open(conv.join("other.db")).unwrap().execute_batch("CREATE TABLE t (x);").unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.errors, vec![]);
    let mut warned: Vec<&str> = rep.warnings.iter().map(|(p, _)| p.rsplit(['/', '\\']).next().unwrap()).collect();
    warned.sort();
    assert_eq!(warned, ["broken.db", "other.db"], "skipped with a warning and not re-read until they change");
    assert_eq!(run_ag(&mut store, &g.env).files_read, 0);
    assert_eq!(rows(&store).len(), 5);
}

#[test]
fn antigravity_models_are_priced_under_their_public_names() {
    let b = PriceBook::default_book();
    for (id, public) in [
        ("gemini-3.8-flash-n", "gemini-3.8-flash"),
        ("gemini-3-flash-a", "gemini-3.5-flash"),
        ("claude-opus-4-6-thinking", "claude-opus-4-6"),
        ("claude-sonnet-4-6", "claude-sonnet-4-6"),
        ("gemini-3.6-flash", "gemini-3.6-flash"),
    ] {
        assert_eq!(b.lookup(id).map(|p| p.id.as_str()), Some(public), "{id}");
    }
    let t = tracker_core::model::Tokens { input: 1_000_000, cache_read: 1_000_000, output: 1_000_000, ..Default::default() };
    let cost = |model, request_input| {
        // a day of the introductory prices, so the test does not change on 2027-01-01
        let c = b.cost(&CostInput { model, tokens: &t, request_input, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: Some(1_793_000_000_000) }).unwrap();
        (c.total() * 1e6).round() / 1e6
    };
    assert_eq!(cost("gemini-3.8-flash-n", 0), 0.75 + 0.075 + 3.75);
    assert_eq!(cost("gemini-3.1-pro-preview", 200_001), 4.0 + 0.4 + 18.0);
    let mut sample = Store::open_in_memory().unwrap();
    let g = gemini();
    run_ag(&mut sample, &g.env);
    let unpriced: Vec<String> = rows(&sample).into_iter().map(|r| r.model).filter(|m| b.lookup(m).is_none()).collect();
    assert_eq!(unpriced, Vec::<String>::new());
}

#[test]
fn the_full_machine_scan_includes_antigravity_next_to_the_other_tools() {
    let mut mc = machine();
    let g = gemini();
    let gem = mc.home.join(".gemini");
    copy_dir(&g.gemini, &gem);
    mc.env.home = Some(mc.home.clone());
    let mut store = Store::open_in_memory().unwrap();
    let rep = run(&mut store, &mc.env);
    assert_eq!(rep.errors, vec![]);
    let tools: Vec<String> = store
        .conn()
        .prepare("SELECT DISTINCT tool FROM usage_event ORDER BY tool")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(tools, ["antigravity", "claude_code", "codex"]);
}

/// Sets when every file under `dir` was last written.
fn written_at(dir: &Path, t: std::time::SystemTime) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            written_at(&e.path(), t);
        } else {
            fs::File::options().write(true).open(e.path()).unwrap().set_modified(t).unwrap();
        }
    }
}

#[test]
fn a_conversation_that_goes_on_in_another_copy_is_read_there() {
    let g = gemini();
    let moved = g._dir.path().join("moved");
    copy_dir(&g.gemini.join("antigravity-ide"), &moved);
    written_at(&g.gemini.join("antigravity-ide"), std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400));
    let env = Env { antigravity_data_dir: Some(moved.to_string_lossy().into_owned()), ..g.env.clone() };
    let files = conversations(enumerate_files(&env, &ExtraPaths::default(), &antigravity_only()));
    assert_eq!(files.len(), 4, "each conversation once");
    assert!(files.iter().any(|f| f.path.starts_with(&moved)), "the copy written last is read");
    assert!(files.iter().all(|f| !f.path.starts_with(g.gemini.join("antigravity-ide"))));
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let dst = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dst);
        } else {
            fs::copy(e.path(), dst).unwrap();
        }
    }
}

#[test]
fn an_implausible_call_count_keeps_the_generation_out_of_the_archive() {
    let g = gemini();
    let dir = g.gemini.join("antigravity");
    let id = "0a1b2c3d-0000-4000-8000-0000000000b1";
    let c = conversation(&dir, id, &workspace("file:///home/u/p", ""));
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_step(&c, 1, 15, 3, step_meta(T0 + 1, None), None);
    for i in 0..2 {
        add_gen(&c, i, generation("gemini-3.6-flash", (1, 1, 0, 0, 1), &[(u64::MAX, 0, 0, 0, 0)], 0));
    }
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.errors, vec![]);
    assert_eq!(rep.warnings.iter().filter(|(_, w)| w.starts_with("antigravity_implausible_tokens:")).count(), 2);
    assert!(rows(&store).iter().all(|r| !r.key.starts_with(&format!("ag:{id}:"))));
    let max_input: i64 = store.conn().query_row("SELECT MAX(request_input) FROM usage_event", [], |r| r.get(0)).unwrap();
    assert!((0..1_000_000_000_000).contains(&max_input));
}

#[test]
fn the_archive_refuses_an_implausible_count_from_any_source() {
    let mut store = Store::open_in_memory().unwrap();
    let ev = |key: &str, input: u64| tracker_core::model::UsageEvent {
        key: key.into(),
        ts_ms: 1_791_000_000_000,
        tool: tracker_core::model::Tool::Codex,
        client: None,
        model: "gpt-5.6-terra".into(),
        project_path: None,
        session_id: None,
        tokens: tracker_core::model::Tokens { input, ..Default::default() },
        request_input: input,
        web_search_requests: 0,
        speed: None,
        service_tier: None,
        inference_geo: None,
        request_id: None,
        accuracy: tracker_core::model::Accuracy::Exact,
        source: "test".into(),
        branch: None,
        agent: None,
        thread_id: None,
        limit_reset: None,
        creator: None,
        turn: None,
        effort: None,
    };
    let mut tx = store.transaction().unwrap();
    tx.upsert_events(&[ev("ok", 5_000), ev("bad", u64::MAX), ev("too-big", 2_000_000_000_000)]).unwrap();
    tx.commit().unwrap();
    assert_eq!(store.event_count().unwrap(), 1);
}

#[test]
fn a_summary_that_changes_alone_still_joins_the_subagent_to_its_parent() {
    let g = gemini();
    let summaries = Connection::open(g.gemini.join("antigravity-cli").join("conversation_summaries.db")).unwrap();
    summaries.execute("DELETE FROM conversation_summaries WHERE conversation_id = ?1", [SUB_ID]).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &g.env);
    let sub = |store: &Store| rows(store).into_iter().find(|e| e.key == format!("ag:{SUB_ID}:0")).unwrap();
    assert_eq!(sub(&store).thread, None);

    // no conversation is written again: only the summary names the parent
    summaries.execute("INSERT INTO conversation_summaries VALUES (?1, ?2, 'research')", [SUB_ID, CLI_ID]).unwrap();
    run_ag(&mut store, &g.env);
    let e = sub(&store);
    assert_eq!((e.session.as_str(), e.agent.as_deref(), e.thread.as_deref()), (CLI_ID, Some("research"), Some(SUB_ID)));
    drop(g.conns);
}

#[test]
fn a_summary_that_cannot_be_read_is_tried_again_not_taken_as_naming_no_one() {
    let g = gemini();
    let path = g.gemini.join("antigravity-cli").join("conversation_summaries.db");
    let good = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"not a database yet, as when the app reads it mid-write: some bytes long enough for a header").unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.errors.len(), 1, "the summary's read failed: {:?}", rep.errors);
    let sub = |store: &Store| rows(store).into_iter().find(|e| e.key == format!("ag:{SUB_ID}:0")).unwrap();
    assert_eq!(sub(&store).thread, None);

    // the same file read fine on the next pass links the subagent
    std::fs::write(&path, good).unwrap();
    let rep = run_ag(&mut store, &g.env);
    assert_eq!(rep.errors, vec![]);
    assert_eq!(sub(&store).thread.as_deref(), Some(SUB_ID));
    drop(g.conns);
}

#[test]
fn a_subagent_summarised_after_its_last_read_joins_the_conversation_that_started_it() {
    let g = gemini();
    let summaries = Connection::open(g.gemini.join("antigravity-cli").join("conversation_summaries.db")).unwrap();
    summaries.execute("DELETE FROM conversation_summaries WHERE conversation_id = ?1", [SUB_ID]).unwrap();
    add_step(&g.conns[3], 2, 8, 3, step_meta(T0 + 212, Some(("toolu_s", "read_file"))), None);
    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &g.env);
    let sub = |store: &Store| rows(store).into_iter().find(|e| e.key == format!("ag:{SUB_ID}:0")).unwrap();
    assert_eq!((sub(&store).session, sub(&store).thread), (SUB_ID.to_owned(), None), "nothing names its parent yet");

    // the summary arrives once the subagent's own database is no longer written
    summaries.execute("INSERT INTO conversation_summaries VALUES (?1, ?2, 'research')", [SUB_ID, CLI_ID]).unwrap();
    add_step(&g.conns[2], 2, 15, 3, step_meta(T0 + 230, None), None);
    add_gen(&g.conns[2], 1, generation("gemini-3.6-flash", (2_000, 60, 0, 0, 60), &[], 1));
    run_ag(&mut store, &g.env);
    let e = sub(&store);
    assert_eq!((e.session.as_str(), e.agent.as_deref(), e.thread.as_deref()), (CLI_ID, Some("research"), Some(SUB_ID)));
    let call: (String, Option<String>) = store
        .conn()
        .query_row("SELECT session_id, agent FROM tool_call WHERE key = ?1", [format!("agt:{SUB_ID}:toolu_s")], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(call, (CLI_ID.to_owned(), Some("research".to_owned())));
    let all = tracker_core::analytics::Range { from_ms: 0, to_ms: i64::MAX };
    let sessions = tracker_core::insights::sessions(&store, &PriceBook::default_book(), all, &Default::default()).unwrap();
    assert!(sessions.sessions.iter().all(|s| s.session_id != SUB_ID), "no longer a session of its own");
    drop(g.conns);
}

/// The conversation databases among the files found, without the summary read beside them.
fn conversations(files: Vec<tracker_core::discovery::DiscoveredFile>) -> Vec<tracker_core::discovery::DiscoveredFile> {
    files.into_iter().filter(|f| f.parser == tracker_core::sources::ParserKind::AntigravityDb).collect()
}

/// `usage()` with a model enum (0 leaves it out) and a request id.
fn usage_of(field: u64, model_enum: u64, u: (u64, u64, u64, u64, u64), request: Option<&str>) -> Vec<u8> {
    let mut p = Vec::new();
    if model_enum > 0 {
        p.push(int(1, model_enum));
    }
    for (f, v) in [(2, u.0), (3, u.1), (5, u.2), (9, u.3), (10, u.4)] {
        if v > 0 {
            p.push(int(f, v));
        }
    }
    p.extend(request.map(|r| s(11, r)));
    m(field, &p)
}

/// A generation of one call: `model` is the served id, `label` the name Antigravity shows.
fn generation_of(model: Option<&str>, label: Option<&str>, model_enum: u64, u: (u64, u64, u64, u64, u64), request: &str, last_step: i64) -> Vec<u8> {
    let mut inner = vec![int(3, model_enum), usage_of(4, model_enum, u, Some(request)), m(17, &[usage_of(2, model_enum, u, Some(request))])];
    inner.extend(model.map(|x| s(19, x)));
    inner.extend(label.map(|x| s(21, x)));
    inner.push(kv("last_step_index", &last_step.to_string()));
    m(1, &inner)
}

/// A step holding a model request, written twice like Antigravity does: as the step's usage and
/// as its only call, whose copy has no model enum. It ended 30 seconds after it began.
fn step_request(secs: u64, model_enum: u64, u: (u64, u64, u64, u64, u64), request: Option<&str>) -> Vec<u8> {
    [ts(1, secs), int(3, 2), ts(8, secs + 30), usage_of(9, model_enum, u, request), m(28, &[usage_of(2, 0, u, request)])].concat()
}

const NEON: u64 = 1532;

/// A home with one Antigravity conversation and nothing else.
fn one_conversation(id: &str) -> (tempfile::TempDir, Env, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let c = conversation(&dir.path().join(".gemini").join("antigravity"), id, &workspace("file:///home/u/p", ""));
    let env = Env { home: Some(dir.path().to_owned()), ..Default::default() };
    (dir, env, c)
}

fn keys(store: &Store) -> Vec<String> {
    let mut k: Vec<String> = rows(store).into_iter().map(|e| e.key).collect();
    k.sort();
    k
}

#[test]
fn a_request_kept_only_in_its_step_is_counted_once() {
    let id = "0a1b2c3d-0000-4000-8000-0000000000c1";
    let (_dir, env, c) = one_conversation(id);
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_step(&c, 1, 15, 3, step_request(T0 + 1, NEON, (1_000, 50, 4_000, 0, 50), Some("req-a")), None);
    add_gen(&c, 0, generation_of(Some("gemini-4-neon"), None, NEON, (1_000, 50, 4_000, 0, 50), "req-a", 0));
    add_step(&c, 2, 23, 3, step_request(T0 + 10, NEON, (7_000, 300, 20_000, 100, 200), Some("req-b")), None);
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &env);
    assert_eq!((rep.errors.len(), rep.warning_count), (0, 0), "{:?}", rep.warnings);
    assert_eq!(keys(&store), [format!("ag:{id}:0"), format!("ag:{id}:s2")]);
    let e = rows(&store).into_iter().find(|e| e.key.ends_with(":s2")).unwrap();
    assert_eq!(e.model, "gemini-4-neon", "named by the generation with the same model enum");
    assert_eq!((e.input, e.cache_read, e.output, e.reasoning, e.request_input), (7_000, 20_000, 300, 100, 27_000), "its call's copy is the same request");
    assert_eq!(e.ts_ms, ((T0 + 40) * 1000 + 250) as i64, "dated when the request ended");
    assert_eq!((e.client.as_str(), e.session.as_str(), e.path.as_deref()), ("antigravity", id, Some("/home/u/p")));
}

#[test]
fn a_step_that_repeats_a_generation_call_is_not_counted_again() {
    let id = "0a1b2c3d-0000-4000-8000-0000000000c2";
    let (dir, env, c) = one_conversation(id);
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    // a retried generation: its usage sums both calls and carries the last call's id
    let call = |u, r| m(17, &[usage_of(2, NEON, u, Some(r))]);
    let retried = m(
        1,
        &[
            int(3, NEON),
            usage_of(4, NEON, (3_000, 300, 0, 0, 300), Some("req-2")),
            call((1_000, 100, 0, 0, 100), "req-1"),
            call((2_000, 200, 0, 0, 200), "req-2"),
            s(19, "gemini-4-neon"),
            kv("last_step_index", "0"),
        ],
    );
    add_gen(&c, 0, retried);
    add_step(&c, 1, 15, 3, step_request(T0 + 1, NEON, (1_000, 100, 0, 0, 100), Some("req-1")), None);
    // no request id, in a conversation whose generations recorded usage
    add_step(&c, 2, 23, 3, step_request(T0 + 2, NEON, (9_000, 90, 0, 0, 90), None), None);

    // no generation recorded usage here, so a step without an id is the only record of its request
    let other = "0a1b2c3d-0000-4000-8000-0000000000c3";
    let o = conversation(&dir.path().join(".gemini").join("antigravity"), other, &workspace("file:///home/u/p", ""));
    add_step(&o, 0, 14, 3, step_meta(T0, None), None);
    add_step(&o, 1, 23, 3, [ts(1, T0 + 1), m(24, &[int(1, NEON), s(12, "gemini-4-neon")]), usage_of(9, NEON, (500, 5, 0, 0, 5), None)].concat(), None);

    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &env);
    assert_eq!((rep.errors.len(), rep.warning_count), (0, 0), "{:?}", rep.warnings);
    assert_eq!(keys(&store), [format!("ag:{id}:0"), format!("ag:{other}:s1")]);
    let r = rows(&store);
    assert_eq!(r.iter().map(|e| e.input).sum::<i64>(), 3_000 + 500);
    assert_eq!(r.iter().find(|e| e.key.starts_with(&format!("ag:{other}:"))).unwrap().model, "gemini-4-neon", "named by its own step");
}

#[test]
fn a_step_request_whose_model_is_not_known_is_skipped_with_a_warning() {
    let id = "0a1b2c3d-0000-4000-8000-0000000000c4";
    let (_dir, env, c) = one_conversation(id);
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_gen(&c, 0, generation_of(Some("gemini-4-neon"), None, NEON, (1_000, 50, 0, 0, 50), "req-a", 0));
    // one model enum served under two names: neither is taken for a step
    add_gen(&c, 1, generation_of(Some("gemini-4-argon"), None, 1600, (1_000, 50, 0, 0, 50), "req-b", 0));
    add_gen(&c, 2, generation_of(Some("gemini-4-carbon"), None, 1600, (1_000, 50, 0, 0, 50), "req-c", 0));
    add_step(&c, 1, 15, 3, step_meta(T0 + 1, None), None);
    add_step(&c, 2, 23, 3, step_request(T0 + 5, 1187, (8_000, 80, 0, 0, 80), Some("req-x")), None);
    add_step(&c, 3, 23, 3, step_request(T0 + 6, 1600, (9_000, 90, 0, 0, 90), Some("req-y")), None);
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &env);
    assert_eq!(rep.errors, vec![]);
    let mut warned: Vec<&str> = rep.warnings.iter().map(|(_, w)| w.as_str()).collect();
    warned.sort();
    assert_eq!(warned, ["antigravity_no_model:s2", "antigravity_no_model:s3"]);
    assert_eq!(keys(&store), [format!("ag:{id}:0"), format!("ag:{id}:1"), format!("ag:{id}:2")]);
}

#[test]
fn a_generation_named_only_by_its_label_is_read() {
    let id = "0a1b2c3d-0000-4000-8000-0000000000c5";
    let (_dir, env, c) = one_conversation(id);
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_step(&c, 1, 15, 3, step_meta(T0 + 1, None), None);
    let u = (1_000, 50, 0, 0, 50);
    add_gen(&c, 0, generation_of(None, Some("Gemini 4 Neon (XHigh)"), 1535, u, "req-a", 0));
    add_gen(&c, 1, generation_of(None, Some("Claude 4.6 Opus (Thinking)"), 1026, u, "req-b", 0));
    // the served id of the same model enum comes before a label
    add_gen(&c, 2, generation_of(Some("gemini-4-neon"), Some("Gemini 4 Neon (High)"), NEON, u, "req-c", 0));
    add_gen(&c, 3, generation_of(None, Some("Gemini 4 Neon (High)"), NEON, u, "req-d", 0));
    // a label that names no model
    add_gen(&c, 4, generation_of(None, Some("Auto"), 77, u, "req-e", 0));
    let mut store = Store::open_in_memory().unwrap();
    let rep = run_ag(&mut store, &env);
    assert_eq!(rep.warnings.iter().map(|(_, w)| w.as_str()).collect::<Vec<_>>(), ["antigravity_no_model:4"]);
    let mut models: Vec<(String, String)> = rows(&store).into_iter().map(|e| (e.key, e.model)).collect();
    models.sort();
    let k = |i: u32| format!("ag:{id}:{i}");
    assert_eq!(
        models,
        [
            (k(0), "gemini-4-neon-xhigh".into()),
            (k(1), "claude-opus-4-6-thinking".into()),
            (k(2), "gemini-4-neon".into()),
            (k(3), "gemini-4-neon".into()),
        ]
    );
}

#[test]
fn a_step_request_found_later_in_a_generation_leaves_the_archive() {
    let id = "0a1b2c3d-0000-4000-8000-0000000000c6";
    let (_dir, env, c) = one_conversation(id);
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_step(&c, 1, 15, 3, step_request(T0 + 1, NEON, (1_000, 50, 0, 0, 50), Some("req-a")), None);
    add_gen(&c, 0, generation_of(Some("gemini-4-neon"), None, NEON, (1_000, 50, 0, 0, 50), "req-a", 0));
    // the step is written before its generation
    add_step(&c, 2, 15, 3, step_request(T0 + 2, NEON, (2_000, 60, 0, 0, 60), Some("req-b")), None);
    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &env);
    assert_eq!(keys(&store), [format!("ag:{id}:0"), format!("ag:{id}:s2")]);

    add_gen(&c, 1, generation_of(Some("gemini-4-neon"), None, NEON, (2_000, 60, 0, 0, 60), "req-b", 1));
    let rep = run_ag(&mut store, &env);
    assert_eq!(rep.errors, vec![]);
    assert_eq!(keys(&store), [format!("ag:{id}:0"), format!("ag:{id}:1")]);
    assert_eq!(rows(&store).iter().map(|e| e.input).sum::<i64>(), 3_000);
}

#[test]
fn an_archive_from_before_this_version_reads_its_conversations_again() {
    let id = "0a1b2c3d-0000-4000-8000-0000000000c7";
    let (dir, env, c) = one_conversation(id);
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_gen(&c, 0, generation_of(Some("gemini-4-neon"), None, NEON, (1_000, 50, 0, 0, 50), "req-a", 0));
    add_step(&c, 1, 23, 3, step_request(T0 + 10, NEON, (7_000, 300, 0, 0, 300), Some("req-b")), None);
    let path = dir.path().join("archive.db");
    {
        let mut store = Store::open(&path).unwrap();
        run_ag(&mut store, &env);
        // what an older version kept: the generation alone, with the conversation marked as read
        store.conn().execute_batch(&format!("DELETE FROM usage_event WHERE key = 'ag:{id}:s1'; ALTER TABLE usage_event DROP COLUMN effort; PRAGMA user_version = 21;")).unwrap();
        assert_eq!(run_ag(&mut store, &env).files_read, 0);
    }
    let mut store = Store::open(&path).unwrap();
    run_ag(&mut store, &env);
    assert_eq!(keys(&store), [format!("ag:{id}:0"), format!("ag:{id}:s1")]);
}

#[test]
fn unnamed_subagent_defaults_to_subagent_and_backfills_specific_name() {
    let g = gemini();
    let summaries = Connection::open(g.gemini.join("antigravity-cli").join("conversation_summaries.db")).unwrap();
    summaries.execute("UPDATE conversation_summaries SET agent_name = '' WHERE conversation_id = ?1", [SUB_ID]).unwrap();
    add_step(&g.conns[3], 2, 8, 3, step_meta(T0 + 212, Some(("toolu_u", "read_file"))), None);

    let mut store = Store::open_in_memory().unwrap();
    run_ag(&mut store, &g.env);
    let sub = |s: &Store| rows(s).into_iter().find(|e| e.key == format!("ag:{SUB_ID}:0")).unwrap();
    let call = |s: &Store| -> (String, Option<String>) {
        s.conn()
            .query_row("SELECT session_id, agent FROM tool_call WHERE key = ?1", [format!("agt:{SUB_ID}:toolu_u")], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    };
    let e = sub(&store);
    assert_eq!((e.session.as_str(), e.agent.as_deref(), e.thread.as_deref()), (CLI_ID, Some("subagent"), Some(SUB_ID)));
    assert_eq!(call(&store), (CLI_ID.to_owned(), Some("subagent".to_owned())));

    // When a specific agent_name later arrives in the summary DB alone, link_subagents backfills
    // both already-linked usage_event and tool_call rows.
    summaries.execute("UPDATE conversation_summaries SET agent_name = 'research' WHERE conversation_id = ?1", [SUB_ID]).unwrap();
    run_ag(&mut store, &g.env);
    assert_eq!(sub(&store).agent.as_deref(), Some("research"));
    assert_eq!(call(&store), (CLI_ID.to_owned(), Some("research".to_owned())));

    // A later empty/fallback summary must not downgrade a specific name back to 'subagent' or NULL.
    summaries.execute("UPDATE conversation_summaries SET agent_name = '' WHERE conversation_id = ?1", [SUB_ID]).unwrap();
    run_ag(&mut store, &g.env);
    assert_eq!(sub(&store).agent.as_deref(), Some("research"));
    assert_eq!(call(&store), (CLI_ID.to_owned(), Some("research".to_owned())));

    // Direct link_subagents check for rows already linked with agent = NULL.
    store.conn().execute("UPDATE usage_event SET agent = NULL WHERE key = ?1", [format!("ag:{SUB_ID}:0")]).unwrap();
    store.conn().execute("UPDATE tool_call SET agent = NULL WHERE key = ?1", [format!("agt:{SUB_ID}:toolu_u")]).unwrap();
    let apply = |s: &mut Store, agent: Option<&str>| {
        let mut tx = s.transaction().unwrap();
        tx.link_subagents(&[tracker_core::sources::SubagentLink {
            events: format!("ag:{SUB_ID}:"),
            calls: format!("agt:{SUB_ID}:"),
            thread: SUB_ID.into(),
            session: CLI_ID.into(),
            agent: agent.map(str::to_owned),
        }])
        .unwrap();
        tx.commit().unwrap();
    };
    apply(&mut store, None);
    apply(&mut store, Some(""));
    assert_eq!((sub(&store).agent.as_deref(), call(&store).1.as_deref()), (None, None));
    apply(&mut store, Some("subagent"));
    assert_eq!((sub(&store).agent.as_deref(), call(&store).1.as_deref()), (Some("subagent"), Some("subagent")));
    apply(&mut store, Some("planner"));
    assert_eq!((sub(&store).agent.as_deref(), call(&store).1.as_deref()), (Some("planner"), Some("planner")));
    apply(&mut store, None);
    apply(&mut store, Some(""));
    apply(&mut store, Some("subagent"));
    apply(&mut store, Some("other"));
    assert_eq!((sub(&store).agent.as_deref(), call(&store).1.as_deref()), (Some("planner"), Some("planner")));
    drop(g.conns);
}

#[test]
fn non_usage_antigravity_updates_skip_upserts_and_emit_zero_records_written() {
    let id = "0a1b2c3d-0000-4000-8000-0000000000d9";
    let (_dir, env, c) = one_conversation(id);
    add_step(&c, 0, 14, 3, step_meta(T0, None), None);
    add_step(&c, 1, 14, 3, step_meta(T0 + 5, None), None);
    add_gen(&c, 0, generation_of(Some("gemini-4-neon"), None, NEON, (1_000, 50, 0, 0, 50), "req-1", 0));

    let mut store = Store::open_in_memory().unwrap();
    let first = run_ag(&mut store, &env);
    assert_eq!(first.files_read, 1);
    assert_eq!(first.records_written, 1);
    assert_eq!(keys(&store), [format!("ag:{id}:0")]);

    // Writing a later non-usage, non-tool-call step grows the SQLite DB so the file is re-parsed,
    // but the parsed payload digest is unchanged: no redundant upserts and records_written == 0.
    add_step(&c, 2, 14, 3, step_meta(T0 + 10, None), None);
    let noop = run_ag(&mut store, &env);
    assert_eq!(noop.files_read, 1);
    assert_eq!(noop.records_written, 0, "unchanged Antigravity payload must not trigger data-changed");
    assert_eq!(noop.errors, vec![]);

    // Scanning again without changing the DB skips the file completely via checkpoint (size, mtime).
    let skipped = run_ag(&mut store, &env);
    assert_eq!(skipped.files_read, 0);

    // Adding a real new generation changes the digest and writes the new event cleanly.
    add_gen(&c, 1, generation_of(Some("gemini-4-neon"), None, NEON, (2_500, 80, 0, 0, 80), "req-2", 1));
    let added = run_ag(&mut store, &env);
    assert_eq!(added.files_read, 1);
    assert!(added.records_written > 0);
    assert_eq!(keys(&store), [format!("ag:{id}:0"), format!("ag:{id}:1")]);
}
