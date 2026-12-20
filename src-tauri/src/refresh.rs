//! Refreshing a waiting Claude Code conversation's prompt cache: the hook in Claude Code's settings,
//! the signal to it, refreshes made automatically before a cache runs out, and their tally.

use crate::caches::Cache;
use crate::settings::Settings;
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tracker_core::capture::claude_settings as cs;
use tracker_core::capture::refresh_hook as rh;

const LOG_KEY: &str = "cache_refreshes";
const SINCE_KEY: &str = "cache_refresh_since";
/// Long enough that a conversation's automatic refreshes all count until they reach their limit;
/// automatic refreshes stop once the user's last request is older, as the log no longer reaches it.
const KEEP_MS: i64 = 7 * 86_400_000;
/// A refresh the cache's time has not moved on from by then did not happen.
const PENDING_MS: i64 = 5 * 60_000;
/// Past a waiter's heartbeat: a refresh no waiter took by then never will, as its conversation closed.
const GONE_MS: i64 = 60_000;
/// A signal no hook took within this long is cleared.
const SIGNAL_MS: u64 = 90_000;
/// How long a failed refresh is shown on its row.
const FAILED_SHOWN_MS: i64 = 10 * 60_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Refresh {
    at_ms: i64,
    session_id: String,
    usd: Option<f64>,
    auto: bool,
    /// The cache's time moved on after the hook took it; until then it was only asked for.
    #[serde(default = "made")]
    done: bool,
    /// The cache's expiry when it was asked for, which the refresh is to move on.
    #[serde(default)]
    before_ms: i64,
    /// Its turn ended with no new wait in time, as one an error ends does: shown as failed, while
    /// its cost still counts and a turn that went through after all is still counted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stalled: bool,
}

fn made() -> bool {
    true
}

#[derive(Default)]
struct Book {
    loaded: bool,
    /// Refreshes made, and those still on their way (kept across restarts, so their cost counts).
    log: Vec<Refresh>,
    /// Session → when its last refresh came to nothing.
    failed: HashMap<String, i64>,
    /// Sessions whose automatic refresh was switched by hand, over the setting.
    auto: HashMap<String, bool>,
    /// Session → when it was first seen, for conversations with no prompt the hook saw: their
    /// automatic refreshes count towards the limit from then.
    since: HashMap<String, i64>,
}

static BOOK: LazyLock<Mutex<Book>> = LazyLock::new(Default::default);

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn load(state: &AppState, b: &mut Book) {
    if b.loaded {
        return;
    }
    b.loaded = true;
    let read = |key| state.db().setting(key).ok().flatten();
    b.log = read(LOG_KEY).and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
    b.since = read(SINCE_KEY).and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
}

fn save(state: &AppState, b: &mut Book) {
    let keep = now_ms() - KEEP_MS;
    b.log.retain(|r| r.at_ms >= keep);
    // a conversation first seen longer ago stops refreshing by itself, and has run out by then
    b.since.retain(|_, t| *t >= keep - KEEP_MS);
    let store = state.db();
    for (key, value) in [(LOG_KEY, serde_json::to_string(&b.log)), (SINCE_KEY, serde_json::to_string(&b.since))] {
        if let Err(e) = store.set_setting(key, &value.unwrap_or_default()) {
            log::warn!("could not keep the cache refreshes: {e}");
        }
    }
}

/// Where hooks leave their files: the app's own folder and, on Windows, the private copies of it
/// that a packaged app (the Claude desktop app) gives the programs it starts.
pub(crate) fn hook_dirs(state: &AppState) -> Vec<PathBuf> {
    std::iter::once(state.data_dir.clone()).chain(crate::capture::package_data_dirs(&state.data_dir)).map(|d| rh::dir(&d)).filter(|d| d == &rh::dir(&state.data_dir) || d.is_dir()).collect()
}

fn waiter_dir<'a>(dirs: &'a [PathBuf], session: &str) -> Option<&'a PathBuf> {
    let now = SystemTime::now();
    dirs.iter().find(|d| rh::waiting(d, rh::Wait::Cache, session, now))
}

/// Whether Claude Code's settings hold our hook.
pub fn installed(state: &AppState) -> bool {
    cs::load_state(&state.data_dir).refresh.is_some_and(|c| cs::refresh_hook_in_place(&c))
}

fn auto_for(b: &Book, s: &Settings, session: &str) -> bool {
    b.auto.get(session).copied().unwrap_or(s.cache_auto)
}

/// A refresh counts once the hook took its signal and the cache's time then moved on. When the
/// time moved on without the hook taking it, the user's own request did that and the refresh is
/// dropped; one no waiter took by GONE_MS, or that moved nothing within PENDING_MS, came to
/// nothing. One taken whose turn ended with no new wait by GONE_MS stalled: an error ends a turn
/// without the wait a finished turn starts again. Returns whether the log changed.
fn settle(b: &mut Book, caches: &[Cache], dirs: &[PathBuf], now: i64) -> bool {
    let waiting: Vec<(String, i64, i64, bool)> = b.log.iter().filter(|r| !r.done).map(|r| (r.session_id.clone(), r.at_ms, r.before_ms, r.stalled)).collect();
    let mut changed = false;
    for (session, at, before, stalled) in waiting {
        let moved = caches.iter().any(|c| c.session_id == session && c.expires_ms > before);
        let took = dirs.iter().filter_map(|d| rh::took(d, &session)).filter(|&t| t >= at).max();
        let this = |r: &Refresh| r.session_id == session && r.at_ms == at;
        let gone = now - took.unwrap_or(at) > GONE_MS && waiter_dir(dirs, &session).is_none();
        if moved && took.is_some() {
            b.log.iter_mut().filter(|r| this(r)).for_each(|r| (r.done, r.stalled) = (true, false));
            b.failed.remove(&session);
        } else if moved {
            b.log.retain(|r| !this(r));
        } else if now - at > PENDING_MS || (took.is_none() && gone) {
            b.log.retain(|r| !this(r));
            if !stalled {
                b.failed.insert(session.clone(), now);
            }
        } else if !stalled && gone {
            b.log.iter_mut().filter(|r| this(r)).for_each(|r| r.stalled = true);
            b.failed.insert(session.clone(), now);
        } else {
            continue;
        }
        changed = true;
    }
    changed
}

fn on_its_way(b: &Book, session: &str) -> bool {
    b.log.iter().any(|r| !r.done && !r.stalled && r.session_id == session)
}

/// Adds what the refresh side knows to each cache: whether it can be refreshed now, whether a
/// refresh is on its way or came to nothing, its automatic refresh and how many refreshes it had.
pub fn annotate(state: &AppState, s: &Settings, caches: &mut [Cache], now: i64) {
    let epoch = state.capture.wipes.load(Ordering::SeqCst);
    let ready = installed(state);
    let dirs = hook_dirs(state);
    let _writing = state.writer_read();
    if state.capture.wipes.load(Ordering::SeqCst) != epoch || !state.settings.read().unwrap().onboarded {
        return;
    }
    let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    load(state, &mut b);
    let mut changed = settle(&mut b, caches, &dirs, now);
    for c in caches.iter_mut() {
        c.refreshing = on_its_way(&b, &c.session_id);
        // the user's own request may have renewed the cache since
        c.refresh_failed = !c.refreshing && b.failed.get(&c.session_id).is_some_and(|&at| now - at < FAILED_SHOWN_MS && c.expires_ms - c.ttl_ms < at);
        c.refreshable = ready && !c.refreshing && waiter_dir(&dirs, &c.session_id).is_some();
        c.unasked = ready && !c.refreshable && dirs.iter().any(|d| rh::runs_unasked(d, &c.session_id));
        c.auto = ready && auto_for(&b, s, &c.session_id);
        let made: Vec<&Refresh> = b.log.iter().filter(|r| r.done && r.session_id == c.session_id).collect();
        c.refreshes = made.len() as u32;
        c.refreshes_usd = made.iter().filter_map(|r| r.usd).sum();
        let prompt = dirs.iter().filter_map(|d| rh::last_prompt(d, &c.session_id)).max();
        c.auto_capped = c.auto && capped(&mut b, c, prompt, now, &mut changed);
    }
    if changed {
        save(state, &mut b);
    }
}

/// Automatic refreshes stop once, since the user's last own prompt, they would cost more than
/// writing the cache again; a model without a price, or priced at nothing, is not refreshed by
/// itself. Refreshes still on their way count too.
fn capped(b: &mut Book, c: &Cache, prompt: Option<i64>, now: i64, changed: &mut bool) -> bool {
    let (Some(read), Some(write)) = (c.refresh_usd, c.rewrite_usd) else { return true };
    if read <= 0.0 || write <= 0.0 {
        return true;
    }
    let since = match prompt {
        Some(p) => p,
        // a conversation whose prompts the hook has not seen yet counts from when it was first seen
        None => *b.since.entry(c.session_id.clone()).or_insert_with(|| {
            *changed = true;
            c.expires_ms - c.ttl_ms
        }),
    };
    if since < now - KEEP_MS {
        return true;
    }
    let spent: f64 = b.log.iter().filter(|r| r.session_id == c.session_id && r.auto && r.at_ms > since).filter_map(|r| r.usd).sum();
    spent + read > write
}

fn message(s: &Settings) -> &'static str {
    if crate::tray::turkish(s) {
        "Bu, önbelleğin süresi dolmasın diye AI Usage Tracker'ın gönderdiği otomatik bir mesaj. Hiçbir araç kullanma ve başka bir şey yapma; yalnızca şunu yaz: Önbellek tazelendi."
    } else {
        "This is an automatic message from AI Usage Tracker to keep the prompt cache from running out. Use no tools and do nothing else; reply with exactly: Cache refreshed."
    }
}

fn signal(app: &AppHandle, s: &Settings, c: &Cache, auto: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    let epoch = state.capture.wipes.load(Ordering::SeqCst);
    let dirs = hook_dirs(&state);
    let dir = waiter_dir(&dirs, &c.session_id).ok_or("not_waiting")?;
    let _writing = state.writer_read();
    if state.capture.wipes.load(Ordering::SeqCst) != epoch || !state.settings.read().unwrap().onboarded {
        return Err("discarded".into());
    }
    // under the record's lock: the tick and a click at the same moment send one signal, not two
    let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    load(&state, &mut b);
    if on_its_way(&b, &c.session_id) {
        return Err("refreshing".into());
    }
    // before the signal: the hook can take it at once, and a refresh counts only from a later take
    let now = now_ms();
    rh::signal(dir, rh::Wait::Cache, &c.session_id, message(s)).map_err(|e| e.to_string())?;
    log::info!("cache refresh {}", if auto { "(automatic)" } else { "(by hand)" });
    b.failed.remove(&c.session_id);
    b.log.push(Refresh { at_ms: now, session_id: c.session_id.clone(), usd: c.refresh_usd, auto, done: false, before_ms: c.expires_ms, stalled: false });
    save(&state, &mut b);
    drop(b);
    drop(_writing);
    crate::tray::refresh_soon();
    let _ = app.emit("data-changed", ());
    Ok(())
}

/// Called with every tray refresh: refreshes the caches whose time has come, and clears signals
/// no waiter took.
pub fn tick(app: &AppHandle, s: &Settings, caches: &[Cache], now: i64) {
    for dir in hook_dirs(&app.state::<AppState>()) {
        rh::drop_stale_signals(&dir, SystemTime::now(), Duration::from_millis(SIGNAL_MS));
    }
    for c in caches.iter().filter(|c| c.auto && c.refreshable && !c.auto_capped) {
        // a 5-minute cache is refreshed in its last minute at most, so it is not refreshed twice as often as it lasts
        let lead = if c.ttl_ms <= 300_000 { 60_000 } else { i64::from(s.cache_lead) * 60_000 };
        let left = c.expires_ms - now;
        if left > 0
            && left <= lead
            && let Err(e) = signal(app, s, c, true)
        {
            log::warn!("automatic cache refresh: {e}");
        }
    }
}

/// Refreshes one conversation now: from its row, the panel or its notification.
pub fn refresh_now(app: &AppHandle, session_id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let epoch = state.capture.wipes.load(Ordering::SeqCst);
    let s = state.settings.read().unwrap().clone();
    let caches = crate::caches::followed(&state, &s, now_ms());
    let c = caches.iter().find(|c| c.session_id == session_id).ok_or("cache_gone")?;
    if !installed(&state) {
        return Err("not_installed".into());
    }
    if !c.refreshable {
        return Err(if c.refreshing { "refreshing" } else { "not_waiting" }.into());
    }
    if state.capture.wipes.load(Ordering::SeqCst) != epoch {
        return Err("discarded".into());
    }
    signal(app, &s, c, false)
}

/// From the main window and the panel; async, as it waits for the database.
#[tauri::command]
pub async fn refresh_cache(window: WebviewWindow, app: AppHandle, session_id: String) -> Result<(), String> {
    if window.label() != crate::windows::MAIN && window.label() != crate::panel::PANEL {
        return Err("not_allowed".into());
    }
    tauri::async_runtime::spawn_blocking(move || refresh_now(&app, &session_id)).await.map_err(|e| e.to_string())?
}

/// Switches one conversation's automatic refresh, over the setting, until the app restarts.
#[tauri::command]
pub async fn set_cache_auto(window: WebviewWindow, app: AppHandle, session_id: String, on: bool) -> Result<(), String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    BOOK.lock().unwrap_or_else(|e| e.into_inner()).auto.insert(session_id, on);
    crate::tray::refresh_soon();
    let _ = app.emit("data-changed", ());
    Ok(())
}

#[derive(Serialize)]
pub struct RefreshInfo {
    /// Our hook is in Claude Code's settings.
    installed: bool,
    settings_file: String,
    /// The Claude Code setting that keeps the hook from running, if one does.
    hooks_off: Option<String>,
    /// Refreshes made today and their API-equivalent cost.
    today: u32,
    today_usd: f64,
}

fn info(state: &AppState) -> RefreshInfo {
    let s = state.settings.read().unwrap().clone();
    // read before the lock: it can run a program on a Mac with managed settings
    let hooks_off = crate::capture::hooks_blocked(&s);
    let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    load(state, &mut b);
    // a day whose clocks go forward at midnight starts at 01:00
    let midnight = tracker_core::analytics::start_of_day(&chrono::Local, chrono::Local::now().date_naive());
    let today: Vec<&Refresh> = b.log.iter().filter(|r| r.done && r.at_ms >= midnight).collect();
    RefreshInfo {
        installed: installed(state),
        settings_file: crate::capture::claude_settings_file(&s).to_string_lossy().into_owned(),
        hooks_off,
        today: today.len() as u32,
        today_usd: today.iter().filter_map(|r| r.usd).sum(),
    }
}

#[tauri::command]
pub async fn cache_refresh_info(app: AppHandle) -> Result<RefreshInfo, String> {
    tauri::async_runtime::spawn_blocking(move || info(&app.state::<AppState>())).await.map_err(|e| e.to_string())
}

/// Adds our hook to Claude Code's settings, or brings one already there up to date. A record of a
/// hook the user took out, or of one in another settings file, is replaced cleanly.
pub fn install(app: &AppHandle) -> Result<(), String> {
    let _one_at_a_time = crate::capture::state_lock();
    let state = app.state::<AppState>();
    let s = state.settings.read().unwrap().clone();
    let mut st = cs::read_state(&state.data_dir).map_err(crate::capture::code)?;
    let command = crate::capture::cache_hook_command(&crate::app_path()?);
    let file = crate::capture::claude_settings_file(&s);
    if st.refresh.as_ref().is_some_and(|c| c.settings_file != file || !cs::refresh_hook_in_place(c)) {
        cs::uninstall_refresh_hook(&mut st, &state.data_dir).map_err(crate::capture::code)?;
    }
    if st.refresh.is_none() {
        cs::install_refresh_hook(&mut st, &state.data_dir, &file, &command, now_ms()).map_err(crate::capture::code)?;
    } else {
        cs::refresh_refresh_hook(&mut st, &state.data_dir, &command).map_err(crate::capture::code)?;
    }
    Ok(())
}

/// Adds our hook to Claude Code's settings or takes it out again. Only from the main window, which
/// asks first. Taking it out also turns automatic refresh off, so adding it again for one refresh
/// does not start them all.
#[tauri::command]
pub async fn set_cache_refresh(window: WebviewWindow, app: AppHandle, on: bool) -> Result<RefreshInfo, String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if on {
            install(&app)?;
        } else {
            let guard = crate::capture::state_lock();
            let mut st = cs::read_state(&state.data_dir).map_err(crate::capture::code)?;
            cs::uninstall_refresh_hook(&mut st, &state.data_dir).map_err(crate::capture::code)?;
            drop(guard);
            // switched by hand for one conversation: gone with the hook too
            BOOK.lock().unwrap_or_else(|e| e.into_inner()).auto.clear();
            if state.settings.read().unwrap().cache_auto {
                let s = state.update_settings(|s| s.cache_auto = false)?;
                let _ = app.emit("settings-changed", &s);
            }
        }
        crate::tray::refresh_soon();
        let _ = app.emit("data-changed", ());
        Ok(info(&state))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Delete all data" takes the refresh log and the prompt times the hooks kept too.
pub fn forget(state: &AppState) {
    let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    *b = Book { loaded: true, ..Default::default() };
    save(state, &mut b);
    drop(b);
    for dir in hook_dirs(state) {
        rh::forget_prompts(&dir);
    }
}

/// Points the hook at this copy of the app when it was moved or reinstalled elsewhere, and adds
/// what an older install lacks. Debug builds leave it alone, as with the status line.
pub fn follow_app(state: &AppState) {
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(exe) = crate::app_path() else { return };
    let _one_at_a_time = crate::capture::state_lock();
    let mut st = cs::load_state(&state.data_dir);
    match cs::refresh_refresh_hook(&mut st, &state.data_dir, &crate::capture::cache_hook_command(&exe)) {
        Ok(true) => log::info!("cache refresh hook brought up to date"),
        Ok(false) => {}
        Err(e) => log::warn!("could not update the cache refresh hook: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(session: &str, expires_ms: i64) -> Cache {
        Cache { session_id: session.into(), ttl_ms: 3_600_000, expires_ms, refresh_usd: Some(0.25), rewrite_usd: Some(1.0), ..Cache::default() }
    }

    fn auto_at(b: &mut Book, session: &str, at_ms: i64) {
        b.log.push(Refresh { at_ms, session_id: session.into(), usd: Some(0.25), auto: true, done: true, before_ms: 0, stalled: false });
    }

    const NOW: i64 = 10_000_000;

    #[test]
    fn a_refresh_whose_turn_failed_comes_to_nothing_a_minute_after_it_was_taken() {
        let d = tempfile::tempdir().unwrap();
        let dirs = vec![d.path().to_path_buf()];
        let pending = |b: &mut Book| b.log.push(Refresh { at_ms: NOW - 40_000, session_id: "s".into(), usd: Some(0.25), auto: true, done: false, before_ms: NOW + 120_000, stalled: false });
        let caches = [cache("s", NOW + 120_000)];
        let mut b = Book::default();
        pending(&mut b);
        rh::woke(d.path(), "s", NOW - 30_000);
        assert!(!settle(&mut b, &caches, &dirs, NOW), "its turn may still be running");
        // an error ends a turn without the wait a finished turn starts again
        assert!(settle(&mut b, &caches, &dirs, NOW + 31_000));
        assert!(!on_its_way(&b, "s") && b.failed.contains_key("s"));
        assert!(b.log.iter().any(|r| r.stalled && !r.done), "kept, so its cost still counts toward the cap");
        // the turn went through after all, late
        assert!(settle(&mut b, &[cache("s", NOW + 3_700_000)], &dirs, NOW + 90_000));
        assert!(b.log.iter().any(|r| r.done && !r.stalled) && !b.failed.contains_key("s"));
        // a turn that ended waits again: a transcript read late is waited for
        let mut b = Book::default();
        pending(&mut b);
        std::fs::write(d.path().join("waiter-s"), "").unwrap();
        assert!(!settle(&mut b, &caches, &dirs, NOW + 31_000));
        assert!(on_its_way(&b, "s"));
    }

    #[test]
    fn automatic_refreshes_stop_at_a_rewrites_cost_and_start_again_after_a_prompt() {
        let mut b = Book::default();
        // its last request was at 6_400_000
        let c = cache("s", NOW);
        let mut changed = false;
        for at in [6_000_000, 7_000_000, 8_000_000] {
            auto_at(&mut b, "s", at);
        }
        assert!(!capped(&mut b, &c, None, NOW, &mut changed), "counted from when it was first seen: two, and the next costs less than a rewrite");
        assert!(changed, "when it was first seen is kept");
        // after a restart only what was saved is known
        let mut restarted = Book { since: b.since.clone(), log: b.log.clone(), ..Book::default() };
        auto_at(&mut restarted, "s", 9_000_000);
        assert!(!capped(&mut restarted, &c, None, NOW, &mut changed), "three and the next make exactly a rewrite");
        // one still on its way when the app closed counts too
        restarted.log.push(Refresh { at_ms: 9_500_000, session_id: "s".into(), usd: Some(0.25), auto: true, done: false, before_ms: NOW, stalled: false });
        assert!(capped(&mut restarted, &c, None, NOW, &mut changed), "four and the next cost more, across the restart");
        assert!(!capped(&mut restarted, &c, Some(9_600_000), NOW, &mut changed), "the user wrote again");
        assert!(capped(&mut restarted, &c, Some(6_500_000), NOW, &mut changed), "an older prompt does not start the count again");
        assert!(capped(&mut restarted, &c, Some(9_600_000), 9_600_000 + KEEP_MS + 1, &mut changed), "past what the log reaches, it stops");
    }

    #[test]
    fn a_model_priced_at_nothing_is_not_refreshed_by_itself() {
        let mut changed = false;
        let free = Cache { refresh_usd: Some(0.0), rewrite_usd: Some(0.0), ..cache("s", 1) };
        assert!(capped(&mut Book::default(), &free, Some(0), 1, &mut changed));
        let unknown = Cache { refresh_usd: None, ..cache("s", 1) };
        assert!(capped(&mut Book::default(), &unknown, Some(0), 1, &mut changed));
    }

    #[test]
    fn a_refresh_counts_once_the_hook_took_it_and_the_cache_moved_on() {
        let d = tempfile::tempdir().unwrap();
        let dirs = [d.path().to_owned()];
        let mut b = Book::default();
        for s in ["a", "b", "c"] {
            b.log.push(Refresh { at_ms: 1_000, session_id: s.into(), usd: Some(0.2), auto: true, done: false, before_ms: 50_000, stalled: false });
        }
        rh::woke(d.path(), "a", 1_500);
        rh::woke(d.path(), "b", 500);
        let moved = |s: &str| cache(s, 3_650_000);
        assert!(!settle(&mut b, &[cache("a", 50_000), cache("b", 50_000), cache("c", 50_000)], &dirs, 2_000), "still on its way");
        assert!(on_its_way(&b, "a"), "a refresh on its way is kept as one, also across a restart");
        assert!(settle(&mut b, &[moved("a"), moved("b"), cache("c", 50_000)], &dirs, 3_000));
        assert!(b.log.iter().any(|r| r.session_id == "a" && r.done), "the hook took it, then the cache moved on");
        assert!(b.log.iter().all(|r| r.session_id != "b") && !b.failed.contains_key("b"), "the user's own request moved it; the hook took only an older signal");
        assert!(settle(&mut b, &[cache("c", 50_000)], &dirs, 1_000 + PENDING_MS + 1));
        assert!(b.log.iter().all(|r| r.session_id != "c"), "a refresh that came to nothing is not counted");
        assert!(b.failed.contains_key("c") && !on_its_way(&b, "c"));
    }

    #[test]
    fn a_refresh_whose_conversation_closed_comes_to_nothing_soon() {
        let d = tempfile::tempdir().unwrap();
        let dirs = [d.path().to_owned()];
        let mut b = Book::default();
        b.log.push(Refresh { at_ms: 1_000, session_id: "c".into(), usd: Some(0.2), auto: false, done: false, before_ms: 50_000, stalled: false });
        assert!(!settle(&mut b, &[cache("c", 50_000)], &dirs, 1_000 + GONE_MS), "a waiter may still take it");
        assert!(settle(&mut b, &[cache("c", 50_000)], &dirs, 1_000 + GONE_MS + 1), "no waiter is left to take it");
        assert!(b.failed.contains_key("c") && !on_its_way(&b, "c"));
    }
}
