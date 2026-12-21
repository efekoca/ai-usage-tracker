use crate::settings::Settings;
use crate::state::AppState;
use notify::{RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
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
/// Whole-document files (e.g. Antigravity `.pb` logs, OpenCode DB) are throttled per file under
/// background watch bursts so repeated non-usage writes cannot saturate CPU; manual rescans and
/// safety ticks still scan every file immediately.
const WHOLE_DOC_INTERVAL: Duration = Duration::from_secs(10);

pub enum Msg {
    /// Manual or startup full scan: scans every file immediately.
    Scan,
    /// Background filesystem watch trigger: throttles repeated whole-doc parses per file.
    Watch,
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
        let _writing = state.writer_read();
        if let Err(e) = tracker_core::accounts::resolve(&mut store) {
            log::warn!("accounts not resolved at start: {e}");
        }
    }
    let mut watcher: Option<notify::RecommendedWatcher> = None;
    let mut watched = WatchPlan::default();
    let mut pending_full = true;
    let mut pending_watch = false;
    let mut skip_debounce = false;
    let mut rewatch = true;
    let mut watch_broken = false;
    let mut last_watch = Instant::now();
    let mut last_safety = Instant::now();
    let mut throttle = ScanThrottle::default();
    let refresh_watcher = |watcher: &mut Option<notify::RecommendedWatcher>, watched: &mut WatchPlan, watch_broken: &mut bool, last_watch: &mut Instant| {
        let state = app.state::<AppState>();
        let settings = state.settings.read().unwrap().clone();
        let env = Env::from_system();
        let want = watch_plan(&env, &settings, &state.data_dir);
        if needs_watcher_rebuild(want != *watched, watcher.is_some(), *watch_broken, last_watch.elapsed()) {
            if *watch_broken && watcher.is_some() {
                log::warn!("file watcher reported an error; rebuilding it");
            }
            *watcher = make_watcher(&want, tx.clone());
            *watched = want;
            *last_watch = Instant::now();
            *watch_broken = false;
        }
    };

    loop {
        let pending = pending_full || pending_watch;
        if watcher.is_none() || (rewatch && !pending) {
            refresh_watcher(&mut watcher, &mut watched, &mut watch_broken, &mut last_watch);
            rewatch = false;
        }
        if pending {
            if !skip_debounce {
                let deadline = Instant::now() + DEBOUNCE;
                while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                    match rx.recv_timeout(left) {
                        Ok(Msg::Shutdown) => return,
                        Ok(Msg::Reconfigure) => {
                            rewatch = true;
                            pending_full = true;
                        }
                        Ok(Msg::WatchFailed) => {
                            watch_failed(&mut watcher, &mut rewatch, &mut watch_broken, &last_watch);
                            pending_full = true;
                        }
                        Ok(Msg::Scan) => pending_full = true,
                        Ok(Msg::Watch) | Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
            if rewatch || watcher.is_none() {
                refresh_watcher(&mut watcher, &mut watched, &mut watch_broken, &mut last_watch);
                rewatch = false;
            }
            let full = pending_full;
            // one bad file or bug must not end scanning for the rest of the session
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan(&app, &mut store, full, &mut throttle))).is_err() {
                log::error!("a scan stopped unexpectedly; the next one starts afresh");
                throttle.deferred_whole_doc_at = None;
                let state = app.state::<AppState>();
                let mut st = state.status.lock().unwrap_or_else(|e| e.into_inner());
                st.running = false;
                st.errors += 1;
            }
            if full {
                last_safety = Instant::now();
            }
            pending_full = false;
            pending_watch = false;
            skip_debounce = false;
            continue;
        }
        let now = Instant::now();
        let wait = throttle.next_wait(now, last_safety);
        match rx.recv_timeout(wait) {
            Ok(Msg::Scan) => pending_full = true,
            Ok(Msg::Watch) => pending_watch = true,
            Ok(Msg::WatchFailed) => {
                watch_failed(&mut watcher, &mut rewatch, &mut watch_broken, &last_watch);
                pending_full = true;
            }
            Ok(Msg::Reconfigure) => {
                rewatch = true;
                pending_full = true;
            }
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                if now.saturating_duration_since(last_safety) >= SAFETY_RESCAN {
                    // also picks up tool directories created after startup
                    rewatch = true;
                    pending_full = true;
                } else if throttle.whole_doc_due(now) {
                    throttle.deferred_whole_doc_at = None;
                    pending_watch = true;
                    skip_debounce = true;
                }
            }
        }
    }
}

#[derive(Default)]
struct ScanThrottle {
    last_whole_doc: HashMap<PathBuf, Instant>,
    deferred_whole_doc_at: Option<Instant>,
}

impl ScanThrottle {
    fn whole_doc_due(&self, now: Instant) -> bool {
        self.deferred_whole_doc_at.is_some_and(|at| now >= at)
    }

    /// Drops whole-document files parsed within [`WHOLE_DOC_INTERVAL`] during background watch
    /// scans, recording the earliest wakeup instant so deferred files are always scanned once
    /// activity settles.
    fn filter_files(&mut self, files: Vec<DiscoveredFile>, full: bool, now: Instant) -> Vec<DiscoveredFile> {
        self.last_whole_doc.retain(|_, t| now.saturating_duration_since(*t) < WHOLE_DOC_INTERVAL);
        if full {
            self.deferred_whole_doc_at = None;
            return files;
        }
        let mut earliest_due: Option<Instant> = None;
        let kept = files
            .into_iter()
            .filter(|f| {
                if f.parser.is_incremental() {
                    return true;
                }
                if let Some(&last) = self.last_whole_doc.get(&f.path)
                    && now.saturating_duration_since(last) < WHOLE_DOC_INTERVAL
                {
                    let due = last + WHOLE_DOC_INTERVAL;
                    earliest_due = Some(earliest_due.map_or(due, |cur| cur.min(due)));
                    return false;
                }
                true
            })
            .collect();
        self.deferred_whole_doc_at = earliest_due;
        kept
    }

    fn record_parsed_whole_docs(&mut self, paths: &[PathBuf], now: Instant) {
        for p in paths {
            self.last_whole_doc.insert(p.clone(), now);
        }
    }

    fn next_wait(&self, now: Instant, last_safety: Instant) -> Duration {
        let safety_left = SAFETY_RESCAN.saturating_sub(now.saturating_duration_since(last_safety));
        let whole_doc_left = self.deferred_whole_doc_at.map(|at| at.saturating_duration_since(now));
        [Some(safety_left), whole_doc_left].into_iter().flatten().min().unwrap_or(SAFETY_RESCAN)
    }
}

fn scan(app: &AppHandle, store: &mut Store, full: bool, throttle: &mut ScanThrottle) {
    // a copy of Antigravity's conversations a killed read left in the temp folder, whatever is read now
    tracker_core::sources::antigravity::remove_stale_snapshots();
    let state = app.state::<AppState>();
    // "delete all data" waits for a running scan; one that waited for it sees onboarding undone
    let _writing = state.writer_read();
    let settings = state.settings.read().unwrap().clone();
    if !settings.onboarded {
        throttle.deferred_whole_doc_at = None;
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
    let files = throttle.filter_files(files, full, Instant::now());
    {
        let mut st = state.status.lock().unwrap_or_else(|e| e.into_inner());
        st.running = true;
        st.done = 0;
        st.total = files.len();
    }
    let big = files.len() > 20;
    let mut last_emit = Instant::now();
    // Always resolve accounts before notifying UI/tray/alerts so new rows never appear temporarily
    // unowned (`owner = NULL`) and split a single account or duplicate notifications.
    let report = ingest(store, &files, |p| {
        if big && (last_emit.elapsed() > Duration::from_millis(150) || p.done == p.total) {
            last_emit = Instant::now();
            {
                let mut st = state.status.lock().unwrap_or_else(|e| e.into_inner());
                st.done = p.done;
                st.total = p.total;
            }
            let _ = app.emit("scan-progress", &p);
        }
    });
    throttle.record_parsed_whole_docs(&report.parsed_whole_docs, Instant::now());
    for (path, w) in report.warnings.iter().take(20) {
        log::warn!("parse warning in {}: {w}", redact_home(path));
    }
    for (path, e) in &report.errors {
        log::warn!("ingest error in {}: {e}", redact_home(path));
    }
    let changed = report.new_events() > 0 || report.limits_after != report.limits_before || report.records_written > 0;
    {
        let mut st = state.status.lock().unwrap_or_else(|e| e.into_inner());
        st.running = false;
        st.done = files.len();
        st.last_scan_ms = Some(chrono::Utc::now().timestamp_millis());
        st.last_new_events = report.new_events();
        st.files_seen = report.files_seen;
        st.warnings = report.warning_count;
        st.errors = report.errors.len();
    }
    let _ = app.emit("scan-finished", state.status.lock().unwrap_or_else(|e| e.into_inner()).clone());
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

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct WatchPlan {
    /// Every directory registered with the OS watcher: `(path, recursive)`.
    watches: Vec<(PathBuf, bool)>,
    /// Missing subdirectories we are waiting for, keyed by their normalized parent directory.
    awaited: HashMap<PathBuf, Vec<OsString>>,
    /// Existing K2/T3 provider parent folders (`<home>/{userdata,dev}/providers/<driver>`),
    /// normalized, mapped to the instance directory names already known inside them.
    provider_parents: HashMap<PathBuf, HashSet<OsString>>,
    /// Custom OpenCode database filenames and their `-wal` siblings.
    opencode_names: Vec<OsString>,
    /// The app's own data directories (and MSIX copies) when awaited for `capture/`: direct
    /// writes there (such as `tracker.db` / `tracker.db-wal`) must never trigger scans.
    own_data_dirs: HashSet<PathBuf>,
}

fn norm_dir(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

impl WatchPlan {
    fn should_reconfigure(&self, p: &Path) -> bool {
        if let (Some(parent), Some(name)) = (p.parent(), p.file_name())
            && (!self.awaited.is_empty() || !self.provider_parents.is_empty())
        {
            let parent_norm = norm_dir(parent);
            if let Some(names) = self.awaited.get(&parent_norm)
                && names.iter().any(|n| n == name)
                && p.is_dir()
            {
                return true;
            }
            if let Some(known) = self.provider_parents.get(&parent_norm)
                && !known.contains(name)
                && p.is_dir()
            {
                return true;
            }
        }
        // Coalesced directory events (such as macOS FSEvents) can report the watched parent itself.
        if p.is_dir() {
            let p_norm = norm_dir(p);
            if let Some(names) = self.awaited.get(&p_norm)
                && names.iter().any(|n| p.join(n).is_dir())
            {
                return true;
            }
            if let Some(known) = self.provider_parents.get(&p_norm)
                && let Ok(rd) = std::fs::read_dir(p)
                && rd.flatten().any(|e| !known.contains(&e.file_name()) && e.path().is_dir())
            {
                return true;
            }
        }
        false
    }

    fn is_relevant_event(&self, p: &Path) -> bool {
        if !self.own_data_dirs.is_empty()
            && let Some(parent) = p.parent()
            && self.own_data_dirs.contains(&norm_dir(parent))
        {
            return false;
        }
        is_relevant(p, &self.opencode_names)
    }
}

fn watch_or_await(raw_watches: &mut Vec<(PathBuf, bool)>, awaited_paths: &mut Vec<PathBuf>, dir: PathBuf, recursive: bool) {
    if dir.is_dir() {
        raw_watches.push((dir, recursive));
    } else {
        awaited_paths.push(dir);
    }
}

fn watch_t3_driver(env: &Env, driver: &str, leaf: &str, provider_parent_dirs: &mut Vec<PathBuf>, awaited_paths: &mut Vec<PathBuf>) {
    for parent in discovery::t3_provider_parents(env, driver) {
        if parent.is_dir() {
            provider_parent_dirs.push(parent.clone());
            if let Ok(rd) = std::fs::read_dir(&parent) {
                for e in rd.flatten().filter(|e| e.path().is_dir()) {
                    let leaf_dir = e.path().join(leaf);
                    if !leaf_dir.is_dir() {
                        awaited_paths.push(leaf_dir);
                    }
                }
            }
        } else {
            // Walk at most up to `<home>` (`<driver>` -> `providers` -> `userdata|dev`), never `~`.
            let mut target = parent;
            for _ in 0..3 {
                let Some(up) = target.parent() else { break };
                if up.is_dir() {
                    awaited_paths.push(target);
                    break;
                }
                target = up.to_path_buf();
            }
        }
    }
}

fn watch_plan(env: &Env, s: &Settings, data_dir: &Path) -> WatchPlan {
    let on = |id| s.enabled_sources.contains(&id);
    let mut raw_watches: Vec<(PathBuf, bool)> = Vec::new();
    let mut awaited_paths: Vec<PathBuf> = Vec::new();
    let mut provider_parent_dirs: Vec<PathBuf> = Vec::new();
    let mut own_data_dirs: HashSet<PathBuf> = HashSet::new();

    if on(SourceId::ClaudeCode) {
        for r in discovery::claude_config_roots(env, &s.extra_paths) {
            watch_or_await(&mut raw_watches, &mut awaited_paths, r.join("projects"), true);
        }
        watch_t3_driver(env, "claudeAgent", "home", &mut provider_parent_dirs, &mut awaited_paths);
    }
    for d in discovery::claude_desktop_dirs(env) {
        if on(SourceId::Cowork) {
            watch_or_await(&mut raw_watches, &mut awaited_paths, d.join("local-agent-mode-sessions"), true);
        }
        if on(SourceId::ClaudeDesktop) {
            if d.is_dir() {
                raw_watches.push((d.clone(), false)); // plan-usage-history.json
            }
            watch_or_await(&mut raw_watches, &mut awaited_paths, d.join("claude-code-sessions"), true);
        }
    }
    if on(SourceId::ClaudeCode) && s.capture.statusline {
        for d in std::iter::once(data_dir.to_path_buf()).chain(crate::capture::package_data_dirs(data_dir)) {
            let cap = statusline::capture_dir(&d);
            if !cap.is_dir() && d.is_dir() {
                own_data_dirs.insert(norm_dir(&d));
            }
            watch_or_await(&mut raw_watches, &mut awaited_paths, cap, false);
        }
    }
    if on(SourceId::Codex) {
        for h in discovery::codex_homes(env, &s.extra_paths) {
            watch_or_await(&mut raw_watches, &mut awaited_paths, h.join("sessions"), true);
            watch_or_await(&mut raw_watches, &mut awaited_paths, h.join("archived_sessions"), true);
        }
        // Shadow homes without a separate sessions folder yet are skipped by `codex_homes`.
        for shadow in discovery::t3_provider_dirs(env, "codex", "shadow") {
            if shadow.is_dir() {
                for sub in ["sessions", "archived_sessions"] {
                    let sub_dir = shadow.join(sub);
                    if !sub_dir.is_dir() {
                        awaited_paths.push(sub_dir);
                    }
                }
            }
        }
        watch_t3_driver(env, "codex", "shadow", &mut provider_parent_dirs, &mut awaited_paths);
    }
    if on(SourceId::Antigravity) {
        // the surface folder itself holds the summary DB that names each subagent's parent
        for d in discovery::antigravity_dirs(env) {
            if d.is_dir() {
                raw_watches.push((d.clone(), false));
                watch_or_await(&mut raw_watches, &mut awaited_paths, d.join("conversations"), false);
            } else {
                awaited_paths.push(d);
            }
        }
        watch_t3_driver(env, "antigravity", "antigravity-acp", &mut provider_parent_dirs, &mut awaited_paths);
    }
    if on(SourceId::OpenCode) {
        raw_watches.extend(discovery::opencode_dirs(env).into_iter().map(|d| (d, false)));
        // `OPENCODE_DB` may name a database in a folder of its own
        raw_watches.extend(discovery::opencode_custom_dbs(env).iter().filter_map(|p| Some((p.parent()?.to_path_buf(), false))));
    }

    let mut awaited: HashMap<PathBuf, Vec<OsString>> = HashMap::new();
    for target in awaited_paths {
        if let (Some(parent), Some(name)) = (target.parent(), target.file_name())
            && parent.is_dir()
        {
            raw_watches.push((parent.to_path_buf(), false));
            let list = awaited.entry(norm_dir(parent)).or_default();
            if !list.iter().any(|n| n == name) {
                list.push(name.to_os_string());
            }
        }
    }
    for list in awaited.values_mut() {
        list.sort();
    }

    let mut provider_parents: HashMap<PathBuf, HashSet<OsString>> = HashMap::new();
    for parent in provider_parent_dirs {
        raw_watches.push((parent.clone(), false));
        let known: HashSet<OsString> = std::fs::read_dir(&parent)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name())
            .collect();
        provider_parents.insert(norm_dir(&parent), known);
    }

    let mut merged: HashMap<PathBuf, bool> = HashMap::new();
    for (p, rec) in raw_watches {
        if p.is_dir() {
            merged.entry(p).and_modify(|r| *r |= rec).or_insert(rec);
        }
    }
    let mut watches: Vec<(PathBuf, bool)> = merged.into_iter().collect();
    watches.sort();

    WatchPlan { watches, awaited, provider_parents, opencode_names: opencode_names(env), own_data_dirs }
}

#[cfg(test)]
fn watch_roots(env: &Env, s: &Settings) -> Vec<(PathBuf, bool)> {
    watch_plan(env, s, Path::new("")).watches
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
        || p.file_name().is_some_and(|n| {
            n == "plan-usage-history.json"
                || names.iter().any(|x| x == n)
                || n.to_str().is_some_and(|s| s.starts_with("local_") && s.ends_with(".json"))
        })
}

fn make_watcher(plan: &WatchPlan, tx: Sender<Msg>) -> Option<notify::RecommendedWatcher> {
    let cb_plan = plan.clone();
    let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| match res {
        Ok(ev) => {
            if ev.paths.iter().any(|p| cb_plan.should_reconfigure(p)) {
                let _ = tx.send(Msg::Reconfigure);
            } else if ev.paths.iter().any(|p| cb_plan.is_relevant_event(p)) {
                let _ = tx.send(Msg::Watch);
            }
        }
        Err(_) => {
            let _ = tx.send(Msg::WatchFailed);
        }
    })
    .map_err(|e| log::warn!("file watcher unavailable, falling back to periodic scans: {e}"))
    .ok()?;
    for (r, recursive) in &plan.watches {
        let mode = if *recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
        if let Err(e) = w.watch(r, mode) {
            log::warn!("cannot watch a source directory: {e}");
        }
    }
    Some(w)
}

fn needs_watcher_rebuild(want_changed: bool, has_watcher: bool, watch_broken: bool, elapsed: Duration) -> bool {
    want_changed || !has_watcher || (watch_broken && elapsed >= REWATCH_GAP)
}

/// Rebuilt at most once per [`REWATCH_GAP`], so a persistent error cannot spin. If an error
/// arrives inside the gap, `watch_broken` ensures the next refresh after the gap still rebuilds it.
fn watch_failed(watcher: &mut Option<notify::RecommendedWatcher>, rewatch: &mut bool, watch_broken: &mut bool, last_watch: &Instant) {
    *watch_broken = true;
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

    #[test]
    fn claude_desktop_sessions_are_watched_recursively_and_match_local_session_files() {
        let dir = tempfile::tempdir().unwrap();
        let roaming = dir.path().join("roaming");
        let desktop = roaming.join("Claude");
        let sessions = desktop.join("claude-code-sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let env = Env { roaming: Some(roaming), ..Default::default() };
        let s = Settings { enabled_sources: vec![SourceId::ClaudeDesktop], ..Default::default() };
        let roots = watch_roots(&env, &s);
        assert!(roots.contains(&(desktop, false)));
        assert!(roots.contains(&(sessions.clone(), true)), "claude-code-sessions is watched recursively: {roots:?}");
        assert!(is_relevant(&sessions.join("acc").join("org").join("local_abc123.json"), &[]));
        assert!(!is_relevant(&sessions.join("acc").join("org").join("other.json"), &[]));
        assert!(!is_relevant(&sessions.join("acc").join("org").join("local_abc123.txt"), &[]));
    }

    #[test]
    fn provider_parents_gemini_and_tool_roots_trigger_reconfigure_on_new_folders() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let roaming = dir.path().join("roaming");
        // Tool roots and K2 provider parents exist, but first-ever data subfolders do not yet.
        let claude_root = home.join(".claude");
        let codex_root = home.join(".codex");
        let gemini = home.join(".gemini");
        let ag_surface = gemini.join("antigravity");
        let desktop = roaming.join("Claude");
        let k2_claude_parent = home.join(".k2").join("userdata").join("providers").join("claudeAgent");
        let k2_codex_parent = home.join(".k2").join("userdata").join("providers").join("codex");
        let k2_ag_parent = home.join(".k2").join("dev").join("providers").join("antigravity");
        let existing_inst = k2_claude_parent.join("claudeAgent_existing");
        for d in [&claude_root, &codex_root, &ag_surface, &desktop, &existing_inst, &k2_codex_parent, &k2_ag_parent] {
            std::fs::create_dir_all(d).unwrap();
        }

        let env = Env { home: Some(home), roaming: Some(roaming), ..Default::default() };
        let s = Settings {
            enabled_sources: vec![SourceId::ClaudeCode, SourceId::Codex, SourceId::Antigravity, SourceId::ClaudeDesktop],
            ..Default::default()
        };
        let plan = watch_plan(&env, &s, Path::new(""));

        // Parent watches are present for tool roots, ~/.gemini, and K2 provider parents.
        for expected in [&claude_root, &codex_root, &gemini, &ag_surface, &desktop, &k2_claude_parent, &k2_codex_parent, &k2_ag_parent, &existing_inst] {
            assert!(plan.watches.contains(&(expected.clone(), false)), "missing parent watch for {expected:?} in {:?}", plan.watches);
        }

        // Unrelated files and already-known instances do not trigger reconfigure.
        let noise = claude_root.join("history.jsonl");
        std::fs::write(&noise, "{}\n").unwrap();
        assert!(!plan.should_reconfigure(&noise));
        assert!(!plan.should_reconfigure(&existing_inst));

        // Creating first-ever projects/, sessions/, conversations/, claude-code-sessions/, antigravity-cli/, and a new K2 provider instance all trigger reconfigure.
        let new_dirs = [
            claude_root.join("projects"),
            codex_root.join("sessions"),
            ag_surface.join("conversations"),
            gemini.join("antigravity-cli"),
            desktop.join("claude-code-sessions"),
            existing_inst.join("home"),
            k2_claude_parent.join("claudeAgent_new"),
            k2_codex_parent.join("codex_new"),
            k2_ag_parent.join("ag_new"),
        ];
        for created in new_dirs {
            std::fs::create_dir_all(&created).unwrap();
            assert!(plan.should_reconfigure(&created), "expected reconfigure for {created:?}");
        }
        // Coalesced parent-directory event also detects the newly created subfolder.
        assert!(plan.should_reconfigure(&k2_claude_parent));
        assert!(plan.should_reconfigure(&claude_root));

        // Recomputing the plan moves existing folders into data watches and clears them from awaited.
        let updated = watch_plan(&env, &s, Path::new(""));
        assert!(updated.watches.contains(&(claude_root.join("projects"), true)));
        assert!(updated.watches.contains(&(codex_root.join("sessions"), true)));
        assert!(updated.watches.contains(&(ag_surface.join("conversations"), false)));
        assert!(updated.watches.contains(&(desktop.join("claude-code-sessions"), true)));
        assert!(!updated.should_reconfigure(&claude_root.join("projects")));
        assert!(!updated.should_reconfigure(&k2_claude_parent.join("claudeAgent_new")));
    }

    #[test]
    fn statusline_capture_dir_is_awaited_without_scanning_own_database_writes() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("app-data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let env = Env::default();
        let mut s = Settings { enabled_sources: vec![SourceId::ClaudeCode], ..Default::default() };
        s.capture.statusline = true;

        // Before `capture/` exists, `data_dir` is watched only to await `capture/`, and own DB writes are ignored.
        let before = watch_plan(&env, &s, &data_dir);
        assert!(before.watches.contains(&(data_dir.clone(), false)));
        assert!(!before.is_relevant_event(&data_dir.join("tracker.db-wal")));
        assert!(!before.is_relevant_event(&data_dir.join("tracker.db")));

        let cap = statusline::capture_dir(&data_dir);
        std::fs::create_dir_all(&cap).unwrap();
        assert!(before.should_reconfigure(&cap));

        // Once `capture/` exists, the watch moves to `capture/` and `data_dir` is no longer watched.
        let after = watch_plan(&env, &s, &data_dir);
        assert!(after.watches.contains(&(cap.clone(), false)));
        assert!(!after.watches.contains(&(data_dir.clone(), false)));
        assert!(after.is_relevant_event(&cap.join("statusline.jsonl")));
    }

    #[test]
    fn watcher_failure_inside_gap_still_triggers_rebuild_once_gap_passes() {
        assert!(!needs_watcher_rebuild(false, true, false, REWATCH_GAP));
        assert!(!needs_watcher_rebuild(false, true, true, REWATCH_GAP.saturating_sub(Duration::from_secs(1))));
        assert!(needs_watcher_rebuild(false, true, true, REWATCH_GAP));
        assert!(needs_watcher_rebuild(false, false, false, Duration::ZERO));
        assert!(needs_watcher_rebuild(true, true, false, Duration::ZERO));
    }

    #[test]
    fn scan_throttle_defers_recent_whole_docs_until_due() {
        let t0 = Instant::now();
        let mut th = ScanThrottle::default();
        let mk = |name: &str, parser: ParserKind, source: SourceId| DiscoveredFile { file_id: name.into(), path: PathBuf::from(name), parser, source };
        let ag = mk("/tmp/conv.pb", ParserKind::AntigravityDb, SourceId::Antigravity);
        let cc = mk("/tmp/session.jsonl", ParserKind::ClaudeCodeJsonl, SourceId::ClaudeCode);

        // First watch pass includes both files because neither was parsed recently.
        let kept = th.filter_files(vec![ag.clone(), cc.clone()], false, t0);
        assert_eq!(kept.len(), 2);
        assert_eq!(th.deferred_whole_doc_at, None);

        // After ag is actually parsed at t0, a watch burst 2s later defers ag while keeping incremental cc.
        th.record_parsed_whole_docs(std::slice::from_ref(&ag.path), t0);
        let t2 = t0 + Duration::from_secs(2);
        let kept = th.filter_files(vec![ag.clone(), cc.clone()], false, t2);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].path, cc.path);
        assert_eq!(th.deferred_whole_doc_at, Some(t0 + WHOLE_DOC_INTERVAL));
        assert!(!th.whole_doc_due(t2));
        assert_eq!(th.next_wait(t2, t0), WHOLE_DOC_INTERVAL - Duration::from_secs(2));
        assert!(th.whole_doc_due(t0 + WHOLE_DOC_INTERVAL));

        // A manual full scan ignores the whole-doc throttle and clears any pending deferral.
        let kept = th.filter_files(vec![ag.clone(), cc.clone()], true, t2);
        assert_eq!(kept.len(), 2);
        assert_eq!(th.deferred_whole_doc_at, None);
    }
}
