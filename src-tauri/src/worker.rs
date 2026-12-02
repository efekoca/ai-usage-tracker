use crate::settings::Settings;
use crate::state::AppState;
use notify::{RecursiveMode, Watcher};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tracker_core::capture::statusline;
use tracker_core::discovery::{self, DiscoveredFile, Env, SourceId};
use tracker_core::sources::ParserKind;
use tracker_core::ingest::ingest;
use tracker_core::store::Store;

const DEBOUNCE: Duration = Duration::from_millis(1500);
const SAFETY_RESCAN: Duration = Duration::from_secs(300);
const REWATCH_GAP: Duration = Duration::from_secs(30);

pub enum Msg {
    Scan,
    Reconfigure,
    WatchFailed,
    Shutdown,
}

#[derive(Clone)]
pub struct Worker {
    tx: Sender<Msg>,
}

impl Worker {
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }
}

/// The thread starts later via [`start`], once `AppState` is managed.
pub fn channel_pair() -> (Worker, std::sync::mpsc::Receiver<Msg>) {
    let (tx, rx) = channel();
    (Worker { tx }, rx)
}

pub fn start(app: AppHandle, db_path: PathBuf, rx: std::sync::mpsc::Receiver<Msg>) {
    let tx = app.state::<AppState>().worker.tx.clone();
    std::thread::Builder::new()
        .name("ingest-worker".into())
        .spawn(move || run(app, db_path, rx, tx))
        .expect("spawn worker");
}

fn run(app: AppHandle, db_path: PathBuf, rx: std::sync::mpsc::Receiver<Msg>, tx: Sender<Msg>) {
    // a database locked or a disk full for a while must not stop scanning for good
    let mut store = loop {
        match Store::open(&db_path) {
            Ok(s) => break s,
            Err(e) => {
                log::error!("worker cannot open database: {e}");
                let state = app.state::<AppState>();
                state.status.lock().unwrap_or_else(|e| e.into_inner()).errors += 1;
                let _ = app.emit("scan-finished", state.status.lock().unwrap_or_else(|e| e.into_inner()).clone());
                match rx.recv_timeout(Duration::from_secs(30)) {
                    Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                    _ => {}
                }
            }
        }
    };
    // an update can change how accounts are told apart, and unchanged logs would not resolve them;
    // as a writer, so a "Delete all data" waits for it instead of finding the archive locked
    {
        let state = app.state::<AppState>();
        let _writing = state.writers.read().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = tracker_core::accounts::resolve(&mut store) {
            log::warn!("accounts not resolved at start: {e}");
        }
    }
    let mut watcher: Option<notify::RecommendedWatcher> = None;
    let mut watched: (Vec<(PathBuf, bool)>, Vec<OsString>) = Default::default();
    let mut pending = true;
    let mut rewatch = true;
    let mut last_watch = Instant::now();

    loop {
        if rewatch {
            let settings = app.state::<AppState>().settings.read().unwrap().clone();
            let env = Env::from_system();
            let want = (watch_roots(&env, &settings), opencode_names(&env));
            if want != watched || watcher.is_none() {
                watcher = make_watcher(&want.0, want.1.clone(), tx.clone());
                watched = want;
                last_watch = Instant::now();
            }
            rewatch = false;
        }
        if pending {
            let deadline = Instant::now() + DEBOUNCE;
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match rx.recv_timeout(left) {
                    Ok(Msg::Shutdown) => return,
                    Ok(Msg::Reconfigure) => rewatch = true,
                    Ok(Msg::WatchFailed) => watch_failed(&mut watcher, &mut rewatch, &last_watch),
                    Ok(Msg::Scan) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            // one bad file or bug must not end scanning for the rest of the session
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan(&app, &mut store))).is_err() {
                log::error!("a scan stopped unexpectedly; the next one starts afresh");
                let state = app.state::<AppState>();
                let mut st = state.status.lock().unwrap_or_else(|e| e.into_inner());
                st.running = false;
                st.errors += 1;
            }
            pending = false;
            continue;
        }
        match rx.recv_timeout(SAFETY_RESCAN) {
            Ok(Msg::Scan) => pending = true,
            Ok(Msg::WatchFailed) => {
                watch_failed(&mut watcher, &mut rewatch, &last_watch);
                pending = true;
            }
            Ok(Msg::Reconfigure) => {
                rewatch = true;
                pending = true;
            }
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                // also picks up tool directories created after startup
                rewatch = true;
                pending = true;
            }
        }
    }
}

fn scan(app: &AppHandle, store: &mut Store) {
    // a copy of Antigravity's conversations a killed read left in the temp folder, whatever is read now
    tracker_core::sources::antigravity::remove_stale_snapshots();
    let state = app.state::<AppState>();
    // "delete all data" waits for a running scan; one that waited for it sees onboarding undone
    let _writing = state.writers.read().unwrap_or_else(|e| e.into_inner());
    let settings = state.settings.read().unwrap().clone();
    if !settings.onboarded {
        return; // nothing is read until the user confirms sources in onboarding
    }
    let enabled: HashSet<SourceId> = settings.enabled_sources.iter().copied().collect();
    let mut files = discovery::enumerate_files(&Env::from_system(), &settings.extra_paths, &enabled);
    // this app's own status-line capture (older rotated file first)
    let own_capture = enabled.contains(&SourceId::ClaudeCode) && settings.capture.statusline;
    // a copy a packaged app (the Claude desktop app) gave the programs it started counts too
    for dir in std::iter::once(state.data_dir.clone()).chain(crate::capture::package_data_dirs(&state.data_dir)) {
        for p in [statusline::rotated_file(&dir), statusline::capture_file(&dir)] {
            if own_capture && p.is_file() {
                files.push(DiscoveredFile { file_id: discovery::file_identity(&p), path: p, parser: ParserKind::StatuslineCapture, source: SourceId::ClaudeCode });
            }
        }
    }
    {
        let mut st = state.status.lock().unwrap();
        st.running = true;
        st.done = 0;
        st.total = files.len();
    }
    let big = files.len() > 20;
    let mut last_emit = Instant::now();
    let report = ingest(store, &files, |p| {
        if big && (last_emit.elapsed() > Duration::from_millis(150) || p.done == p.total) {
            last_emit = Instant::now();
            {
                let mut st = state.status.lock().unwrap();
                st.done = p.done;
                st.total = p.total;
            }
            let _ = app.emit("scan-progress", &p);
        }
    });
    for (path, w) in report.warnings.iter().take(20) {
        log::warn!("parse warning in {}: {w}", redact_home(path));
    }
    for (path, e) in &report.errors {
        log::warn!("ingest error in {}: {e}", redact_home(path));
    }
    let changed = report.new_events() > 0 || report.limits_after != report.limits_before || report.records_written > 0;
    {
        let mut st = state.status.lock().unwrap();
        st.running = false;
        st.done = files.len();
        st.last_scan_ms = Some(chrono::Utc::now().timestamp_millis());
        st.last_new_events = report.new_events();
        st.files_seen = report.files_seen;
        st.warnings = report.warning_count;
        st.errors = report.errors.len();
    }
    let _ = app.emit("scan-finished", state.status.lock().unwrap().clone());
    if changed {
        let _ = app.emit("data-changed", ());
    }
}

/// Keeps user names out of the app log.
fn redact_home(p: &str) -> String {
    match dirs_home() {
        Some(h) if p.len() >= h.len() && p.is_char_boundary(h.len()) && p[..h.len()].eq_ignore_ascii_case(&h) => {
            format!("~{}", &p[h.len()..])
        }
        _ => p.to_owned(),
    }
}

fn dirs_home() -> Option<String> {
    Env::from_system().home.map(|h| h.to_string_lossy().into_owned())
}

fn watch_roots(env: &Env, s: &Settings) -> Vec<(PathBuf, bool)> {
    let on = |id| s.enabled_sources.contains(&id);
    let mut v = Vec::new();
    if on(SourceId::ClaudeCode) {
        v.extend(discovery::claude_config_roots(env, &s.extra_paths).into_iter().map(|r| (r.join("projects"), true)));
    }
    for d in discovery::claude_desktop_dirs(env) {
        if on(SourceId::Cowork) {
            v.push((d.join("local-agent-mode-sessions"), true));
        }
        if on(SourceId::ClaudeDesktop) {
            v.push((d.clone(), false)); // only for plan-usage-history.json
        }
    }
    v.push((statusline::capture_dir(&crate_data_dir()), false));
    v.extend(crate::capture::package_data_dirs(&crate_data_dir()).iter().map(|d| (statusline::capture_dir(d), false)));
    if on(SourceId::Codex) {
        for h in discovery::codex_homes(env, &s.extra_paths) {
            v.push((h.join("sessions"), true));
            v.push((h.join("archived_sessions"), true));
        }
    }
    if on(SourceId::Antigravity) {
        // the surface folder itself holds the summary DB that names each subagent's parent
        v.extend(discovery::antigravity_dirs(env).into_iter().flat_map(|d| [(d.join("conversations"), false), (d, false)]));
    }
    if on(SourceId::OpenCode) {
        v.extend(discovery::opencode_dirs(env).into_iter().map(|d| (d, false)));
        // `OPENCODE_DB` may name a database in a folder of its own
        v.extend(discovery::opencode_custom_dbs(env).iter().filter_map(|p| Some((p.parent()?.to_path_buf(), false))));
    }
    v.retain(|(p, _)| p.is_dir());
    v.sort();
    v.dedup();
    v
}

fn crate_data_dir() -> PathBuf {
    tracker_core::store::default_data_dir().unwrap_or_default()
}

/// The custom OpenCode database and its WAL by name: they need not end in `.db`.
fn opencode_names(env: &Env) -> Vec<OsString> {
    discovery::opencode_custom_dbs(env)
        .iter()
        .filter_map(|p| p.file_name())
        .flat_map(|n| {
            let mut wal = n.to_os_string();
            wal.push("-wal");
            [n.to_os_string(), wal]
        })
        .collect()
}

fn is_relevant(p: &Path, names: &[OsString]) -> bool {
    p.extension().is_some_and(|e| e == "jsonl" || e == "zst" || e == "db" || e == "db-wal")
        || p.file_name().is_some_and(|n| n == "plan-usage-history.json" || names.iter().any(|x| x == n))
}

fn make_watcher(roots: &[(PathBuf, bool)], names: Vec<OsString>, tx: Sender<Msg>) -> Option<notify::RecommendedWatcher> {
    let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| match res {
        Ok(ev) if ev.paths.iter().any(|p| is_relevant(p, &names)) => {
            let _ = tx.send(Msg::Scan);
        }
        Ok(_) => {}
        Err(_) => {
            let _ = tx.send(Msg::WatchFailed);
        }
    })
    .map_err(|e| log::warn!("file watcher unavailable, falling back to periodic scans: {e}"))
    .ok()?;
    for (r, recursive) in roots {
        let mode = if *recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
        if let Err(e) = w.watch(r, mode) {
            log::warn!("cannot watch a source directory: {e}");
        }
    }
    Some(w)
}

/// Rebuilt at most once per [`REWATCH_GAP`], so a persistent error cannot spin.
fn watch_failed(watcher: &mut Option<notify::RecommendedWatcher>, rewatch: &mut bool, last_watch: &Instant) {
    if last_watch.elapsed() >= REWATCH_GAP && watcher.take().is_some() {
        log::warn!("file watcher reported an error; rebuilding it");
        *rewatch = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_custom_opencode_database_is_watched_by_its_folder_and_name() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("usage.sqlite");
        let env = Env { opencode_db: Some(db.to_string_lossy().into_owned()), ..Default::default() };
        let names = opencode_names(&env);
        assert!(is_relevant(&db, &names) && is_relevant(&dir.path().join("usage.sqlite-wal"), &names));
        assert!(!is_relevant(&dir.path().join("notes.sqlite"), &names));
        let s = Settings { enabled_sources: vec![SourceId::OpenCode], ..Default::default() };
        assert!(watch_roots(&env, &s).contains(&(dir.path().to_path_buf(), false)), "watched before the file exists");
    }
}
