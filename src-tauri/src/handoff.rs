//! The handoff note, as the app runs it: the hook in Claude Code's settings with its write rule and
//! the hook in Codex's `hooks.json`, the app's own limit readings for conversations whose own the
//! hook cannot read, the notes Codex left in the temp folder moved over, a notification once the
//! limit stops a conversation that wrote its note, and the other tool or Antigravity started on the
//! note in a terminal. The app never reads a note; it opens it or passes its path on.

use crate::settings::Settings;
use crate::state::AppState;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tracker_core::capture::claude_settings as cs;
use tracker_core::capture::codex_hooks as ch;
use tracker_core::capture::handoff as ho;
use tracker_core::discovery::Env;
use tracker_core::model::Provider;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn dir(state: &AppState) -> PathBuf {
    ho::dir(&state.data_dir)
}

/// The app's folder, then the copies a packaged app (Claude desktop on Windows) gives the programs
/// it starts: the hook's records and the notes Claude writes from there land in those.
fn dirs(state: &AppState) -> Vec<PathBuf> {
    std::iter::once(state.data_dir.clone()).chain(crate::capture::package_data_dirs(&state.data_dir)).map(|d| ho::dir(&d)).collect()
}

/// Every project's latest note with the folder it is in.
fn all_notes(state: &AppState) -> Vec<(PathBuf, ho::Note)> {
    let mut out: Vec<(PathBuf, ho::Note)> = Vec::new();
    for d in dirs(state) {
        for n in ho::notes(&d) {
            match out.iter_mut().find(|(_, o)| o.key == n.key) {
                Some(o) if o.1.written_ms < n.written_ms => *o = (d.clone(), n),
                Some(_) => {}
                None => out.push((d.clone(), n)),
            }
        }
    }
    out.sort_by_key(|(_, n)| std::cmp::Reverse(n.written_ms));
    out
}

pub fn installed(state: &AppState) -> bool {
    cs::load_state(&state.data_dir).handoff.as_ref().is_some_and(cs::refresh_hook_in_place)
}

/// Adds our hook and its write rule to Claude Code's settings, or brings them up to date. A record
/// of a hook the user took part of out, or of one in another settings file, is replaced cleanly.
pub fn install(app: &AppHandle) -> Result<(), String> {
    let _one_at_a_time = crate::capture::state_lock();
    let state = app.state::<AppState>();
    let s = state.settings.read().unwrap().clone();
    let mut st = cs::read_state(&state.data_dir).map_err(crate::capture::code)?;
    let command = crate::capture::handoff_hook_command(&crate::app_path()?);
    let file = crate::capture::claude_settings_file(&s);
    if st.handoff.as_ref().is_some_and(|c| c.settings_file != file || !cs::refresh_hook_in_place(c)) {
        cs::uninstall_hook(&mut st, cs::Hook::Handoff, &state.data_dir).map_err(crate::capture::code)?;
    }
    if st.handoff.is_none() {
        cs::install_hook(&mut st, cs::Hook::Handoff, &state.data_dir, &file, &command, now_ms()).map_err(crate::capture::code)?;
    } else {
        cs::refresh_hook(&mut st, cs::Hook::Handoff, &state.data_dir, &command).map_err(crate::capture::code)?;
    }
    Ok(())
}

/// Points the hooks at this copy of the app when it was moved; debug builds leave them alone.
/// Codex asks the user to trust a changed hook again, so its own is changed only then.
pub fn follow_app(state: &AppState) {
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(exe) = crate::app_path() else { return };
    let _one_at_a_time = crate::capture::state_lock();
    let mut st = cs::load_state(&state.data_dir);
    match cs::refresh_hook(&mut st, cs::Hook::Handoff, &state.data_dir, &crate::capture::handoff_hook_command(&exe)) {
        Ok(true) => log::info!("handoff hook brought up to date"),
        Ok(false) => {}
        Err(e) => log::warn!("could not update the handoff hook: {e}"),
    }
    let command = crate::capture::codex_handoff_hook_command(&exe);
    retarget_codex_state(&state.data_dir, &mut st, &command, now_ms());
}

fn retarget_codex_state(data_dir: &Path, st: &mut cs::CaptureState, command: &str, now: i64) {
    let mut changed = false;
    for slot in st.codex_handoff.iter_mut().chain(st.codex_handoff_extra.iter_mut()) {
        if slot.command == command {
            continue;
        }
        match ch::retarget(slot, command, now) {
            Ok(None) => {}
            Ok(Some(c)) => {
                *slot = c;
                changed = true;
            }
            Err(e) => log::warn!("could not update the codex handoff hook: {e}"),
        }
    }
    if changed {
        match cs::save_state(data_dir, st) {
            Ok(()) => log::info!("codex handoff hook brought up to date"),
            Err(e) => log::warn!("could not record the codex handoff hook: {e}"),
        }
    }
}

/// Canonical target of a `hooks.json` path, following symlinks even when the target file does not
/// exist yet so a shadow home's symlink to `~/.codex/hooks.json` deduplicates with it.
fn codex_hooks_target(file: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(file) {
        return canon;
    }
    let resolved = match std::fs::read_link(file) {
        Ok(link) if link.is_absolute() => link,
        Ok(link) => file.parent().map_or(link.clone(), |p| p.join(link)),
        Err(_) => file.to_owned(),
    };
    match (resolved.parent().and_then(|p| std::fs::canonicalize(p).ok()), resolved.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => resolved,
    }
}

/// Distinct `hooks.json` files across `homes`: every existing home (or the first when none exist
/// yet), deduplicated by canonical target so symlinked `hooks.json` files are touched once.
fn codex_hooks_files(homes: &[PathBuf]) -> Vec<PathBuf> {
    let existing: Vec<&PathBuf> = homes.iter().filter(|h| h.is_dir()).collect();
    let chosen: Vec<&PathBuf> = if existing.is_empty() { homes.iter().take(1).collect() } else { existing };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for home in chosen {
        let file = ch::hooks_file(home);
        if seen.insert(codex_hooks_target(&file)) {
            out.push(file);
        }
    }
    out
}

/// All Codex homes whose `hooks.json` should carry the handoff hook: standard Codex homes plus
/// existing K2/T3 Code Codex shadow homes (which may symlink `sessions` while holding their own
/// `hooks.json`).
fn codex_handoff_homes(env: &Env, extra: &tracker_core::discovery::ExtraPaths) -> Vec<PathBuf> {
    let mut homes = tracker_core::discovery::codex_homes(env, extra);
    for shadow in tracker_core::discovery::t3_provider_dirs(env, "codex", "shadow") {
        if shadow.is_dir() {
            homes.push(shadow);
        }
    }
    homes
}

/// The Codex folder in use: the first that is there, else where Codex would make it.
fn codex_home(s: &Settings) -> Option<PathBuf> {
    let homes = codex_handoff_homes(&Env::from_system(), &s.extra_paths);
    homes.iter().find(|h| h.is_dir()).or(homes.first()).cloned()
}

/// Codex is on this computer: its folder or its program.
fn codex_here(s: &Settings) -> bool {
    codex_home(s).is_some_and(|h| h.is_dir()) || crate::capture::codex_binary(s).is_some()
}

fn store_codex_records(st: &mut cs::CaptureState, mut records: Vec<ch::CodexHookChange>) {
    st.codex_handoff = (!records.is_empty()).then(|| records.remove(0));
    st.codex_handoff_extra = records;
}

fn install_codex_files(data_dir: &Path, st: &mut cs::CaptureState, files: &[PathBuf], command: &str, now: i64) -> Result<usize, String> {
    if files.is_empty() {
        return Err("codex_not_found".into());
    }
    let targets: std::collections::HashSet<PathBuf> = files.iter().map(|f| codex_hooks_target(f)).collect();
    let mut prev: Vec<ch::CodexHookChange> = st.codex_handoff.take().into_iter().chain(std::mem::take(&mut st.codex_handoff_extra)).collect();
    let mut kept = Vec::new();
    let mut stale = Vec::new();
    for rec in prev.drain(..) {
        if targets.contains(&codex_hooks_target(&rec.file)) {
            kept.push(rec);
        } else {
            stale.push(rec);
        }
    }
    // hooks in files no longer in use go first
    let mut moved = 0usize;
    let mut stale_iter = stale.into_iter();
    while let Some(old) = stale_iter.next() {
        match ch::uninstall(&old) {
            Ok(n) => moved += n,
            Err(e) => {
                let mut rest = kept;
                rest.push(old);
                rest.extend(stale_iter);
                store_codex_records(st, rest);
                let _ = cs::save_state(data_dir, st);
                return Err(codex_error(e));
            }
        }
    }
    let mut installed = Vec::with_capacity(files.len());
    for file in files {
        let target = codex_hooks_target(file);
        let previous = kept.iter().position(|p| codex_hooks_target(&p.file) == target).map(|i| kept.remove(i));
        match ch::install(file, command, previous.as_ref(), now) {
            Ok(change) => installed.push(change),
            Err(e) => {
                let mut rest = installed;
                if let Some(p) = previous {
                    rest.push(p);
                }
                rest.extend(kept);
                store_codex_records(st, rest);
                let _ = cs::save_state(data_dir, st);
                return Err(codex_error(e));
            }
        }
    }
    store_codex_records(st, installed);
    cs::save_state(data_dir, st).map_err(|e| e.to_string())?;
    Ok(moved)
}

/// Adds our hook to every distinct Codex home's `hooks.json`, or brings them up to date. Codex
/// runs it only once the user trusted it there. Returns how many of the user's own hooks moved up
/// in a file it left, as [`uninstall_codex`] does.
pub fn install_codex(app: &AppHandle) -> Result<usize, String> {
    let _one_at_a_time = crate::capture::state_lock();
    let state = app.state::<AppState>();
    let s = state.settings.read().unwrap().clone();
    let homes = codex_handoff_homes(&Env::from_system(), &s.extra_paths);
    let files = codex_hooks_files(&homes);
    let command = crate::capture::codex_handoff_hook_command(&crate::app_path()?);
    let mut st = cs::read_state(&state.data_dir).map_err(crate::capture::code)?;
    install_codex_files(&state.data_dir, &mut st, &files, &command, now_ms())
}

fn codex_error(e: cs::SettingsError) -> String {
    match e {
        cs::SettingsError::Unparseable(d) => format!("codex_hooks_unparseable:{d}"),
        // the other codes' words name Claude Code's settings.json
        e @ cs::SettingsError::StateUnreadable(_) => crate::capture::code(e),
        e => e.to_string(),
    }
}

/// Takes our hook out of every recorded Codex `hooks.json`; each record goes once it is out.
/// Returns how many of the user's own hooks moved up, which Codex asks about again.
pub(crate) fn uninstall_codex(data_dir: &Path, st: &mut cs::CaptureState) -> Result<usize, String> {
    let records: Vec<ch::CodexHookChange> = st.codex_handoff.take().into_iter().chain(std::mem::take(&mut st.codex_handoff_extra)).collect();
    if records.is_empty() {
        return Ok(0);
    }
    let mut moved = 0usize;
    let mut remaining = Vec::new();
    let mut first_err: Option<String> = None;
    for rec in records {
        match ch::uninstall(&rec) {
            Ok(n) => moved += n,
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(codex_error(e));
                }
                remaining.push(rec);
            }
        }
    }
    store_codex_records(st, remaining);
    cs::save_state(data_dir, st).map_err(|e| e.to_string())?;
    match first_err {
        Some(e) => Err(e),
        None => Ok(moved),
    }
}

/// The app's reading of the tool's main limit, while one account of it is known: a conversation
/// whose own reading the hook cannot see (Claude desktop, an IDE, Codex's desktop chat) is then
/// still on the same account.
fn shared_reading(several: Option<&std::collections::HashSet<Provider>>, views: &[tracker_core::analytics::LimitView], agent: ho::Agent) -> Option<ho::Reading> {
    let (provider, main) = match agent {
        ho::Agent::Claude => (Provider::Anthropic, ""),
        ho::Agent::Codex => (Provider::OpenAI, tracker_core::accounts::MAIN_LIMIT),
    };
    if several.is_none_or(|p| p.contains(&provider)) {
        return None;
    }
    let mut windows = serde_json::Map::new();
    let mut ts = 0;
    for v in views.iter().filter(|v| v.provider == provider && v.limit_id == main && v.state == tracker_core::analytics::LimitState::Fresh) {
        let (Some(pct), Some(resets), Some(at)) = (v.used_pct, v.resets_at, v.observed_ms) else { continue };
        if v.window == "five_hour" || v.window == "seven_day" {
            windows.insert(v.window.clone(), serde_json::json!({ "used_percentage": pct, "resets_at": resets }));
            ts = ts.max(at);
        }
    }
    (!windows.is_empty()).then_some(ho::Reading { ts, windows })
}

/// Keeps the app's readings for the hooks, moves over the notes Codex left in the temp folder,
/// drops what is old, and tells the user once a conversation that wrote its note was stopped by
/// the limit.
pub fn tick(app: &AppHandle, s: &Settings, now: i64, views: &[tracker_core::analytics::LimitView]) {
    let state = app.state::<AppState>();
    let all = dirs(&state);
    for d in &all {
        ho::expire(d, SystemTime::now());
        ho::adopt_project_notes(d);
    }
    ho::clear_drops(SystemTime::now(), false);
    if !s.limit_handoff && !s.codex_handoff {
        return;
    }
    // the hook in a packaged app still reads the app's own folder
    let several = tracker_core::accounts::several(&state.db()).ok();
    for (agent, on) in [(ho::Agent::Claude, s.limit_handoff), (ho::Agent::Codex, s.codex_handoff)] {
        let reading = on.then(|| shared_reading(several.as_ref(), views, agent)).flatten();
        if let Err(e) = ho::write_shared(&dir(&state), agent, reading.as_ref()) {
            log::warn!("handoff reading: {e}");
        }
    }
    for d in &all {
        let told: Vec<ho::Told> = ho::all_told(d).into_iter().filter(|t| !t.scripted).collect();
        // no hook may run after the tool call that wrote it, once the limit stops the turn or the
        // window resets
        for t in told.iter().filter(|t| t.agent == ho::Agent::Codex) {
            ho::collect(d, t);
        }
        for t in told.into_iter().filter(|t| t.resets_ms > now) {
            // a conversation stopped after the user went on in the other tool waits for no reset
            if t.handed {
                crate::resume::call_off(&state, &t.session);
                continue;
            }
            if t.notified {
                continue;
            }
            // the limit that stopped it may be the other window, with its own reset
            let stop = state.db().limit_stops(&t.session, t.told_ms, now).ok().and_then(|v| v.into_iter().max_by_key(|x| x.resets_at));
            let (true, Some(stop)) = (ho::answered(d, &t), stop) else { continue };
            let _ = ho::set_notified(d, &t);
            crate::alerts::handoff_ready(app, s, &t.session, &project_name(&state, s, &t.cwd), stop.resets_at.saturating_mul(1000), t.agent);
        }
    }
}

/// The project `cwd` is in, the innermost when projects nest. Compared as the archive keys
/// projects, so another spelling of the folder (letter case on Windows) is the same project.
fn project_for(projects: Vec<tracker_core::store::ProjectRow>, cwd: &str) -> Option<tracker_core::store::ProjectRow> {
    let key = tracker_core::store::normalize_project_path;
    let c = key(cwd);
    projects
        .into_iter()
        .filter(|p| {
            let k = key(&p.path);
            c == k || c.strip_prefix(k.as_str()).is_some_and(|rest| rest.starts_with(['/', '\\']))
        })
        .max_by_key(|p| p.path.len())
}

/// The project's name as the app shows it; empty while names are hidden. A folder inside a
/// project is that project, so a hidden one stays hidden.
fn project_name(state: &AppState, s: &Settings, cwd: &Path) -> String {
    if s.hide_project_names {
        return String::new();
    }
    match project_for(state.db().projects().unwrap_or_default(), &cwd.to_string_lossy()) {
        Some(p) if p.hidden => String::new(),
        Some(p) => p.name,
        None => cwd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

#[derive(Debug, Serialize)]
pub struct NoteView {
    /// The conversation that wrote it.
    id: String,
    /// Empty while project names are hidden.
    project: String,
    written_ms: i64,
    /// The tool that wrote it; the user goes on in the other one.
    agent: ho::Agent,
}

#[derive(Debug, Serialize)]
pub struct HandoffInfo {
    installed: bool,
    settings_file: String,
    /// The Claude Code setting that keeps the hook from running, if one does.
    hooks_off: Option<String>,
    /// The folder Claude may write to.
    folder: String,
    codex_found: bool,
    claude_found: bool,
    /// Antigravity's `agy` is on this computer, so a note can go on there too.
    antigravity_found: bool,
    /// Codex's folder or program is on this computer.
    codex_here: bool,
    codex_installed: bool,
    codex_hooks_file: String,
    /// The hook ran in a Codex conversation since it was added, so the user trusted it.
    codex_seen: bool,
    /// Turning Codex off just now moved this many of the user's own hooks up in `hooks.json`, so
    /// Codex asks to trust them again; 0 in every other answer.
    codex_moved: usize,
    /// Where Codex writes before the note is moved over.
    codex_folder: String,
    notes: Vec<NoteView>,
}

fn info(state: &AppState) -> HandoffInfo {
    let s = state.settings.read().unwrap().clone();
    let notes = all_notes(state).into_iter().map(|(_, n)| NoteView { project: project_name(state, &s, &n.cwd), id: n.session, written_ms: n.written_ms, agent: n.agent }).collect();
    let cstate = cs::load_state(&state.data_dir);
    let codex = cstate.all_codex_handoff();
    // a packaged Codex on Windows leaves it in its own copy of the folder
    let seen = dirs(state).iter().filter_map(|d| ho::codex_seen(d)).max();
    HandoffInfo {
        installed: installed(state),
        settings_file: crate::capture::claude_settings_file(&s).to_string_lossy().into_owned(),
        hooks_off: crate::capture::hooks_blocked(&s),
        folder: ho::note_path(&dir(state), "x").parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        codex_found: crate::capture::codex_binary(&s).is_some(),
        claude_found: crate::capture::claude_binary(&s).is_some(),
        antigravity_found: crate::capture::agy_binary(&s).is_some(),
        codex_here: codex_here(&s),
        codex_installed: !codex.is_empty() && codex.iter().all(|c| ch::in_place(c)),
        codex_hooks_file: codex_home(&s).map(|h| ch::hooks_file(&h).to_string_lossy().into_owned()).unwrap_or_default(),
        codex_seen: codex.iter().map(|c| c.installed_at_ms).max().zip(seen).is_some_and(|(inst, at)| at >= inst),
        codex_moved: 0,
        codex_folder: ho::drop_dir().to_string_lossy().into_owned(),
        notes,
    }
}

/// Off the async workers: finding Codex can run `codex --version`.
#[tauri::command]
pub async fn handoff_info(app: AppHandle) -> Result<HandoffInfo, String> {
    tauri::async_runtime::spawn_blocking(move || info(&app.state::<AppState>())).await.map_err(|e| e.to_string())
}

/// Turns the handoff note on or off, and with it our hook and its write rule in Claude Code's
/// settings. Only from the main window, which asks first. The notes stay until they expire.
#[tauri::command]
pub async fn set_limit_handoff(window: WebviewWindow, app: AppHandle, on: bool) -> Result<HandoffInfo, String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if on {
            install(&app)?;
        } else {
            let _one_at_a_time = crate::capture::state_lock();
            let mut st = cs::read_state(&state.data_dir).map_err(crate::capture::code)?;
            cs::uninstall_hook(&mut st, cs::Hook::Handoff, &state.data_dir).map_err(crate::capture::code)?;
        }
        let s = state.update_settings(|s| s.limit_handoff = on)?;
        let _ = app.emit("settings-changed", &s);
        Ok(info(&state))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Turns the handoff note on or off for Codex, and with it our hook in Codex's `hooks.json`. Only
/// from the main window, which asks first.
#[tauri::command]
pub async fn set_codex_handoff(window: WebviewWindow, app: AppHandle, on: bool) -> Result<HandoffInfo, String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let moved = if on {
            install_codex(&app)?
        } else {
            let _one_at_a_time = crate::capture::state_lock();
            let mut st = cs::read_state(&state.data_dir).map_err(crate::capture::code)?;
            uninstall_codex(&state.data_dir, &mut st)?
        };
        let s = state.update_settings(|s| s.codex_handoff = on)?;
        let _ = app.emit("settings-changed", &s);
        Ok(HandoffInfo { codex_moved: moved, ..info(&state) })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The note a conversation wrote and the folder it really is in.
fn note_of(state: &AppState, id: &str) -> Result<(PathBuf, ho::Note), String> {
    dirs(state).into_iter().filter_map(|d| ho::note(&d, id).map(|n| (d, n))).max_by_key(|(_, n)| n.written_ms).ok_or_else(|| "no_note".into())
}

pub fn open_note(app: &AppHandle, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let (dir, _) = note_of(&state, id)?;
    crate::open_path(&ho::note_path(&dir, id)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_handoff_note(window: WebviewWindow, app: AppHandle, id: String) -> Result<(), String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    tauri::async_runtime::spawn_blocking(move || open_note(&app, &id)).await.map_err(|e| e.to_string())?
}

/// Starts Codex on the note in the project's folder.
pub fn continue_in_codex(app: &AppHandle, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let s = state.settings.read().unwrap().clone();
    let (note_dir, note) = note_of(&state, id)?;
    let codex = crate::capture::codex_binary(&s).ok_or("codex_not_found")?;
    let prompt = ho::continue_prompt(&ho::note_path(&note_dir, id));
    let args = if tracker_core::capture::codex_limits::has_no_daemon(&codex) { vec!["--no-daemon".into(), prompt] } else { vec![prompt] };
    start(app, "codex", &codex, &note, &args)
}

/// Starts Claude Code on the note in the project's folder; the notes folder is added to the folders
/// it may read, so it does not ask first.
pub fn continue_in_claude(app: &AppHandle, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let s = state.settings.read().unwrap().clone();
    let (note_dir, note) = note_of(&state, id)?;
    let claude = crate::capture::claude_binary(&s).ok_or("claude_not_found")?;
    let path = ho::note_path(&note_dir, id);
    let folder = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    // `--add-dir` takes every word after it, so the prompt goes first
    start(app, "claude", &claude, &note, &[ho::continue_prompt(&path), "--add-dir".into(), folder])
}

/// Starts Antigravity's `agy` on the note in the project's folder, with the notes folder added to
/// the folders it may read. The first run in a folder asks once whether to trust it.
pub fn continue_in_antigravity(app: &AppHandle, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let s = state.settings.read().unwrap().clone();
    let (note_dir, note) = note_of(&state, id)?;
    let agy = crate::capture::agy_binary(&s).ok_or("antigravity_not_found")?;
    start(app, "antigravity", &agy, &note, &antigravity_args(&ho::note_path(&note_dir, id)))
}

fn antigravity_args(note: &Path) -> Vec<String> {
    let folder = note.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    vec!["--add-dir".into(), folder, "-i".into(), ho::continue_prompt(note)]
}

/// The other tool than the one that wrote the note.
pub fn continue_in_other(app: &AppHandle, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    match note_of(&state, id)?.1.agent {
        ho::Agent::Claude => continue_in_codex(app, id),
        ho::Agent::Codex => continue_in_claude(app, id),
    }
}

/// Opens the terminal; the conversations asked for the project's notes no longer go on by
/// themselves at the reset, so two agents never work on the same files.
fn start(app: &AppHandle, tool: &str, bin: &Path, note: &ho::Note, args: &[String]) -> Result<(), String> {
    let state = app.state::<AppState>();
    if !note.cwd.is_dir() {
        return Err("folder_missing".into());
    }
    launch(&dir(&state), &format!("{tool}-{}", note.session), bin, &note.cwd, args).map_err(|e| {
        log::warn!("{tool} terminal: {e}");
        "terminal_failed".to_owned()
    })?;
    // every conversation asked in this project, also one the limit stops only later
    for d in dirs(&state) {
        for session in ho::set_handed(&d, &note.key) {
            crate::resume::call_off(&state, &session);
        }
    }
    crate::resume::call_off(&state, &note.session);
    let _ = app.emit("data-changed", ());
    Ok(())
}

#[tauri::command]
pub async fn continue_handoff(window: WebviewWindow, app: AppHandle, id: String, to: Option<String>) -> Result<(), String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    let antigravity = match to.as_deref() {
        None => false,
        Some("antigravity") => true,
        Some(_) => return Err("not_allowed".into()),
    };
    tauri::async_runtime::spawn_blocking(move || if antigravity { continue_in_antigravity(&app, &id) } else { continue_in_other(&app, &id) }).await.map_err(|e| e.to_string())?
}

/// "Delete all data" takes the notes and the records with it, and what Codex left in the temp folder.
pub fn forget(state: &AppState) {
    for d in dirs(state) {
        if let Err(e) = ho::forget(&d) {
            log::warn!("could not delete the handoff notes: {e}");
        }
    }
    ho::clear_drops(SystemTime::now(), true);
}

/// `'…'` for `sh`, which takes everything inside literally.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A `.command` file opens in the user's terminal without asking to control another app.
#[cfg(target_os = "macos")]
fn launch(dir: &Path, name: &str, bin: &Path, cwd: &Path, args: &[String]) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join(format!("{name}.command"));
    // an npm-installed CLI needs its `node`, which a terminal's own PATH may lack
    // ahead of the terminal's own PATH, which keeps the user's other tools
    let path = tracker_core::capture::child_path(bin).map(|p| format!("PATH={}:\"$PATH\"; export PATH\n", sh_quote(&p.to_string_lossy()))).unwrap_or_default();
    let args: Vec<String> = args.iter().map(|a| sh_quote(a)).collect();
    let body = format!("#!/bin/sh\n{path}cd {} || exit 1\nexec {} {}\n", sh_quote(&cwd.to_string_lossy()), sh_quote(&bin.to_string_lossy()), args.join(" "));
    std::fs::create_dir_all(dir)?;
    std::fs::write(&script, body)?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
    // `open` hands the script to Terminal and returns at once; a failure there is no handoff
    let done = std::process::Command::new("/usr/bin/open").arg(&script).status()?;
    if done.success() { Ok(()) } else { Err(std::io::Error::other(format!("open exited with {done}"))) }
}

/// A PowerShell window of its own, in the project's folder.
#[cfg(windows)]
fn launch(_: &Path, _: &str, bin: &Path, cwd: &Path, args: &[String]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let ps = |s: &str| format!("'{}'", s.chars().flat_map(|c| if matches!(c, '\'' | '\u{2018}'..='\u{201B}') { vec![c, c] } else { vec![c] }).collect::<String>());
    let args: Vec<String> = args.iter().map(|a| ps(a)).collect();
    std::process::Command::new(crate::system_exe(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoExit", "-Command", &format!("& {} {}", ps(&bin.to_string_lossy()), args.join(" "))])
        .current_dir(cwd)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
}

/// The first terminal found; the folder, the program and its words go in as arguments, never into
/// the script.
#[cfg(target_os = "linux")]
fn launch(_: &Path, _: &str, bin: &Path, cwd: &Path, args: &[String]) -> std::io::Result<()> {
    let script = r#"cd "$1" || exit 1; shift; exec "$@""#;
    let mut tail = vec!["sh".to_owned(), "-c".into(), script.into(), "sh".into(), cwd.to_string_lossy().into_owned(), bin.to_string_lossy().into_owned()];
    tail.extend(args.iter().cloned());
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, "no terminal found");
    for (term, flag) in [("x-terminal-emulator", "-e"), ("gnome-terminal", "--"), ("konsole", "-e"), ("xfce4-terminal", "-x"), ("xterm", "-e")] {
        let mut c = std::process::Command::new(term);
        c.arg(flag).args(&tail);
        crate::desktop_env(&mut c);
        // an npm-installed CLI needs its `node`
        if let Some(p) = tracker_core::capture::child_path(bin) {
            c.env("PATH", p);
        }
        match crate::spawn_reaped(&mut c) {
            Ok(_) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn a_quoted_argument_keeps_quotes_and_dollar_signs_literal() {
        let q = super::sh_quote("it's $HOME `x`");
        let out = std::process::Command::new("sh").args(["-c", &format!("printf %s {q}")]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "it's $HOME `x`");
    }

    #[test]
    fn antigravity_reads_the_note_from_its_folder_and_starts_on_it() {
        let note = std::path::Path::new("/notes/handoff/abc.md");
        let args = super::antigravity_args(note);
        assert_eq!(args[..3], ["--add-dir", "/notes/handoff", "-i"]);
        assert_eq!(args[3], tracker_core::capture::handoff::continue_prompt(note));
        assert!(args[3].contains("/notes/handoff/abc.md"));
    }

    #[test]
    fn a_hidden_project_stays_hidden_in_another_spelling_of_its_folder() {
        let row = |path: &str, hidden| tracker_core::store::ProjectRow { id: 1, path: path.into(), name: "Proj".into(), hidden };
        assert!(super::project_for(vec![row(r"C:\Code\Proj", true)], r"c:\code\proj\sub").is_some_and(|p| p.hidden));
        assert!(super::project_for(vec![row(r"C:\Code\Proj", true)], r"c:\code\project").is_none(), "only a whole folder name counts");
        assert_eq!(super::project_for(vec![row("/w/a", false), row("/w/a/b", false)], "/w/a/b/c").map(|p| p.path), Some("/w/a/b".into()));
    }

    #[test]
    fn codex_handoff_installs_retargets_and_uninstalls_across_distinct_homes() {
        use tracker_core::capture::{claude_settings as cs, codex_hooks as ch};
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let h1 = d.path().join("codex-a");
        let h2 = d.path().join("codex-b");
        let h_link = d.path().join("codex-shadow");
        std::fs::create_dir_all(&h1).unwrap();
        std::fs::create_dir_all(&h2).unwrap();
        std::fs::create_dir_all(&h_link).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(ch::hooks_file(&h1), ch::hooks_file(&h_link)).unwrap();

        let files = super::codex_hooks_files(&[h1.clone(), h_link.clone(), h2.clone()]);
        #[cfg(unix)]
        assert_eq!(files, vec![ch::hooks_file(&h1), ch::hooks_file(&h2)], "symlinked hooks.json is deduplicated even before target exists");
        #[cfg(not(unix))]
        assert_eq!(files, vec![ch::hooks_file(&h1), ch::hooks_file(&h_link), ch::hooks_file(&h2)]);

        let mut st = cs::CaptureState::default();
        assert_eq!(super::install_codex_files(&data, &mut st, &files, "aiut-v1 --codex-handoff-hook", 10).unwrap(), 0);
        assert!(st.codex_handoff.is_some());
        assert_eq!(st.all_codex_handoff().len(), files.len());
        assert!(st.all_codex_handoff().iter().all(|c| ch::in_place(c)));

        super::retarget_codex_state(&data, &mut st, "aiut-v2 --codex-handoff-hook", 20);
        assert!(st.all_codex_handoff().iter().all(|c| c.command == "aiut-v2 --codex-handoff-hook" && ch::in_place(c)));

        // removing h2 from active homes uninstalls its stale hook on reinstall
        assert_eq!(super::install_codex_files(&data, &mut st, &files[..1], "aiut-v2 --codex-handoff-hook", 30).unwrap(), 0);
        assert_eq!(st.all_codex_handoff().len(), 1);
        assert!(!ch::hooks_file(&h2).exists(), "stale created hooks.json is removed");

        assert_eq!(super::uninstall_codex(&data, &mut st).unwrap(), 0);
        assert!(st.all_codex_handoff().is_empty());
        assert!(!ch::hooks_file(&h1).exists());
    }

    #[test]
    fn codex_handoff_homes_includes_k2_shadow_home_even_when_sessions_are_shared() {
        use tracker_core::capture::codex_hooks as ch;
        let d = tempfile::tempdir().unwrap();
        let home = d.path().to_path_buf();
        let default_codex = home.join(".codex");
        let shadow_own = home.join(".k2/userdata/providers/codex/inst-a/shadow");
        let shadow_linked = home.join(".k2/userdata/providers/codex/inst-b/shadow");
        std::fs::create_dir_all(default_codex.join("sessions")).unwrap();
        std::fs::create_dir_all(&shadow_own).unwrap();
        std::fs::create_dir_all(&shadow_linked).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(default_codex.join("sessions"), shadow_own.join("sessions")).unwrap();
            std::os::unix::fs::symlink(ch::hooks_file(&default_codex), ch::hooks_file(&shadow_linked)).unwrap();
        }
        let env = tracker_core::discovery::Env { home: Some(home), ..Default::default() };
        let homes = super::codex_handoff_homes(&env, &Default::default());
        let files = super::codex_hooks_files(&homes);
        assert!(files.contains(&ch::hooks_file(&default_codex)));
        assert!(files.contains(&ch::hooks_file(&shadow_own)), "shadow home with own hooks.json is included: {files:?}");
        #[cfg(unix)]
        assert!(!files.contains(&ch::hooks_file(&shadow_linked)), "shadow home with symlinked hooks.json is deduplicated");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_the_app_starts_and_leaves_leaves_no_zombie() {
        let pid = crate::spawn_reaped(&mut std::process::Command::new("/usr/bin/true")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let ps = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
        assert!(!String::from_utf8_lossy(&ps.stdout).contains('Z'), "{}", String::from_utf8_lossy(&ps.stdout));
    }
}
