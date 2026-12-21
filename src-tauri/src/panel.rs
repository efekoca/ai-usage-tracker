//! The panel of tiles the tray icon opens: placed against the icon, closed when it
//! loses focus.

use crate::state::AppState;
use crate::tray_text::Usage;
use crate::windows::{handle_menu, show_main_at, supports_mica, window_theme};
use serde::Serialize;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use tauri::webview::PageLoadEvent;
use tauri::window::{Effect, EffectState, EffectsBuilder};
use tauri::{AppHandle, LogicalPosition, Manager, PhysicalPosition, Rect, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tracker_core::analytics::{self, LimitState};
use tracker_core::insights::Forecast;
use tracker_core::model::Provider;

pub const PANEL: &str = "panel";
const WIDTH: f64 = 304.0;
/// Logical pixels between the icon and the panel, and the panel and the screen edge.
const GAP: f64 = 6.0;

/// `(x, y, w, h)`, from the top left.
type Area = (f64, f64, f64, f64);

/// The icon the panel opened from; `None` places it top right.
#[derive(Clone, Copy)]
enum Anchor {
    /// Physical pixels: Windows and Linux lay every screen on one pixel grid.
    Pixels(Area),
    /// macOS lays screens out in points, and a screen's pixels line up only within it: the icon, its
    /// screen and the screen's work area, in points from the main screen's top left.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Points { icon: Area, screen: Area, work: Area },
}

static ANCHOR: Mutex<Option<Anchor>> = Mutex::new(None);
/// Two clicks at once would both find no panel and build one each.
static BUILDING_PANEL: Mutex<()> = Mutex::new(());
static HIDDEN_MS: AtomicI64 = AtomicI64::new(0);
/// When the panel was asked for while its window was still being made; 0 when it was not.
static SHOW_ON_LOAD_MS: AtomicI64 = AtomicI64::new(0);

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn toggle(app: &AppHandle, rect: Option<Rect>) {
    if let Some(w) = app.get_webview_window(PANEL)
        && w.is_visible().unwrap_or(false)
    {
        hide(&w);
        return;
    }
    let now = now_ms();
    // the click on the icon took focus away and so already closed the panel
    if now - HIDDEN_MS.load(Ordering::SeqCst) < 300 {
        return;
    }
    #[cfg(target_os = "macos")]
    let points = icon_points(app);
    #[cfg(not(target_os = "macos"))]
    let points = None;
    *ANCHOR.lock().unwrap_or_else(|e| e.into_inner()) = points.or_else(|| {
        rect.map(|r| {
            let p = r.position.to_physical::<f64>(1.0);
            let s = r.size.to_physical::<f64>(1.0);
            Anchor::Pixels((p.x, p.y, s.width, s.height))
        })
    });
    // a panel just made shows once its page has loaded (see `build`), unless the page never does
    let asked = SHOW_ON_LOAD_MS.load(Ordering::SeqCst);
    if asked != 0 && now - asked < 10_000 {
        return;
    }
    match app.get_webview_window(PANEL) {
        Some(w) => {
            SHOW_ON_LOAD_MS.store(0, Ordering::SeqCst);
            show(&w);
        }
        None => {
            let ts = now.max(1);
            if SHOW_ON_LOAD_MS.compare_exchange(asked, ts, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                return;
            }
            let app = app.clone();
            if !crate::windows::off_main(move || build_panel(&app, ts)) {
                let _ = SHOW_ON_LOAD_MS.compare_exchange(ts, 0, Ordering::SeqCst, Ordering::SeqCst);
            }
        }
    }
}

fn build_panel(app: &AppHandle, ts: i64) {
    let _one_at_a_time = BUILDING_PANEL.lock().unwrap_or_else(|e| e.into_inner());
    if app.get_webview_window(PANEL).is_some() {
        return;
    }
    SHOW_ON_LOAD_MS.store(ts, Ordering::SeqCst);
    if !build(app) {
        let _ = SHOW_ON_LOAD_MS.compare_exchange(ts, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

fn show(w: &WebviewWindow) {
    place(w);
    let _ = w.show();
    let _ = w.set_focus();
}

/// The menu bar icon's window and its screen, as AppKit lays them out.
#[cfg(target_os = "macos")]
fn icon_points(app: &AppHandle) -> Option<Anchor> {
    let tray = app.tray_by_id(crate::tray::ID)?;
    tray.with_inner_tray_icon(|t| {
        use objc2_app_kit::NSScreen;
        use objc2_foundation::NSRect;
        let mtm = objc2::MainThreadMarker::new()?;
        let window = t.ns_status_item()?.button(mtm)?.window()?;
        let screen = window.screen()?;
        // AppKit counts up from the main screen's bottom edge
        let main = NSScreen::screens(mtm).firstObject()?.frame();
        let flip = |r: NSRect| (r.origin.x, main.size.height - r.origin.y - r.size.height, r.size.width, r.size.height);
        Some(Anchor::Points { icon: flip(window.frame()), screen: flip(screen.frame()), work: flip(screen.visibleFrame()) })
    })
    .ok()
    .flatten()
}

fn hide(w: &WebviewWindow) {
    HIDDEN_MS.store(now_ms(), Ordering::SeqCst);
    let _ = w.hide();
}

/// Makes the panel's window, hidden; whether it was made.
fn build(app: &AppHandle) -> bool {
    let s = app.state::<AppState>().settings.read().unwrap().clone();
    let native = cfg!(target_os = "macos") || supports_mica();
    let mut b = WebviewWindowBuilder::new(app, PANEL, WebviewUrl::App("panel.html".into()))
        .title("AI Usage Tracker")
        .on_navigation(crate::windows::app_page)
        .inner_size(WIDTH, 420.0)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        // the system draws the shadow and rounds the corners only around its own material
        .shadow(native)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .accept_first_mouse(true)
        .theme(window_theme(&s))
        // shown before its webview exists, Windows reports the webview taking the focus as a blur
        .on_page_load(|w, p| {
            if p.event() == PageLoadEvent::Finished && SHOW_ON_LOAD_MS.swap(0, Ordering::SeqCst) != 0 {
                show(&w);
            }
        })
        .visible(false);
    if cfg!(target_os = "macos") {
        b = b.effects(EffectsBuilder::new().effect(Effect::Popover).state(EffectState::Active).radius(18.0).build());
    } else if supports_mica() {
        b = b.effects(EffectsBuilder::new().effect(Effect::Mica).build());
    }
    match b.build() {
        Ok(w) => {
            let win = w.clone();
            w.on_window_event(move |e| match e {
                tauri::WindowEvent::Focused(false) => hide(&win),
                // the page sizes the window to its modules; it stays against the icon
                tauri::WindowEvent::Resized(_) => place(&win),
                _ => {}
            });
            true
        }
        Err(e) => {
            log::error!("cannot create the panel: {e}");
            false
        }
    }
}

fn place(w: &WebviewWindow) {
    let Ok(size) = w.outer_size() else { return };
    let anchor = *ANCHOR.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(Anchor::Points { icon, screen, work }) = anchor {
        let scale = w.scale_factor().unwrap_or(1.0);
        let (x, y) = spot((size.width as f64 / scale, size.height as f64 / scale), Some(icon), screen, work, GAP);
        let _ = w.set_position(LogicalPosition::new(x, y));
        return;
    }
    let icon = match anchor {
        Some(Anchor::Pixels(r)) => Some(r),
        _ => None,
    };
    let monitors = w.available_monitors().unwrap_or_default();
    let monitor = icon
        .and_then(|(x, y, aw, ah)| {
            let (cx, cy) = (x + aw / 2.0, y + ah / 2.0);
            monitors.iter().find(|m| {
                let (p, s) = (m.position(), m.size());
                cx >= p.x as f64 && cx < p.x as f64 + s.width as f64 && cy >= p.y as f64 && cy < p.y as f64 + s.height as f64
            })
        })
        .cloned()
        .or_else(|| w.primary_monitor().ok().flatten());
    let Some(m) = monitor else { return };
    let (p, s, a) = (m.position(), m.size(), m.work_area());
    let screen = (p.x as f64, p.y as f64, s.width as f64, s.height as f64);
    let work = (a.position.x as f64, a.position.y as f64, a.size.width as f64, a.size.height as f64);
    let (x, y) = spot((size.width as f64, size.height as f64), icon, screen, work, (GAP * m.scale_factor()).round());
    let _ = w.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
}

/// The panel's top left: centred below an icon in the top half of its screen (macOS menu bar),
/// above one lower down, or top right without one; always `gap` inside the work area.
fn spot((pw, ph): (f64, f64), icon: Option<Area>, (_, sy, _, sh): Area, (left, top, ww, wh): Area, gap: f64) -> (f64, f64) {
    let (right, bottom) = (left + ww, top + wh);
    let (x, y) = match icon {
        Some((ax, ay, aw, ah)) => {
            let below = ay + ah / 2.0 < sy + sh / 2.0;
            (ax + aw / 2.0 - pw / 2.0, if below { ay + ah + gap } else { ay - ph - gap })
        }
        None => (right - pw - gap, top + gap),
    };
    (x.clamp(left + gap, (right - pw - gap).max(left + gap)), y.clamp(top + gap, (bottom - ph - gap).max(top + gap)))
}

pub fn apply_theme(app: &AppHandle, s: &crate::settings::Settings) {
    if let Some(w) = app.get_webview_window(PANEL) {
        let _ = w.set_theme(window_theme(s));
    }
}

#[derive(Serialize)]
pub struct PanelLimit {
    provider: Provider,
    limit_id: String,
    window: String,
    window_minutes: Option<i64>,
    used_pct: Option<f64>,
    state: LimitState,
    resets_at: Option<i64>,
    forecast: Option<Forecast>,
    /// The Codex or Claude account, while there are several.
    account: Option<String>,
    active: bool,
    blocked: bool,
}

#[derive(Serialize)]
pub struct PanelData {
    limits: Vec<PanelLimit>,
    /// Today, the last 7 and the last 30 days.
    usage: Option<[Usage; 3]>,
    /// The same periods for OpenCode alone; `None` while its source is off.
    opencode: Option<[Usage; 3]>,
    last_scan_ms: Option<i64>,
    scanning: bool,
    widget_visible: bool,
    update: Option<String>,
    providers: Vec<Provider>,
    /// Signed out of the tool the limits are read through, with no current reading left.
    signed_out: Vec<Provider>,
    /// Known accounts in order of first use, which numbers the unnamed ones.
    accounts: Vec<crate::commands::KnownAccount>,
    /// The followed caches, the soonest to run out first; empty while the feature is off.
    caches: Vec<crate::caches::Cache>,
    /// The refresh hook is in Claude Code's settings.
    cache_refresh: bool,
}

/// Everything the panel's modules show; the Menu bar page's preview reads it too.
#[tauri::command]
pub async fn panel_data(app: AppHandle) -> Result<PanelData, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let s = state.settings.read().unwrap().clone();
        let providers = crate::commands::enabled_providers(&s);
        let caches = crate::caches::followed(&state, &s, now_ms());
        let (limits, accounts) = {
            let store = state.db();
            let book = state.book.read().unwrap();
            // another account's limits show only in modules the user added for it
            let limits = analytics::limits_summary(&store, &book, now_ms(), &s.thresholds)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|l| l.active || l.account.is_some())
                .collect::<Vec<_>>();
            (limits, crate::commands::known_accounts_cached(&state, &store)?)
        };
        let live = |p: Provider| {
            let recent = |t: i64| now_ms() - t < analytics::LIVE_READING_MS;
            limits
                .iter()
                .any(|l| l.active && l.provider == p && l.used_pct.is_some() && matches!(l.state, LimitState::Fresh | LimitState::Behind) && l.observed_ms.is_some_and(recent))
        };
        let signed_out: Vec<Provider> = crate::capture::sign_ins(&app, &s).into_iter().filter(|&(p, st)| st == crate::capture::SignIn::Out && !live(p)).map(|(p, _)| p).collect();
        let limits = limits
            .into_iter()
            .filter(|l| providers.contains(&l.provider) && tile_window(&l.window))
            .map(|l| PanelLimit {
                provider: l.provider,
                limit_id: l.limit_id,
                window: l.window,
                window_minutes: l.window_minutes,
                used_pct: l.used_pct,
                state: l.state,
                resets_at: l.resets_at,
                forecast: l.forecast,
                account: l.account,
                active: l.active,
                blocked: l.blocked,
            })
            .collect();
        let mut order: Vec<Provider> = providers.into_iter().collect();
        order.sort_by_key(|p| p.as_str());
        let (usage, opencode) = crate::tray::usage(&app, &s).map_or((None, None), |(u, o)| (Some(u), o));
        // read scan status after the heavier DB reads to minimize the race window against `scan-finished`
        let (last_scan_ms, scanning) = {
            let st = state.status.lock().unwrap_or_else(|e| e.into_inner());
            (st.last_scan_ms, st.running)
        };
        Ok(PanelData {
            limits,
            usage,
            opencode,
            last_scan_ms,
            scanning,
            widget_visible: s.widget.visible,
            update: state.updates.lock().unwrap_or_else(|e| e.into_inner()).available.as_ref().map(|a| a.version.clone()),
            providers: order,
            signed_out,
            accounts,
            caches,
            cache_refresh: crate::refresh::installed(&state),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A module's button. Opening another window closes the panel; switches and rescans keep it.
#[tauri::command]
pub fn panel_action(app: AppHandle, window: WebviewWindow, action: String) -> Result<(), String> {
    if window.label() != PANEL {
        return Err("not_allowed".into());
    }
    match action.as_str() {
        "widget" | "rescan" => {
            handle_menu(&app, &format!("tray:{action}"));
            return Ok(());
        }
        "open" => show_main_at(&app, None),
        "settings" => show_main_at(&app, Some("settings")),
        "limits" => show_main_at(&app, Some("limits")),
        "cache" => show_main_at(&app, Some("cache")),
        "update" => handle_menu(&app, "tray:update"),
        "close" => {}
        _ => return Err("unknown_action".into()),
    }
    hide(&window);
    Ok(())
}

/// The windows a tile can show: the usual two, a plan's own when it has neither (Codex's 30 days,
/// an Antigravity day), and Claude's Fable week, which has a tile of its own. Other per-model
/// weeks stay out.
fn tile_window(w: &str) -> bool {
    matches!(w, "five_hour" | "one_day" | "seven_day" | "thirty_day" | "seven_day_fable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plans_own_window_reaches_the_tile() {
        assert!(["five_hour", "seven_day", "thirty_day", "one_day"].iter().all(|w| tile_window(w)));
        assert!(!tile_window("seven_day_opus") && !tile_window("seven_day_sonnet") && tile_window("seven_day_fable"));
    }

    #[test]
    fn the_panel_opens_against_the_icon_inside_its_screen() {
        let panel = (304.0, 420.0);
        // a screen above the main one, in points: macOS gives it negative coordinates
        let upper = (-204.0, -1080.0, 1920.0, 1080.0);
        let upper_work = (-204.0, -1056.0, 1920.0, 1056.0);
        assert_eq!(spot(panel, Some((1000.0, -1080.0, 30.0, 24.0)), upper, upper_work, 6.0), (863.0, -1050.0));
        assert_eq!(spot(panel, Some((1690.0, -1080.0, 20.0, 24.0)), upper, upper_work, 6.0), (1406.0, -1050.0), "kept inside near the edge");
        // a taskbar at the bottom: above the icon, clear of the taskbar
        let screen = (0.0, 0.0, 1920.0, 1080.0);
        let work = (0.0, 0.0, 1920.0, 1040.0);
        assert_eq!(spot(panel, Some((1700.0, 1048.0, 24.0, 24.0)), screen, work, 6.0), (1560.0, 614.0));
        assert_eq!(spot(panel, None, screen, work, 6.0), (1610.0, 6.0), "top right without an icon");
    }
}
