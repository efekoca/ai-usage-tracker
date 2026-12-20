//! Claude Code conversations whose prompt cache still lasts, as the app shows them: named, priced
//! and kept to the projects the user follows.

use crate::settings::Settings;
use crate::state::AppState;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tracker_core::insights;
use tracker_core::model::Tool;

/// Conversations the user stopped following, until the app restarts.
static DROPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Conversation names read from transcripts, kept with the file's length and time so a file is
/// read again only once it changed.
static TITLES: Mutex<Vec<Titled>> = Mutex::new(Vec::new());

struct Titled {
    session_id: String,
    path: PathBuf,
    len: u64,
    modified: Option<std::time::SystemTime>,
    title: Option<String>,
}

const MONTH_MS: i64 = 30 * 86_400_000;

/// "Delete all data": the names and transcript paths held in memory go with it.
pub fn forget() {
    DROPPED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    TITLES.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Cache {
    pub session_id: String,
    /// The project's name; empty while it is hidden or not known.
    pub project: String,
    /// The branch, left out with a hidden project's name.
    pub branch: Option<String>,
    /// The conversation's name in Claude Code or the Claude app, left out with a hidden project's name.
    pub title: Option<String>,
    pub model: String,
    pub client: Option<String>,
    pub ttl_ms: i64,
    pub expires_ms: i64,
    pub started_ms: i64,
    pub tokens: u64,
    pub refresh_usd: Option<f64>,
    pub rewrite_usd: Option<f64>,
    /// A hook waits in this conversation, so it can be refreshed now.
    pub refreshable: bool,
    /// A refresh was asked for and has not reached the logs yet.
    pub refreshing: bool,
    /// The last refresh came to nothing: the cache's time did not move on.
    pub refresh_failed: bool,
    /// It lets every tool run without asking, so it is never refreshed.
    pub unasked: bool,
    /// It is refreshed by itself before it runs out.
    pub auto: bool,
    /// Its automatic refreshes stopped: more would cost more than writing the cache again.
    pub auto_capped: bool,
    /// Refreshes in the last two days and their API-equivalent cost.
    pub refreshes: u32,
    pub refreshes_usd: f64,
}

/// The caches the user follows, the soonest to run out first; none while the feature is off.
pub fn followed(state: &AppState, s: &Settings, now_ms: i64) -> Vec<Cache> {
    if !s.onboarded || !s.cache_timer {
        return Vec::new();
    }
    let epoch = state.capture.wipes.load(Ordering::SeqCst);
    let dropped = DROPPED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut out = listed(state, s, now_ms, |id| !dropped.iter().any(|d| d == id));
    if state.capture.wipes.load(Ordering::SeqCst) != epoch {
        return Vec::new();
    }
    crate::refresh::annotate(state, s, &mut out, now_ms);
    out
}

/// The live caches of the followed projects that `keep` lets through, named and priced.
fn listed(state: &AppState, s: &Settings, now_ms: i64, keep: impl Fn(&str) -> bool) -> Vec<Cache> {
    let (live, projects) = {
        let store = state.db();
        let book = state.book.read().unwrap();
        let live = insights::live_caches(&store, &book, now_ms).unwrap_or_else(|e| {
            log::warn!("live caches: {e}");
            Vec::new()
        });
        (live, store.projects().unwrap_or_default())
    };
    let projects: HashMap<i64, _> = projects.into_iter().map(|p| (p.id, p)).collect();
    let mut out: Vec<Cache> = live
        .into_iter()
        .filter(|c| keep(&c.session_id))
        .filter_map(|c| {
            let p = c.project_id.and_then(|id| projects.get(&id));
            if s.cache_projects == "picked" && !p.is_some_and(|p| s.cache_picked.contains(&p.path)) {
                return None;
            }
            let hidden = s.hide_project_names || p.is_none_or(|p| p.hidden);
            Some(Cache {
                session_id: c.session_id,
                project: if hidden { String::new() } else { p.map(|p| p.name.clone()).unwrap_or_default() },
                branch: c.branch.filter(|_| !hidden),
                model: c.model,
                client: c.client,
                ttl_ms: c.ttl_ms,
                expires_ms: c.expires_ms,
                started_ms: c.started_ms,
                tokens: c.tokens,
                refresh_usd: c.refresh_usd,
                rewrite_usd: c.rewrite_usd,
                ..Cache::default()
            })
        })
        .collect();
    for c in out.iter_mut().filter(|c| !c.project.is_empty()) {
        c.title = title(state, &c.session_id);
    }
    out
}

/// A conversation's name, read from its transcript only when the file grew. A transcript whose end
/// holds no title for a while (a long tool result) keeps the name read before. Takes the store, so
/// call it without holding it.
pub fn title(state: &AppState, session_id: &str) -> Option<String> {
    let epoch = state.capture.wipes.load(Ordering::SeqCst);
    if !state.settings.read().unwrap().onboarded {
        return None;
    }
    let known = TITLES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|t| t.session_id == session_id)
        .map(|t| (t.path.clone(), (t.len, t.modified), t.title.clone()));
    // a transcript moved or deleted since it was read is looked up again where the scan saw it, the
    // latest copy still on disk
    let moved = known.as_ref().is_some_and(|(path, ..)| !path.is_file());
    let path = match &known {
        Some((path, ..)) if !moved => path.clone(),
        _ => state.db().claude_transcripts(session_id).ok()?.into_iter().find(|p| p.is_file())?,
    };
    let meta = std::fs::metadata(&path).ok()?;
    let (len, modified) = (meta.len(), meta.modified().ok());
    if let Some((_, read, title)) = &known
        && !moved
        && *read == (len, modified)
    {
        return title.clone();
    }
    let title = tracker_core::sources::claude_code::conversation_title(&path).unwrap_or_else(|| known.and_then(|k| k.2));
    let _writing = state.writer_read();
    if state.capture.wipes.load(Ordering::SeqCst) != epoch || !state.settings.read().unwrap().onboarded {
        return None;
    }
    let mut memo = TITLES.lock().unwrap_or_else(|e| e.into_inner());
    memo.retain(|t| t.session_id != session_id);
    if memo.len() >= 32 {
        memo.remove(0);
    }
    memo.push(Titled { session_id: session_id.to_owned(), path, len, modified, title: title.clone() });
    title
}

/// Where a conversation runs, for a notification: "Terminal", "Claude desktop" and so on.
pub fn client_name(client: Option<&str>, tr: bool) -> Option<&'static str> {
    Some(match (client?, tr) {
        ("cli", _) => "Terminal",
        ("claude-desktop", true) => "Claude masaüstü",
        ("claude-desktop", false) => "Claude desktop",
        ("claude-vscode", _) => "VS Code",
        ("k2-code", _) => "K2 Code",
        ("t3-code", _) => "T3 Code",
        _ => return None,
    })
}

/// The conversation's own name, or "notes (main)": the project and what tells it apart; `None`
/// without a project name.
pub fn label(c: &Cache, tr: bool) -> Option<String> {
    if c.project.is_empty() {
        return None;
    }
    if c.title.is_some() {
        return c.title.clone();
    }
    let second = c.branch.clone().or_else(|| client_name(c.client.as_deref(), tr).map(str::to_owned));
    Some(second.map_or(c.project.clone(), |b| format!("{} ({b})", c.project)))
}

#[tauri::command]
pub async fn live_caches(app: AppHandle) -> Result<Vec<Cache>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let s = state.settings.read().unwrap().clone();
        followed(&state, &s, chrono::Utc::now().timestamp_millis())
    })
    .await
    .map_err(|e| e.to_string())
}

/// Stops following one conversation; the others and new ones are still followed.
#[tauri::command]
pub async fn drop_cache(window: WebviewWindow, app: AppHandle, session_id: String) -> Result<(), String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    let mut dropped = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    if !dropped.contains(&session_id) {
        dropped.push(session_id);
    }
    drop(dropped);
    crate::tray::refresh_soon();
    let _ = app.emit("data-changed", ());
    Ok(())
}

/// The live caches the user stopped following, to offer them back one by one.
#[tauri::command]
pub async fn dropped_caches(app: AppHandle) -> Result<Vec<Cache>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let s = state.settings.read().unwrap().clone();
        let dropped = DROPPED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if !s.cache_timer || dropped.is_empty() {
            return Vec::new();
        }
        listed(&state, &s, chrono::Utc::now().timestamp_millis(), |id| dropped.iter().any(|d| d == id))
    })
    .await
    .map_err(|e| e.to_string())
}

/// Follows one conversation again after the user stopped following it.
#[tauri::command]
pub async fn restore_cache(window: WebviewWindow, app: AppHandle, session_id: String) -> Result<(), String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    DROPPED.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| *d != session_id);
    crate::tray::refresh_soon();
    let _ = app.emit("data-changed", ());
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct ProjectChoice {
    pub id: i64,
    pub path: String,
    /// Empty while project names are hidden or this one is.
    pub name: String,
    pub hidden: bool,
}

/// The projects to pick from: those Claude Code was used in over the last 30 days, the most recent
/// first, then any picked earlier.
#[tauri::command]
pub async fn cache_project_choices(window: WebviewWindow, app: AppHandle) -> Result<Vec<ProjectChoice>, String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (picked, hide_all) = {
            let s = state.settings.read().unwrap();
            (s.cache_picked.clone(), s.hide_project_names)
        };
        let store = state.db();
        let recent = store.projects_used_since(Tool::ClaudeCode, chrono::Utc::now().timestamp_millis() - MONTH_MS).map_err(|e| e.to_string())?;
        let projects: HashMap<i64, _> = store.projects().map_err(|e| e.to_string())?.into_iter().map(|p| (p.id, p)).collect();
        let choice = |p: &tracker_core::store::ProjectRow| {
            let hidden = hide_all || p.hidden;
            ProjectChoice { id: p.id, path: p.path.clone(), name: if hidden { String::new() } else { p.name.clone() }, hidden }
        };
        let mut out: Vec<ProjectChoice> = recent.iter().filter_map(|id| projects.get(id)).map(choice).collect();
        for p in projects.values() {
            if picked.contains(&p.path) && !out.iter().any(|o| o.path == p.path) {
                out.push(choice(p));
            }
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(project: &str, branch: Option<&str>, client: Option<&str>) -> Cache {
        Cache { session_id: "s".into(), project: project.into(), branch: branch.map(Into::into), client: client.map(Into::into), ..Cache::default() }
    }

    #[test]
    fn a_cache_is_named_by_its_project_and_branch_or_where_it_runs() {
        assert_eq!(label(&cache("notes", Some("main"), Some("cli")), true).as_deref(), Some("notes (main)"));
        assert_eq!(label(&cache("notes", None, Some("claude-desktop")), true).as_deref(), Some("notes (Claude masaüstü)"));
        assert_eq!(label(&cache("notes", None, Some("claude-desktop")), false).as_deref(), Some("notes (Claude desktop)"));
        assert_eq!(label(&cache("notes", None, Some("k2-code")), true).as_deref(), Some("notes (K2 Code)"));
        assert_eq!(label(&cache("notes", None, Some("t3-code")), false).as_deref(), Some("notes (T3 Code)"));
        assert_eq!(label(&cache("notes", None, Some("sdk-ts")), false).as_deref(), Some("notes"));
        assert_eq!(label(&cache("", Some("main"), Some("cli")), false), None, "a hidden project");
        let named = Cache { title: Some("Release notes".into()), ..cache("notes", Some("main"), Some("cli")) };
        assert_eq!(label(&named, true).as_deref(), Some("Release notes"));
    }

    #[test]
    fn forget_recovers_from_poisoned_cache_mutexes() {
        let _ = std::panic::catch_unwind(|| {
            let mut g = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
            g.push("poison-test".into());
            panic!("simulated panic while holding DROPPED");
        });
        assert!(DROPPED.is_poisoned());
        forget();
        assert!(DROPPED.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
        DROPPED.clear_poison();
    }
}
