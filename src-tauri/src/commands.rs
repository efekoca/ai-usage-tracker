//! Commands return counts, costs and metadata only, never content; hidden project names are masked here.

use crate::settings::Settings;
use crate::state::{load_price_book, AppState, ScanStatus};
use crate::windows;
use crate::worker::Msg;
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tracker_core::analytics::{self, Filter, LimitState, LimitView, Period, Report};
use tracker_core::discovery::{self, Env, SourceId, SourceStatus};
use tracker_core::export::{self, Format, Granularity};
use tracker_core::insights;
use tracker_core::model::{Accuracy, Provider, Tool};
use tracker_core::pricing::{PriceBook, PricingFile};
use tracker_core::store::ProjectRow;

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Runs blocking SQLite or filesystem work off Tokio's async worker threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(err)?
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Serialize)]
pub struct AppInfo {
    version: String,
    data_dir: String,
    pricing_origin: String,
    pricing_updated_at: String,
    platform: &'static str,
    supports_mica: bool,
    accent_color: Option<String>,
    started_hidden: bool,
    reports_dir: String,
}

#[tauri::command]
pub fn app_info(app: AppHandle, state: State<AppState>) -> AppInfo {
    // both under the book's lock, taken before the origin's as the price list's writers do, so they
    // always describe the same list
    let (pricing_updated_at, pricing_origin) = {
        let book = state.book.read().unwrap();
        (book.file().updated_at.clone(), state.pricing_origin.read().unwrap().clone())
    };
    AppInfo {
        version: app.package_info().version.to_string(),
        data_dir: state.data_dir.to_string_lossy().into_owned(),
        pricing_origin,
        pricing_updated_at,
        platform: std::env::consts::OS,
        supports_mica: windows::supports_mica(),
        accent_color: windows::accent_color(),
        started_hidden: state.started_hidden,
        reports_dir: crate::pdf::default_dir(&app).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Settings {
    state.settings.read().unwrap().clone()
}

/// Commands that change state or reveal what settings hide answer only the allowed windows.
fn only_from(w: &WebviewWindow, allowed: &[&str]) -> Res<()> {
    if allowed.contains(&w.label()) { Ok(()) } else { Err("not_allowed".into()) }
}

fn main_only(w: &WebviewWindow) -> Res<()> {
    only_from(w, &[windows::MAIN])
}

fn valid_corner(corner: &str) -> bool {
    matches!(corner, "top-left" | "top-right" | "bottom-left" | "bottom-right")
}

fn place_widget_allowed(label: &str, remember: bool) -> bool {
    if remember {
        label == windows::MAIN
    } else {
        label == windows::MAIN || label == windows::WIDGET
    }
}

// Commands that lock the store or walk the filesystem run on blocking worker threads so neither
// the event loop nor Tokio's async workers are starved.
/// `base` is what the page saw; only what it changed from there is saved.
#[tauri::command]
pub async fn save_settings(app: AppHandle, window: WebviewWindow, settings: Settings, base: Option<Settings>) -> Res<Settings> {
    main_only(&window)?;
    blocking(move || {
        let state = app.state::<AppState>();
        save_settings_inner(&app, &state, |old| match base {
            Some(base) => old.with_changes(&base, &settings),
            None => settings,
        })
    })
    .await
}

/// `make` builds the new settings from the current ones while the store is locked.
fn save_settings_inner(app: &AppHandle, state: &AppState, make: impl FnOnce(&Settings) -> Settings) -> Res<Settings> {
    let store = state.db();
    let old = state.settings.read().unwrap().clone();
    let mut settings = make(&old);
    // capture changes only via set_capture (it edits files outside the app), the shortcut only
    // via set_hotkey (it must register first); a page's widget position can predate the last drag
    settings.capture = old.capture.clone();
    settings.known_sources = old.known_sources.clone();
    settings.enabled_later = old.enabled_later.clone();
    settings.widget.hotkey = old.widget.hotkey.clone();
    settings.widget.x = old.widget.x;
    settings.widget.y = old.widget.y;
    settings.widget.points = old.widget.points;
    settings.widget.anchor = old.widget.anchor.clone();
    // the system's login entry and the saved switch must agree: a refused change is said, and a
    // failed save takes the system's change back
    let autostart = old.autostart != settings.autostart;
    if autostart {
        // a copy run from the disk image has its own message
        windows::apply_autostart(settings.autostart, true).map_err(|e| if e == "app_not_installed" { e } else { "autostart_failed".to_owned() })?;
    }
    if let Err(e) = settings.save(&store) {
        if autostart {
            let _ = windows::apply_autostart(old.autostart, true);
        }
        return Err(e);
    }
    *state.settings.write().unwrap() = settings.clone();
    // under the store lock, as in `update_settings`, so an older save never writes its options last
    crate::capture::write_statusline_options(&state.data_dir, &settings);
    drop(store);

    if old.enabled_sources != settings.enabled_sources
        || serde_json::to_string(&old.extra_paths).ok() != serde_json::to_string(&settings.extra_paths).ok()
        || old.onboarded != settings.onboarded
    {
        state.worker.send(Msg::Reconfigure);
    }
    windows::apply_widget_settings(app, &settings);
    if old.theme != settings.theme {
        windows::apply_theme(app, &settings);
    }
    #[cfg(target_os = "macos")]
    if old.show_in_dock != settings.show_in_dock {
        windows::sync_dock(app);
    }
    if settings.onboarded && !old.onboarded {
        crate::capture::resume(app);
    } else if settings.onboarded && old.enabled_sources != settings.enabled_sources {
        crate::capture::wake_readers(app);
    }
    let _ = app.emit("settings-changed", &settings);
    crate::tray::refresh_soon();
    Ok(settings)
}

#[derive(Serialize)]
pub struct SourceInfo {
    #[serde(flatten)]
    status: SourceStatus,
    enabled: bool,
}

// walks every log folder, so it stays off the event loop and async workers
#[tauri::command]
pub async fn detect_sources(app: AppHandle) -> Res<Vec<SourceInfo>> {
    blocking(move || {
        let s = app.state::<AppState>().settings.read().unwrap().clone();
        Ok(discovery::detect(&Env::from_system(), &s.extra_paths)
            .into_iter()
            .map(|st| SourceInfo { enabled: s.enabled_sources.contains(&st.id), status: st })
            .collect())
    })
    .await
}

#[tauri::command]
pub fn scan_status(state: State<AppState>) -> ScanStatus {
    state.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[tauri::command]
pub fn rescan(window: WebviewWindow, state: State<AppState>) -> Res<()> {
    main_only(&window)?;
    state.worker.send(Msg::Scan);
    Ok(())
}

#[derive(Serialize)]
pub struct ParserWarning {
    path: String,
    parser: String,
    count: i64,
    last: String,
}

#[tauri::command]
pub async fn parser_warnings(window: WebviewWindow, app: AppHandle) -> Res<Vec<ParserWarning>> {
    main_only(&window)?;
    blocking(move || {
        let state = app.state::<AppState>();
        let hide = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let hidden: Vec<String> = if hide { Vec::new() } else { store.projects().map_err(err)?.into_iter().filter(|p| p.hidden).map(|p| tracker_core::sources::claude_code::encode_dir(&p.path)).filter(|e| !e.is_empty()).collect() };
        let rows = store.files_with_warnings().map_err(err)?;
        Ok(rows
            .into_iter()
            .map(|(path, parser, count, last)| ParserWarning { path: if hide || in_hidden_project(&path, &hidden) { mask_project_folder(&path) } else { path }, parser, count, last })
            .collect())
    })
    .await
}

/// Claude Code names each project's log folder after its path (`projects/-Users-me-app/…`).
fn mask_project_folder(path: &str) -> String {
    let mut after_projects = false;
    path.split_inclusive(['/', '\\'])
        .map(|part| {
            let name = part.trim_end_matches(['/', '\\']);
            let out = if after_projects { part.replacen(name, "…", 1) } else { part.to_owned() };
            after_projects = name.eq_ignore_ascii_case("projects");
            out
        })
        .collect()
}

/// A log in the folder of a hidden project (`hidden` holds their folder names), or of a folder
/// inside one: the name drops which characters it stood for, so a lookalike is masked too.
fn in_hidden_project(path: &str, hidden: &[String]) -> bool {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let Some(folder) = parts.iter().rposition(|p| p.eq_ignore_ascii_case("projects")).and_then(|at| parts.get(at + 1)) else { return false };
    hidden.iter().any(|h| folder.get(..h.len()).is_some_and(|head| head.eq_ignore_ascii_case(h)) && matches!(folder.as_bytes().get(h.len()), None | Some(b'-')))
}

fn mask_report(r: &mut Report, hide_all: bool) {
    for g in &mut r.by_project {
        if hide_all || g.hidden {
            g.label.clear();
            g.hidden = true;
        }
    }
}

fn mask_limits(v: &mut [LimitView], hide_all: bool) {
    for l in v {
        for p in &mut l.projects {
            if hide_all || p.hidden {
                p.name.clear();
                p.hidden = true;
            }
        }
    }
}

#[tauri::command]
pub async fn get_report(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<Report> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        let now = now_ms();
        let range = analytics::period_range(period, &chrono::Local, now, store.first_event_ms().map_err(err)?);
        let mut r = analytics::report(&store, &book, range, &filter.unwrap_or_default(), &chrono::Local, now).map_err(err)?;
        mask_report(&mut r, state.settings.read().unwrap().hide_project_names);
        Ok(r)
    })
    .await
}

pub(crate) fn enabled_providers(s: &Settings) -> HashSet<Provider> {
    let mut p = HashSet::new();
    for src in &s.enabled_sources {
        match src {
            SourceId::ClaudeCode | SourceId::Cowork | SourceId::ClaudeDesktop => {
                p.insert(Provider::Anthropic);
            }
            SourceId::Codex => {
                p.insert(Provider::OpenAI);
            }
            SourceId::Antigravity => {
                p.insert(Provider::Google);
            }
            // OpenCode counts toward no plan: its records do not say how a request was paid
            SourceId::ChatgptDesktop | SourceId::OpenCode => {}
        }
    }
    p
}

#[tauri::command]
pub async fn get_session_timeline(app: AppHandle, tool: Tool, session_id: String, from_ms: i64, to_ms: i64, filter: Option<Filter>) -> Res<insights::SessionTimeline> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        insights::session_timeline(&store, &book, tool, &session_id, from_ms, to_ms, &filter.unwrap_or_default()).map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn get_month_spend(app: AppHandle) -> Res<analytics::MonthSpend> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        analytics::month_spend(&store, &book, &chrono::Local, now_ms()).map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn get_project_details(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<analytics::ProjectDetails> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        let range = range_for(&store, period)?;
        analytics::project_details(&store, &book, range, &filter.unwrap_or_default(), &chrono::Local, now_ms()).map_err(err)
    })
    .await
}

/// Accounts worth switching to now (see `analytics::route`).
pub(crate) fn routes(state: &AppState) -> Res<Vec<analytics::Route>> {
    let settings = state.settings.read().unwrap().clone();
    let providers = enabled_providers(&settings);
    let views = analytics::limits_summary(&state.db(), &state.book.read().unwrap(), now_ms(), &settings.thresholds).map_err(err)?;
    let plans = tracker_core::plans::PlansFile::bundled();
    let plan_of = |p: tracker_core::model::Provider, account: Option<&str>, read: Option<&str>| {
        plans.account_plan(p, account.and_then(|a| settings.account_plans.get(a)).map(String::as_str), read, settings.plans.get(p.as_str()).map(String::as_str))
    };
    Ok(analytics::route_with(&views, &plan_of).into_iter().filter(|r| providers.contains(&r.provider)).collect())
}

#[tauri::command]
pub async fn account_routes(app: AppHandle) -> Res<Vec<analytics::Route>> {
    blocking(move || routes(&app.state::<AppState>())).await
}

#[tauri::command]
pub async fn get_limits(app: AppHandle) -> Res<Vec<LimitView>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let settings = state.settings.read().unwrap().clone();
        let store = state.db();
        let book = state.book.read().unwrap();
        let providers = enabled_providers(&settings);
        let mut v: Vec<LimitView> = analytics::limits_view(&store, &book, now_ms(), &settings.thresholds)
            .map_err(err)?
            .into_iter()
            .filter(|l| providers.contains(&l.provider))
            .collect();
        mask_limits(&mut v, settings.hide_project_names);
        Ok(v)
    })
    .await
}

/// Codex and Claude accounts, each provider's only while it has more than one.
#[tauri::command]
pub async fn get_accounts(app: AppHandle) -> Res<Vec<tracker_core::accounts::Account>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let providers = enabled_providers(&state.settings.read().unwrap());
        Ok(tracker_core::accounts::accounts(&state.db()).map_err(err)?.into_iter().filter(|a| providers.contains(&a.provider)).collect())
    })
    .await
}

/// A known account, by which the unnamed ones are numbered per provider.
#[derive(Clone, Serialize)]
pub struct KnownAccount {
    pub(crate) provider: Provider,
    pub(crate) id: String,
}

/// Every provider's known accounts in order of first use.
pub(crate) fn known_accounts(store: &tracker_core::store::Store) -> Result<Vec<KnownAccount>, String> {
    Ok(tracker_core::accounts::accounts(store).map_err(err)?.into_iter().filter_map(|a| Some(KnownAccount { provider: a.provider, id: a.id? })).collect())
}

/// Cached [`known_accounts`] keyed by SQLite's `change_token` so idle panel, widget and tray
/// refreshes skip repeated `accounts::accounts` scans.
pub(crate) fn known_accounts_cached(state: &AppState, store: &tracker_core::store::Store) -> Result<Vec<KnownAccount>, String> {
    let token = store.change_token().ok();
    if let Some(tok) = token {
        let cache = state.read_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached_tok, accounts)) = &cache.known_accounts
            && *cached_tok == tok
        {
            return Ok(accounts.clone());
        }
    }
    let accounts = known_accounts(store)?;
    if let Some(tok) = token {
        let mut cache = state.read_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.known_accounts = Some((tok, accounts.clone()));
    }
    Ok(accounts)
}

#[derive(Serialize)]
pub struct WidgetTool {
    tool: Tool,
    tokens: u64,
    cost_usd: f64,
    has_unpriced: bool,
}

#[derive(Serialize)]
pub struct WidgetLimit {
    provider: Provider,
    limit_id: String,
    window: String,
    window_minutes: Option<i64>,
    used_pct: Option<f64>,
    state: LimitState,
    accuracy: Accuracy,
    resets_at: Option<i64>,
    observed_ms: Option<i64>,
    /// The Codex or Claude account, while there are several.
    account: Option<String>,
    active: bool,
    blocked: bool,
}

#[derive(Serialize, Default)]
pub struct WidgetPeriod {
    tokens: u64,
    cost_usd: f64,
    has_unpriced: bool,
    tools: Vec<WidgetTool>,
}

#[derive(Serialize)]
pub struct WidgetData {
    today: WidgetPeriod,
    days7: WidgetPeriod,
    month1: WidgetPeriod,
    limits: Vec<WidgetLimit>,
    providers: Vec<Provider>,
    /// OpenCode's source is on and it was used in the last 30 days.
    opencode: bool,
    /// Known accounts in order of first use, which numbers the unnamed ones.
    accounts: Vec<KnownAccount>,
    updated_ms: i64,
    /// While the widget shows the cache time left: the followed cache that runs out first.
    cache: Option<WidgetCache>,
}

#[derive(Serialize)]
pub struct WidgetCache {
    /// Empty while project names are hidden.
    project: String,
    expires_ms: i64,
    ttl_ms: i64,
    /// How many more followed caches last.
    more: usize,
}

#[tauri::command]
pub async fn get_widget_data(app: AppHandle) -> Res<WidgetData> {
    blocking(move || {
        let state = app.state::<AppState>();
        let settings = state.settings.read().unwrap().clone();
        let now = now_ms();
        let caches = if settings.cache_widget { crate::caches::followed(&state, &settings, now) } else { Vec::new() };
        let providers = enabled_providers(&settings);
        let store = state.db();
        let book = state.book.read().unwrap();
        let limits = analytics::limits_summary(&store, &book, now, &settings.thresholds)
            .map_err(err)?
            .into_iter()
            .filter(|l| {
                (l.active || l.account.is_some())
                    && providers.contains(&l.provider)
                    && matches!(l.window.as_str(), "five_hour" | "one_day" | "seven_day" | "thirty_day" | "seven_day_fable")
            })
            .map(|l| WidgetLimit {
                provider: l.provider,
                limit_id: l.limit_id,
                window: l.window,
                window_minutes: l.window_minutes,
                used_pct: l.used_pct,
                state: l.state,
                accuracy: l.accuracy,
                resets_at: l.resets_at,
                observed_ms: l.observed_ms,
                account: l.account,
                active: l.active,
                blocked: l.blocked,
            })
            .collect();
        let accounts = known_accounts_cached(&state, &store)?;
        let opencode = settings.enabled_sources.contains(&SourceId::OpenCode);
        let shown = |t: Tool| t.provider().map_or(opencode, |p| providers.contains(&p));
        let mut provs: Vec<Provider> = providers.iter().copied().collect();
        provs.sort_by_key(|p| p.as_str());
        let tz = chrono::Local;
        let month_range = analytics::period_range(Period::Month1, &tz, now, None);
        let days7_from = analytics::period_range(Period::Days7, &tz, now, None).from_ms;
        let today_from = analytics::period_range(Period::Today, &tz, now, None).from_ms;
        let starts = [today_from, days7_from, month_range.from_ms];
        let mut periods = [WidgetPeriod::default(), WidgetPeriod::default(), WidgetPeriod::default()];
        let mut per: [std::collections::BTreeMap<&'static str, WidgetTool>; 3] = Default::default();
        store
            .for_each_event_between(month_range.from_ms, month_range.to_ms, |e| {
                if !shown(e.tool) {
                    return;
                }
                let cost = book.cost(&tracker_core::pricing::CostInput {
                    model: &e.model,
                    tokens: &e.tokens,
                    request_input: e.request_input,
                    web_search_requests: e.web_search,
                    speed: e.speed.as_deref(),
                    inference_geo: e.inference_geo.as_deref(),
                    ts_ms: Some(e.ts_ms),
                });
                let c = cost.map(|c| c.total()).unwrap_or(0.0);
                let unpriced = cost.is_none();
                let total = e.tokens.total();
                for i in 0..3 {
                    if e.ts_ms >= starts[i] {
                        periods[i].has_unpriced |= unpriced;
                        periods[i].tokens += total;
                        periods[i].cost_usd += c;
                        let t = per[i].entry(e.tool.as_str()).or_insert(WidgetTool { tool: e.tool, tokens: 0, cost_usd: 0.0, has_unpriced: false });
                        t.tokens += total;
                        t.cost_usd += c;
                        t.has_unpriced |= unpriced;
                    }
                }
            })
            .map_err(err)?;
        for (p, map) in periods.iter_mut().zip(per) {
            p.tools = map.into_values().collect();
        }
        let [today, days7, month1] = periods;
        Ok(WidgetData {
            today,
            days7,
            opencode: month1.tools.iter().any(|t| t.tool == Tool::OpenCode && t.tokens > 0),
            month1,
            limits,
            providers: provs,
            accounts,
            updated_ms: state.status.lock().unwrap_or_else(|e| e.into_inner()).last_scan_ms.unwrap_or(now),
            cache: caches.first().map(|c| WidgetCache { project: c.project.clone(), expires_ms: c.expires_ms, ttl_ms: c.ttl_ms, more: caches.len() - 1 }),
        })
    })
    .await
}

#[tauri::command]
pub async fn list_projects(app: AppHandle) -> Res<Vec<ProjectRow>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let hide = state.settings.read().unwrap().hide_project_names;
        let mut v = state.db().projects().map_err(err)?;
        for p in &mut v {
            if hide || p.hidden {
                p.name.clear();
                p.path.clear();
                p.hidden = true;
            }
        }
        Ok(v)
    })
    .await
}

/// Unmasked: the settings screen is where the user chooses what to hide.
#[tauri::command]
pub async fn list_projects_for_settings(window: WebviewWindow, app: AppHandle) -> Res<Vec<ProjectRow>> {
    main_only(&window)?;
    blocking(move || app.state::<AppState>().db().projects().map_err(err)).await
}

#[tauri::command]
pub async fn set_project_hidden(window: WebviewWindow, app: AppHandle, id: i64, hidden: bool) -> Res<()> {
    main_only(&window)?;
    blocking(move || {
        app.state::<AppState>().db().set_project_hidden(id, hidden).map_err(err)?;
        crate::tray::refresh_soon();
        let _ = app.emit("data-changed", ());
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn list_models(app: AppHandle) -> Res<Vec<String>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let mut st = store.conn().prepare("SELECT DISTINCT model FROM usage_event ORDER BY model").map_err(err)?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)
    })
    .await
}

#[derive(Serialize)]
pub struct BaseRates {
    id: String,
    #[serde(flatten)]
    rates: tracker_core::pricing::Rates,
}

#[derive(Serialize)]
pub struct PricingInfo {
    file: PricingFile,
    origin: String,
    /// The list the user's prices sit on, so the page can tell their own prices apart.
    base: Vec<BaseRates>,
    status: crate::prices::PriceStatus,
    /// The build names a repository to fetch newer lists from.
    can_update: bool,
}

/// Each price as it is today: a dated price that took over shows, and saving it unchanged is no edit.
#[tauri::command]
pub fn get_pricing(state: State<AppState>) -> PricingInfo {
    let now = now_ms();
    // the book first: a price list being taken holds it while it writes the new list to disk
    let book = state.book.read().unwrap();
    let base = tracker_core::pricing::shown_on(&crate::state::price_base(&state.data_dir), now).models.into_iter().map(|m| BaseRates { id: m.id, rates: m.rates }).collect();
    PricingInfo {
        file: tracker_core::pricing::shown_on(book.file(), now),
        origin: state.pricing_origin.read().unwrap().clone(),
        base,
        status: state.prices.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        can_update: crate::updates::prices_url().is_some(),
    }
}

/// Fetches the shared price list now; `true` when prices changed.
#[tauri::command]
pub async fn check_prices(window: WebviewWindow, app: AppHandle) -> Res<bool> {
    main_only(&window)?;
    crate::prices::check(&app).await
}

/// OpenCode catalog prices of the models in `models` the price list does not know.
#[tauri::command]
pub fn catalog_prices(state: State<AppState>, models: Vec<String>) -> Vec<tracker_core::pricing::ModelPrice> {
    state.book.read().unwrap().catalog_entries(models.iter().map(String::as_str))
}

/// Keeps only what differs from the newest list, so every other price follows later lists.
#[tauri::command]
pub async fn save_pricing(window: WebviewWindow, app: AppHandle, file: PricingFile) -> Res<()> {
    main_only(&window)?;
    blocking(move || {
        let state = app.state::<AppState>();
        // held from reading the list underneath to taking the new book, as a price list being taken does
        let mut held = state.book.write().unwrap();
        let base = crate::state::price_base(&state.data_dir);
        let json = serde_json::to_string_pretty(&tracker_core::pricing::user_changes(file, &base)).map_err(err)?;
        let book = PriceBook::from_user_json(&json, &base).map_err(err)?.with_catalog(crate::state::opencode_catalog()); // validate before writing
        export::write_atomically(&state.user_pricing_path(), |f| std::io::Write::write_all(f, json.as_bytes()).map_err(|e| e.to_string()))?;
        *held = book;
        *state.pricing_origin.write().unwrap() = "user".into();
        state.bump_price_gen();
        drop(held);
        let _ = app.emit("data-changed", ());
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn reset_pricing(window: WebviewWindow, app: AppHandle) -> Res<()> {
    main_only(&window)?;
    blocking(move || {
        let state = app.state::<AppState>();
        let mut held = state.book.write().unwrap();
        let p = state.user_pricing_path();
        if p.exists() {
            std::fs::remove_file(&p).map_err(err)?;
        }
        let (book, origin) = load_price_book(&state.data_dir);
        *held = book;
        *state.pricing_origin.write().unwrap() = origin;
        state.bump_price_gen();
        drop(held);
        let _ = app.emit("data-changed", ());
        Ok(())
    })
    .await
}

pub const PLANS_JSON: &str = tracker_core::plans::DEFAULT_PLANS_JSON;

#[tauri::command]
pub fn get_plans() -> serde_json::Value {
    serde_json::from_str(PLANS_JSON).unwrap_or(serde_json::Value::Null)
}

// The file work below runs off the async workers, which other commands' replies need.
#[tauri::command]
pub async fn export_data(
    window: WebviewWindow,
    app: AppHandle,
    path: PathBuf,
    period: Period,
    filter: Option<Filter>,
    granularity: Granularity,
    format: Format,
) -> Res<usize> {
    main_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let hide = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let book = state.book.read().unwrap();
        let range = analytics::period_range(period, &chrono::Local, now_ms(), store.first_event_ms().map_err(err)?);
        crate::pdf::not_the_archive(&store, &path)?;
        export::write_atomically(&path, |f| {
            // UTF-8 BOM so Excel opens Turkish characters correctly
            if format != Format::Json {
                std::io::Write::write_all(f, b"\xEF\xBB\xBF").map_err(err)?;
            }
            export::export(&store, &book, range, &filter.unwrap_or_default(), &chrono::Local, granularity, format, hide, f).map_err(err)
        })
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn backup_database(window: WebviewWindow, app: AppHandle, path: PathBuf) -> Res<()> {
    main_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        crate::pdf::not_the_archive(&store, &path)?;
        store.backup_to(&path).map_err(err)
    })
    .await
    .map_err(err)?
}

#[derive(Serialize)]
pub struct ImportResult {
    events: usize,
    limits: usize,
}

#[tauri::command]
pub async fn import_database(window: WebviewWindow, app: AppHandle, path: PathBuf) -> Res<ImportResult> {
    main_only(&window)?;
    let epoch = app.state::<AppState>().capture.wipes.load(Ordering::SeqCst);
    let worker = app.clone();
    let (events, limits) = tauri::async_runtime::spawn_blocking(move || {
        let state = worker.state::<AppState>();
        let _writing = state.writer_read();
        if state.capture.wipes.load(Ordering::SeqCst) != epoch || !state.settings.read().unwrap().onboarded {
            return Err("discarded".into());
        }
        let mut db = state.db();
        let merged = db.merge_from(&path).map_err(|e| match e {
            tracker_core::rusqlite::Error::InvalidQuery => "not_an_archive".to_string(),
            tracker_core::rusqlite::Error::InvalidPath(_) => "import_is_archive".to_string(),
            e if tracker_core::store::is_newer_archive(&e) => "backup_newer".to_string(),
            e => e.to_string(),
        })?;
        if let Err(e) = tracker_core::accounts::resolve(&mut db) {
            log::warn!("accounts not resolved after import: {e}");
        }
        state.clear_read_cache();
        Ok::<_, String>(merged)
    })
    .await
    .map_err(err)??;
    let _ = app.emit("data-changed", ());
    Ok(ImportResult { events, limits })
}

/// Returns to onboarding so nothing is re-imported until the user confirms sources again.
/// Async and off the async workers: waiting for a running scan or limit read must not block the window.
#[tauri::command]
pub async fn wipe_all_data(window: WebviewWindow, app: AppHandle) -> Res<Vec<String>> {
    main_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || wipe_all(&app)).await.map_err(err)?
}

/// The folders it could not empty, so the first setup can say so; they never hold it up.
fn wipe_all(app: &AppHandle) -> Res<Vec<String>> {
    let state = app.state::<AppState>();
    if let Err(e) = crate::capture::pause(app) {
        crate::capture::resume(app);
        return Err(err(e));
    }
    let wiped = (|| {
        let _writers = state.writers.write().unwrap_or_else(|e| e.into_inner());
        // stop any receiver started by a concurrent writer before `_writers` was taken
        crate::capture::stop_receiver(app);
        // the record files first: one that cannot be deleted leaves the archive as it was, as a
        // file left behind would be read back in after the first setup
        delete_capture_records(&state.data_dir).map_err(|_| "wipe_files_failed".to_owned())?;
        let s = {
            let store = state.db();
            let mut s = state.settings.read().unwrap().clone();
            s.onboarded = false;
            // they mark days and project IDs of the use that is deleted
            s.markers.clear();
            s.project_budgets.clear();
            // with the data in one transaction: the archive is never emptied while scans stay on
            store
                .wipe_data_and(|db| {
                    s.save_raw(db)?;
                    crate::pdf::forget(db)
                })
                .map_err(err)?;
            *state.settings.write().unwrap() = s.clone();
            s
        };
        crate::refresh::forget(&state);
        crate::resume::forget(&state);
        crate::handoff::forget(&state);
        crate::opener::forget(&state);
        crate::alerts::forget(&state.data_dir);
        crate::caches::forget();
        state.clear_read_cache();
        Ok::<_, String>(s)
    })();
    let s = match wiped {
        Ok(s) => s,
        Err(e) => {
            if state.settings.read().unwrap().onboarded {
                crate::capture::resume(app);
            }
            return Err(e);
        }
    };
    state.worker.send(Msg::Reconfigure);
    // onboarding starts over: the widget hides and the tray drops the old limits
    crate::windows::apply_widget_settings(app, &s);
    crate::tray::refresh_soon();
    let _ = app.emit("settings-changed", &s);
    let _ = app.emit("data-changed", ());
    Ok(leftovers(&state.data_dir))
}

/// Folders that still hold records of the deleted use after "Delete all data", in the data folder
/// and the copies an MSIX app writes into. A waiting hook's own files go away by themselves.
fn leftovers(data_dir: &std::path::Path) -> Vec<String> {
    const RECORDS: [&str; 6] = ["prompt-", "woke-", "took-", "unasked-", "stopped-", "resumed-"];
    let mut left = Vec::new();
    for dir in std::iter::once(data_dir.to_owned()).chain(crate::capture::package_data_dirs(data_dir)) {
        // one that cannot be read counts too: that is when files are left behind
        let there = |p: &std::path::Path| p.try_exists().unwrap_or(true);
        let refresh = dir.join("refresh");
        let records = match std::fs::read_dir(&refresh) {
            Ok(entries) => entries.flatten().any(|e| RECORDS.iter().any(|p| e.file_name().to_string_lossy().starts_with(p))),
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        };
        let told = |name: &str| (dir.join(name), there(&dir.join(name)));
        for (path, there) in [(dir.join("handoff"), there(&dir.join("handoff"))), (refresh, records), told("unused-told.json"), told("cache-told.json")] {
            if there {
                left.push(path.to_string_lossy().into_owned());
            }
        }
    }
    left
}

/// The status-line records, also the copies a Claude Code started from an MSIX app writes into.
fn delete_capture_records(data_dir: &std::path::Path) -> Res<()> {
    let mut left = Ok(());
    for dir in std::iter::once(data_dir.to_owned()).chain(crate::capture::package_data_dirs(data_dir)) {
        if let Err(e) = tracker_core::capture::statusline::delete_records(&dir) {
            log::warn!("could not delete the status-line records in {}: {e}", dir.display());
            left = Err(e.to_string());
        }
    }
    left
}

#[tauri::command]
pub fn open_data_folder(window: WebviewWindow, state: State<AppState>) -> Res<()> {
    main_only(&window)?;
    crate::open_path(&state.data_dir).map_err(err)
}

/// What to type in a terminal to print the usage and limits as JSON.
#[tauri::command]
pub fn cli_command() -> Res<String> {
    Ok(crate::cli::terminal_command(&crate::app_path()?))
}

#[tauri::command]
pub fn open_url(window: WebviewWindow, url: String) -> Res<()> {
    main_only(&window)?;
    if !url.starts_with("https://") {
        return Err("only https links can be opened".into());
    }
    crate::open_link(&url).map_err(err)
}

#[tauri::command]
pub fn open_main(window: WebviewWindow, app: AppHandle) -> Res<()> {
    only_from(&window, &[windows::WIDGET, windows::MAIN])?;
    windows::show_main(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_widget_visible(window: WebviewWindow, app: AppHandle, visible: bool) -> Res<()> {
    main_only(&window)?;
    blocking(move || {
        let state = app.state::<AppState>();
        save_settings_inner(&app, &state, |old| {
            let mut s = old.clone();
            s.widget.visible = visible;
            s
        })
        .map(|_| ())
    })
    .await
}

#[tauri::command]
pub async fn list_fonts(app: AppHandle) -> Vec<String> {
    tauri::async_runtime::spawn_blocking(move || crate::fonts::installed_families(&app)).await.unwrap_or_default()
}

/// `remember` makes `corner` the anchor the widget keeps while resizing.
#[tauri::command]
pub async fn place_widget(window: WebviewWindow, app: AppHandle, corner: String, remember: Option<bool>) -> Res<()> {
    let remember = remember.unwrap_or(true);
    if !place_widget_allowed(window.label(), remember) {
        return Err("not_allowed".into());
    }
    if !valid_corner(&corner) {
        return Err("invalid_corner".into());
    }
    blocking(move || {
        if let Some(w) = tauri::Manager::get_webview_window(&app, windows::WIDGET) {
            windows::place_widget(&w, &corner);
        }
        let state = app.state::<AppState>();
        if remember && (state.settings.read().unwrap().widget.anchor != corner || windows::drag_pending()) {
            let s = state.update_settings(|s| windows::pick_corner(s, &corner))?;
            let _ = app.emit("settings-changed", &s);
        }
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct TrayPreview {
    title: String,
    /// Each item's own text in `items` and in the catalog; empty when it has no value.
    parts: Vec<String>,
    catalog: Vec<String>,
    /// The badge the icon would draw; `None` keeps the app icon.
    icon: Option<TrayBadge>,
}

#[derive(Serialize)]
pub struct TrayBadge {
    /// The percent; empty for a logo.
    text: String,
    /// The logo's tool; empty for the percent.
    logo: &'static str,
    /// `#rrggbb` of the square and the mark; a dial on macOS has no square, and none at all while macOS tints it.
    bg: String,
    fg: String,
    /// The dial's filled share, 0–1.
    dial: Option<f64>,
    /// The reading is behind: the icon is drawn at this opacity.
    opacity: f64,
}

/// What the text next to the tray icon would show with `tray`, before it is saved.
#[tauri::command]
pub async fn tray_preview(app: AppHandle, tray: crate::settings::TraySettings) -> Res<TrayPreview> {
    blocking(move || {
        let mut tray = tray;
        tray.normalize();
        let s = app.state::<AppState>().settings.read().unwrap().clone();
        let readings = crate::tray::readings(&app, &s).unwrap_or_default();
        let icon = crate::tray::badge(&s, &tray, &crate::tray::current_limits(&readings)).map(|b| {
            let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
            let (bg, fg) = crate::tray::colors(&b);
            let opacity = if b.behind { crate::tray::BEHIND_ALPHA } else { 1.0 };
            match b.mark {
                crate::tray::Mark::Number(text) => TrayBadge { text, logo: "", bg: hex(bg), fg: hex(fg), dial: None, opacity },
                crate::tray::Mark::Logo(logo) => TrayBadge { text: String::new(), logo, bg: hex(bg), fg: hex(fg), dial: None, opacity },
                crate::tray::Mark::Dial(used) => {
                    let tinted = crate::tray::is_template(&b);
                    TrayBadge {
                        text: String::new(),
                        logo: "",
                        bg: if crate::tray::dial_on_square(&b) { hex(crate::tray::NAVY) } else { String::new() },
                        fg: if tinted { String::new() } else { hex(crate::tray::arc_color(b.level)) },
                        dial: Some(used),
                        opacity,
                    }
                }
            }
        });
        let mut data = crate::tray::data(&app, &s, &tray, readings);
        // the catalog shows every kind's value
        if data.usage.is_none() {
            (data.usage, data.opencode) = crate::tray::usage(&app, &s).map_or((None, None), |(u, o)| (Some(u), o));
        }
        let f = crate::tray::format(&s, &tray);
        // catalog chips carry their own names
        let bare = crate::settings::TraySettings { label: "none".into(), ..tray.clone() };
        let g = crate::tray::format(&s, &bare);
        Ok(TrayPreview {
            // as in the menu bar, where Windows has no room for text
            title: if cfg!(windows) { String::new() } else { crate::tray::with_cache(if tray.title { f.title(&data) } else { String::new() }, crate::tray::cache_title(&app, &s, now_ms()).as_deref()) },
            parts: tray.items.iter().map(|i| f.part(i, &data).unwrap_or_default()).collect(),
            catalog: crate::settings::tray_catalog().iter().map(|i| g.part(i, &data).unwrap_or_default()).collect(),
            icon,
        })
    })
    .await
}

#[tauri::command]
pub fn widget_menu(window: WebviewWindow, app: AppHandle) -> Res<()> {
    only_from(&window, &[windows::WIDGET])?;
    windows::popup_widget_menu(&app);
    Ok(())
}

/// Async: finding a CLI can run `--version` on each install, which must not block the UI thread.
#[tauri::command]
pub async fn capture_status(app: AppHandle) -> Res<crate::capture::CaptureStatus> {
    tauri::async_runtime::spawn_blocking(move || crate::capture::status(&app)).await.map_err(err)
}

/// Async: enabling Codex runs one limit read (up to ~20 s) and must not block the UI thread.
#[tauri::command]
pub async fn set_capture(window: WebviewWindow, app: AppHandle, kind: String, enabled: bool) -> Res<String> {
    main_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || crate::capture::set(&app, &kind, enabled)).await.map_err(err)?
}

#[tauri::command]
pub async fn set_read_interval(window: WebviewWindow, app: AppHandle, kind: String, minutes: u64) -> Res<Settings> {
    main_only(&window)?;
    blocking(move || crate::capture::set_interval(&app, &kind, minutes)).await
}

#[tauri::command]
pub async fn install_cli(window: WebviewWindow, app: AppHandle, kind: String) -> Res<String> {
    main_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || crate::capture::install_cli(&app, &kind)).await.map_err(err)?
}

#[tauri::command]
pub fn quit_app(window: WebviewWindow, app: AppHandle, state: State<AppState>) {
    if main_only(&window).is_err() {
        return;
    }
    state.quitting.store(true, Ordering::SeqCst);
    state.worker.send(Msg::Shutdown);
    app.exit(0);
}


// Insight commands are async so long ranges never block the window's event loop.

fn range_for(store: &tracker_core::store::Store, period: Period) -> Res<analytics::Range> {
    Ok(analytics::period_range(period, &chrono::Local, now_ms(), store.first_event_ms().map_err(err)?))
}

#[tauri::command]
pub async fn get_sessions(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<insights::Sessions> {
    blocking(move || {
        let state = app.state::<AppState>();
        let hide_all = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let book = state.book.read().unwrap();
        let mut r = insights::sessions(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default()).map_err(err)?;
        for s in &mut r.sessions {
            if hide_all || s.hidden {
                s.project.clear();
                s.hidden = true;
            }
        }
        Ok(r)
    })
    .await
}

#[tauri::command]
pub async fn starting_loads(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<Vec<insights::StartingLoad>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let hide_all = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let book = state.book.read().unwrap();
        let mut loads = insights::starting_loads(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default()).map_err(err)?;
        for l in &mut loads {
            if hide_all || l.hidden {
                l.project.clear();
                l.hidden = true;
            }
        }
        Ok(loads)
    })
    .await
}

/// The turns that began in the period, each with what it set off and cost.
#[tauri::command]
pub async fn turn_costs(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<tracker_core::turns::Turns> {
    blocking(move || {
        let state = app.state::<AppState>();
        let hide_all = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let book = state.book.read().unwrap();
        let mut out = tracker_core::turns::turns(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default()).map_err(err)?;
        for t in &mut out.turns {
            if hide_all || t.hidden {
                t.project.clear();
                t.hidden = true;
            }
        }
        Ok(out)
    })
    .await
}

/// A marker with the use before and after it.
#[derive(Debug, Serialize)]
pub struct MarkerView {
    id: String,
    at_ms: i64,
    label: String,
    project_id: Option<i64>,
    /// The project's name; empty while it is hidden, or gone from the archive.
    project: String,
    project_hidden: bool,
    /// The project it was narrowed to is not in the archive any more, so nothing is compared.
    project_gone: bool,
    tool: Option<String>,
    days: u32,
    #[serde(flatten)]
    use_: insights::Experiment,
}

/// Every marker the user set, the latest first, each with the days before it against the days
/// after, as far as they have passed.
#[tauri::command]
pub async fn experiments(app: AppHandle) -> Res<Vec<MarkerView>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (markers, hide_all) = {
            let s = state.settings.read().unwrap();
            (s.markers.clone(), s.hide_project_names)
        };
        let projects = state.db().projects().map_err(err)?;
        let now = now_ms();
        markers
            .into_iter()
            .map(|m| {
                // the archive is taken for one marker at a time, so other pages are not held up by a long list
                let store = state.db();
                let book = state.book.read().unwrap();
                // the same folder however a tool spells it
                let same = |a: &str, b: &str| tracker_core::store::normalize_project_path(a) == tracker_core::store::normalize_project_path(b);
                let project = m.project_id.and_then(|id| projects.iter().find(|p| p.id == id && m.project_path.as_ref().is_none_or(|path| same(path, &p.path))));
                let gone = m.project_id.is_some() && project.is_none();
                let hidden = project.is_some_and(|p| hide_all || p.hidden);
                // a project that is gone is narrowed to an id no request has
                let projects_wanted = if gone { vec![i64::MIN] } else { m.project_id.into_iter().collect() };
                let filter = Filter { tools: m.tool.as_deref().and_then(Tool::parse).into_iter().collect(), projects: projects_wanted, ..Default::default() };
                let use_ = insights::experiment(&store, &book, m.at_ms, m.days, now, &filter, &chrono::Local).map_err(err)?;
                Ok(MarkerView {
                    id: m.id,
                    at_ms: m.at_ms,
                    label: m.label,
                    project_id: m.project_id,
                    project: project.filter(|_| !hidden).map(|p| p.name.clone()).unwrap_or_default(),
                    project_hidden: hidden,
                    project_gone: gone,
                    tool: m.tool,
                    days: m.days,
                    use_,
                })
            })
            .collect()
    })
    .await
}

#[tauri::command]
pub async fn compare_models(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<insights::ModelCompare> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        insights::compare_models(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default()).map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn context_stats(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<insights::ContextStats> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        insights::context_stats(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default(), &chrono::Local).map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn get_time_series(
    window: WebviewWindow,
    app: AppHandle,
    kind: analytics::TimeSeriesKind,
    from_ms: i64,
    to_ms: i64,
    filter: Option<Filter>,
    shift_days: Option<u64>,
) -> Res<analytics::TimeSeries> {
    main_only(&window)?;
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        let base = analytics::Range { from_ms, to_ms };
        if let Some(days) = shift_days.filter(|&d| d > 0) {
            let res = analytics::TimeResolution::for_span(base.to_ms.saturating_sub(base.from_ms));
            let shifted = analytics::shift_range_back_days(base, days, &chrono::Local);
            analytics::time_series_with_resolution(&store, &book, kind, shifted, Some(res), &filter.unwrap_or_default(), &chrono::Local).map_err(err)
        } else {
            analytics::time_series(&store, &book, kind, base, &filter.unwrap_or_default(), &chrono::Local).map_err(err)
        }
    })
    .await
}

/// Without a period, the last 30 days. A period is cut to the days that have begun since the
/// archive's first request, so a plan is not counted for days nothing could have been logged.
#[tauri::command]
pub async fn plan_value(app: AppHandle, period: Option<Period>) -> Res<insights::PlanValue> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        let mut range = range_for(&store, period.unwrap_or(Period::Month1))?;
        if period.is_some() {
            let tz = chrono::Local;
            let day_of = |ms: i64| analytics::start_of_day(&tz, analytics::local_date(&tz, ms));
            let tomorrow = analytics::start_of_day(&tz, analytics::local_date(&tz, now_ms()) + chrono::Days::new(1));
            if let Some(first) = store.first_event_ms().map_err(err)? {
                range.from_ms = range.from_ms.max(day_of(first));
            }
            range.to_ms = range.to_ms.min(tomorrow).max(range.from_ms);
        }
        insights::plan_value(&store, &book, range, &chrono::Local).map_err(err)
    })
    .await
}

/// Writes a summary card the page drew. Only PNG data to a `.png` path, so the page cannot
/// write anything else.
#[tauri::command]
pub async fn save_image(window: WebviewWindow, app: AppHandle, path: PathBuf, bytes: Vec<u8>) -> Res<()> {
    main_only(&window)?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("not_png".into());
    }
    blocking(move || {
        export::write_atomically(&path, |f| std::io::Write::write_all(f, &bytes).map_err(err))?;
        *app.state::<AppState>().last_image.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
        Ok(())
    })
    .await
}

#[derive(serde::Deserialize)]
pub struct NamedImage {
    name: String,
    bytes: Vec<u8>,
}

/// Writes several cards into `dir`. A name is a plain `.png` file name, and a file already there is
/// kept: the new one gets a free name next to it. Returns the paths written.
#[tauri::command]
pub async fn save_images(window: WebviewWindow, app: AppHandle, dir: PathBuf, images: Vec<NamedImage>) -> Res<Vec<PathBuf>> {
    main_only(&window)?;
    let plain = |n: &str| std::path::Path::new(n).file_name().is_some_and(|f| f == n) && !n.starts_with('.') && n.to_ascii_lowercase().ends_with(".png");
    if images.iter().any(|i| !plain(&i.name) || !i.bytes.starts_with(b"\x89PNG\r\n\x1a\n")) {
        return Err("not_png".into());
    }
    blocking(move || {
        if !dir.is_dir() {
            return Err("not_png".into());
        }
        let mut written = Vec::new();
        for i in images {
            written.push(write_new(&dir, &i.name, &i.bytes)?);
        }
        *app.state::<AppState>().last_image.lock().unwrap_or_else(|e| e.into_inner()) = written.first().cloned();
        Ok(written)
    })
    .await
}

/// Writes `bytes` to `name` in `dir`, or to `name (2)`, `name (3)`… when that is taken. The name is
/// given to a finished file, and only if nothing has it, so neither a crash nor a file that appears
/// meanwhile can cost an image.
fn write_new(dir: &std::path::Path, name: &str, bytes: &[u8]) -> Res<PathBuf> {
    use std::io::{ErrorKind, Write};
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let named = |n: u32| dir.join(if n == 1 { name.to_owned() } else { format!("{stem} ({n}).{ext}") });
    let mut draft = tempfile::Builder::new();
    draft.prefix(".card-").suffix(".tmp");
    // the rights of any file the user saves, not a temporary file's private ones
    #[cfg(unix)]
    draft.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut tmp = draft.tempfile_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(bytes).and_then(|_| tmp.as_file().sync_all()).map_err(|e| e.to_string())?;
    let mut n = 1;
    loop {
        match tmp.persist_noclobber(named(n)) {
            Ok(_) => return Ok(named(n)),
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                tmp = e.file;
                n += 1;
            }
            Err(_) => break,
        }
    }
    // FAT disks and some network shares cannot refuse to replace, so the name is claimed first
    loop {
        let path = named(n);
        n += 1;
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        };
        // the file is this call's own, so a failed write leaves no half image behind
        if let Err(e) = f.write_all(bytes).and_then(|_| f.sync_all()) {
            drop(f);
            let _ = std::fs::remove_file(&path);
            return Err(e.to_string());
        }
        return Ok(path);
    }
}

/// Puts a card on the clipboard as an image. The clipboard stays open for the app's lifetime: on
/// Linux the image is served from it until another app takes the clipboard.
#[tauri::command]
pub async fn copy_image(window: WebviewWindow, bytes: Vec<u8>) -> Res<()> {
    main_only(&window)?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("not_png".into());
    }
    blocking(move || {
        static CLIPBOARD: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let image = tauri::image::Image::from_bytes(&bytes).map_err(err)?;
        let mut slot = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(err)?);
        }
        let data = arboard::ImageData { width: image.width() as usize, height: image.height() as usize, bytes: image.rgba().into() };
        slot.as_mut().expect("set above").set_image(data).map_err(err)
    })
    .await
}

#[derive(Serialize)]
pub struct Earlier {
    totals: analytics::Totals,
    /// The archive reaches back to the start of the earlier period, so its totals are whole.
    covered: bool,
}

/// The totals of `previous` (the day, week, month or year before `current`), cut to the part of
/// `current` that has passed, so a period still running compares with the same stretch before it.
#[tauri::command]
pub async fn earlier_totals(app: AppHandle, current: Period, previous: Period) -> Res<Earlier> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        let tz = chrono::Local;
        let (cur, prev) = (range_for(&store, current)?, range_for(&store, previous)?);
        let range = cur.cut_like(prev, &tz, now_ms());
        let covered = store.first_event_ms().map_err(err)?.is_some_and(|f| analytics::start_of_day(&tz, analytics::local_date(&tz, f)) <= prev.from_ms);
        Ok(Earlier { totals: analytics::totals_in(&store, &book, range, &Filter::default()).map_err(err)?, covered })
    })
    .await
}

/// Opens only the card this app saved last, never an arbitrary path.
#[tauri::command]
pub fn open_last_image(window: WebviewWindow, state: State<AppState>) -> Res<()> {
    main_only(&window)?;
    let path = state.last_image.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("no image yet")?;
    crate::open_path(&path).map_err(err)
}

/// `from` and `to` are inclusive local days.
#[tauri::command]
pub async fn export_report(window: WebviewWindow, app: AppHandle, from: String, to: String, path: PathBuf) -> Res<()> {
    main_only(&window)?;
    // "Open" hands the file to the system, which would run it under another extension
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return Err("not_pdf".into());
    }
    // rendering blocks for seconds while the report page calls async commands of its own
    let handle = app.clone();
    let out = path.clone();
    tauri::async_runtime::spawn_blocking(move || crate::pdf::render(&handle, &from, &to, &out)).await.map_err(err)??;
    *app.state::<AppState>().last_report.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
    Ok(())
}

/// `!ok`: the page's data failed, so the export fails instead of printing the error page.
#[tauri::command]
pub fn report_ready(window: WebviewWindow, state: State<AppState>, ok: bool) {
    if window.label() != crate::pdf::LABEL {
        return;
    }
    if let Some(tx) = state.report_ready.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = tx.send(ok);
    }
}

/// Opens only the PDF this app saved last, never an arbitrary path.
#[tauri::command]
pub fn open_last_report(window: WebviewWindow, state: State<AppState>) -> Res<()> {
    main_only(&window)?;
    let path = state.last_report.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("no report yet")?;
    crate::open_path(&path).map_err(err)
}

#[tauri::command]
pub async fn get_branches(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<insights::Branches> {
    blocking(move || {
        let state = app.state::<AppState>();
        let hide_all = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let book = state.book.read().unwrap();
        let mut r = insights::branches(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default()).map_err(err)?;
        for b in &mut r.rows {
            if hide_all || b.hidden {
                b.project.clear();
                b.hidden = true;
                // a branch name can say as much as the project's (a client, a feature)
                b.branch_hidden = b.branch.take().is_some();
            }
        }
        Ok(r)
    })
    .await
}

#[tauri::command]
pub async fn get_agents_tools(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<insights::AgentsTools> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        insights::agents_tools(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default()).map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn get_subagent_cache(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<insights::SubagentCache> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        insights::subagent_cache(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default(), &chrono::Local).map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn get_cache_misses(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<insights::CacheMisses> {
    blocking(move || {
        let state = app.state::<AppState>();
        let hide_all = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let book = state.book.read().unwrap();
        let mut r = insights::cache_misses(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default(), &chrono::Local).map_err(err)?;
        for p in &mut r.projects {
            // a branch name can tell the project too
            if hide_all || p.hidden {
                p.project.clear();
                p.hidden = true;
                p.events.iter_mut().for_each(|e| e.branch = None);
            }
        }
        Ok(r)
    })
    .await
}

#[tauri::command]
pub async fn get_tips(app: AppHandle, period: Period, filter: Option<Filter>) -> Res<tracker_core::tips::Tips> {
    blocking(move || {
        let state = app.state::<AppState>();
        let store = state.db();
        let book = state.book.read().unwrap();
        tracker_core::tips::tips(&store, &book, range_for(&store, period)?, &filter.unwrap_or_default()).map_err(err)
    })
    .await
}

#[derive(Serialize)]
pub struct LimitHistoryView {
    history: tracker_core::history::LimitHistory,
    advice: Vec<tracker_core::history::PlanAdvice>,
}

/// Claude reports "max" for both Max plans, so only "pro" is taken from its readings.
fn detected_plan(store: &tracker_core::store::Store, provider: Provider, plans: &tracker_core::plans::PlansFile) -> Option<String> {
    let newest = store.latest_limits().ok()?.into_iter().filter(|s| s.provider == provider && s.plan.is_some()).max_by_key(|s| s.ts_ms)?;
    let plan = newest.plan?;
    match provider {
        Provider::OpenAI => plans.plans(provider).iter().find(|d| tracker_core::plans::fits(provider, &d.id, &plan)).map(|p| p.id.clone()),
        // "max" stands for Max 5x and Ultra alike; "ultra" only for Ultra
        Provider::Anthropic => match plan.as_str() {
            "pro" => Some(plan),
            "ultra" => Some("max20x".into()),
            _ => None,
        },
        Provider::Google => None,
    }
}

/// A Claude weekly window of the last two weeks that started again days early while one Claude account is known.
#[tauri::command]
pub async fn early_restart(app: AppHandle) -> Res<Option<tracker_core::history::EarlyRestart>> {
    blocking(move || {
        const DAYS: i64 = 14;
        let state = app.state::<AppState>();
        let store = state.db();
        let now = now_ms();
        let history = tracker_core::history::limit_history(&store, now, DAYS).map_err(err)?;
        Ok(tracker_core::history::early_restart(&history, Provider::Anthropic, now - DAYS * 86_400_000))
    })
    .await
}

#[tauri::command]
pub async fn get_limit_history(app: AppHandle, days: Option<i64>) -> Res<LimitHistoryView> {
    blocking(move || {
        let state = app.state::<AppState>();
        let settings = state.settings.read().unwrap().clone();
        let providers = enabled_providers(&settings);
        let store = state.db();
        let book = state.book.read().unwrap();
        let now = now_ms();
        // "All history" (3650 days or more) reaches back to the first reading, however old
        let days = match days.unwrap_or(56) {
            d if d >= 3650 => 36_500,
            d => d.clamp(1, 3660),
        };
        let accounts = tracker_core::accounts::accounts(&store).map_err(err)?;
        let several = accounts.iter().map(|a| a.provider).collect();
        let mut history = tracker_core::history::limit_history_with(&store, now, days, &several).map_err(err)?;
        history.series.retain(|s| providers.contains(&s.provider));
        // the advice reads its own period, which is the shown one unless another range was picked
        let advice_history = if days == tracker_core::history::ADVICE_DAYS {
            None
        } else {
            Some(tracker_core::history::limit_history_with(&store, now, tracker_core::history::ADVICE_DAYS, &several).map_err(err)?)
        };
        tracker_core::history::add_local_usage(&mut history, &store, &book).map_err(err)?;
        let advice_history = advice_history.as_ref().unwrap_or(&history);
        let plans = tracker_core::plans::PlansFile::bundled();
        // a provider whose plans have no limit windows never reports readings to advise on
        let mut ordered: Vec<Provider> =
            providers.into_iter().filter(|p| plans.plans(*p).iter().any(|d| !d.windows.is_empty())).collect();
        ordered.sort();
        let mut advice = Vec::new();
        for p in ordered {
            let chosen = settings.plans.get(p.as_str()).filter(|id| !id.is_empty()).map(String::as_str);
            let several: Vec<(&str, Option<&str>, bool)> =
                accounts.iter().filter(|a| a.provider == p).filter_map(|a| Some((a.id.as_deref()?, a.read_plan.as_deref(), a.active))).collect();
            if several.is_empty() {
                let detected = if chosen.is_none() { detected_plan(&store, p, &plans) } else { None };
                let mut a = tracker_core::history::plan_advice(advice_history, p, chosen.or(detected.as_deref()), &plans, now);
                a.detected = detected.is_some();
                advice.push(a);
                continue;
            }
            for (id, read, active) in several {
                let own = settings.account_plans.get(id).map(String::as_str).filter(|own| plans.find(p, own).is_some());
                let plan = plans.account_plan(p, own, read, chosen);
                let mut a = tracker_core::history::account_advice(advice_history, p, id, plan.as_deref(), &plans, now);
                // another account not read in the advice period is not in use
                if a.observed_days == 0 && !active {
                    continue;
                }
                a.detected = own.is_none() && plan.is_some() && plan.as_deref() != chosen;
                advice.push(a);
            }
        }
        Ok(LimitHistoryView { history, advice })
    })
    .await
}

#[derive(Serialize)]
pub struct HotkeyStatus {
    hotkey: String,
    error: Option<String>,
    /// The desktop owns the shortcut (Wayland portal) and may have assigned other keys.
    desktop: bool,
}

#[tauri::command]
pub fn hotkey_status(state: State<AppState>) -> HotkeyStatus {
    #[cfg(target_os = "linux")]
    let desktop = crate::portal_shortcut::active();
    #[cfg(not(target_os = "linux"))]
    let desktop = false;
    HotkeyStatus { hotkey: state.settings.read().unwrap().widget.hotkey.clone(), error: state.hotkey_error.lock().unwrap_or_else(|e| e.into_inner()).clone(), desktop }
}

/// Empty clears the shortcut; one owned by another program is refused and the old one restored.
#[tauri::command]
pub async fn set_hotkey(window: WebviewWindow, app: AppHandle, hotkey: String) -> Res<HotkeyStatus> {
    main_only(&window)?;
    blocking(move || {
        let hotkey: String = hotkey.trim().chars().take(64).collect();
        let state = app.state::<AppState>();
        let old = state.settings.read().unwrap().widget.hotkey.clone();
        if let Err(e) = crate::hotkey::apply(&app, &hotkey, true) {
            let _ = crate::hotkey::apply(&app, &old, true);
            return Err(e);
        }
        // the system has the new shortcut: a setting that could not be saved takes it back
        let s = match state.update_settings(|s| s.widget.hotkey = hotkey) {
            Ok(s) => s,
            Err(e) => {
                let _ = crate::hotkey::apply(&app, &old, true);
                return Err(e);
            }
        };
        let _ = app.emit("settings-changed", &s);
        crate::tray::refresh_soon();
        Ok(hotkey_status(state))
    })
    .await
}

#[tauri::command]
pub fn update_status(app: AppHandle) -> crate::updates::UpdateStatus {
    crate::updates::status(&app)
}

#[tauri::command]
pub async fn check_update(window: WebviewWindow, app: AppHandle) -> Res<crate::updates::UpdateStatus> {
    main_only(&window)?;
    crate::updates::check(&app).await
}

/// On a Mac it waits until the user answers whether the app may send notifications.
#[tauri::command]
pub async fn test_notification(window: WebviewWindow, app: AppHandle, state: State<'_, AppState>) -> Res<crate::alerts::Sent> {
    main_only(&window)?;
    let s = state.settings.read().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || crate::alerts::test(&app, &s)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_update(window: WebviewWindow, app: AppHandle) -> Res<()> {
    main_only(&window)?;
    crate::updates::install(&app).await
}

#[tauri::command]
pub async fn get_day_detail(app: AppHandle, date: String, filter: Option<Filter>) -> Res<insights::DayDetail> {
    let date = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(err)?;
    blocking(move || {
        let state = app.state::<AppState>();
        let hide_all = state.settings.read().unwrap().hide_project_names;
        let store = state.db();
        let book = state.book.read().unwrap();
        let mut d = insights::day_detail(&store, &book, date, &filter.unwrap_or_default(), &chrono::Local).map_err(err)?;
        for g in &mut d.by_project {
            if hide_all || g.hidden {
                g.label.clear();
                g.hidden = true;
            }
        }
        Ok(d)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_wipe_left_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        assert!(leftovers(d).is_empty());
        std::fs::create_dir(d.join("refresh")).unwrap();
        std::fs::write(d.join("refresh").join("state.json"), b"{}").unwrap();
        assert!(leftovers(d).is_empty());
        std::fs::write(d.join("refresh").join("prompt-1"), b"").unwrap();
        std::fs::create_dir(d.join("handoff")).unwrap();
        let name = |p: &str| d.join(p).to_string_lossy().into_owned();
        assert_eq!(leftovers(d), [name("handoff"), name("refresh")]);
        std::fs::write(d.join("cache-told.json"), b"{}").unwrap();
        assert_eq!(leftovers(d), [name("handoff"), name("refresh"), name("cache-told.json")], "the cache notices' record too");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_counts_as_left() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("data");
        std::fs::create_dir_all(d.join("refresh")).unwrap();
        let mode = |p: &std::path::Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        mode(&d.join("refresh"), 0o000);
        let refresh = leftovers(&d);
        mode(&d.join("refresh"), 0o755);
        mode(&d, 0o000);
        let all = leftovers(&d);
        mode(&d, 0o755);
        let name = |p: &str| d.join(p).to_string_lossy().into_owned();
        assert_eq!((refresh, all), (vec![name("refresh")], vec![name("handoff"), name("refresh"), name("unused-told.json"), name("cache-told.json")]));
    }

    #[test]
    fn a_card_saved_next_to_one_of_the_same_name_gets_a_free_name() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        assert_eq!(write_new(dir.path(), "AI-Usage_2026.png", b"first").unwrap(), at("AI-Usage_2026.png"));
        std::fs::write(at("AI-Usage_2026 (2).png"), b"other app").unwrap();
        assert_eq!(write_new(dir.path(), "AI-Usage_2026.png", b"second").unwrap(), at("AI-Usage_2026 (3).png"));
        let read = |name: &str| std::fs::read(at(name)).unwrap();
        assert_eq!((read("AI-Usage_2026.png"), read("AI-Usage_2026 (2).png"), read("AI-Usage_2026 (3).png")), (b"first".to_vec(), b"other app".to_vec(), b"second".to_vec()));
    }

    #[test]
    fn a_card_is_never_written_over_a_file_that_appears_at_its_name() {
        let dir = tempfile::tempdir().unwrap();
        // another writer claims the first name between two saves; the name is taken when the file is created
        let file = dir.path().join("card.png");
        std::fs::write(&file, b"theirs").unwrap();
        let path = write_new(dir.path(), "card.png", b"ours").unwrap();
        assert_eq!((std::fs::read(&file).unwrap(), path), (b"theirs".to_vec(), dir.path().join("card (2).png")));
        assert!(write_new(&dir.path().join("missing"), "card.png", b"ours").is_err(), "a folder that is gone is an error, not a loop");
    }

    #[test]
    fn only_a_finished_card_gets_its_name() {
        let dir = tempfile::tempdir().unwrap();
        // what a save that was killed leaves behind: a draft, and no half image under the name
        std::fs::write(dir.path().join(".card-killed.tmp"), b"\x89PNG").unwrap();
        let path = write_new(dir.path(), "card.png", b"whole").unwrap();
        assert_eq!((path, std::fs::read(dir.path().join("card.png")).unwrap()), (dir.path().join("card.png"), b"whole".to_vec()), "the name is free for the next try");
        let drafts = std::fs::read_dir(dir.path()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".tmp")).count();
        assert_eq!(drafts, 1, "a save leaves no draft of its own");
    }

    #[cfg(unix)]
    #[test]
    fn a_card_has_the_rights_of_any_saved_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.png");
        std::fs::write(&other, b"x").unwrap();
        let card = write_new(dir.path(), "card.png", b"x").unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode();
        assert_eq!(mode(&card), mode(&other));
    }

    #[test]
    fn a_hidden_project_name_stays_out_of_log_paths() {
        assert_eq!(
            mask_project_folder("/Users/me/.claude/projects/-Users-me-secret-app/0199-sess/subagents/agent-a.jsonl"),
            "/Users/me/.claude/projects/…/0199-sess/subagents/agent-a.jsonl"
        );
        assert_eq!(mask_project_folder(r"C:\Users\me\.claude\projects\C--Work-secret\s.jsonl"), r"C:\Users\me\.claude\projects\…\s.jsonl");
        assert_eq!(mask_project_folder("/Users/me/.codex/sessions/2026/10/rollout-1.jsonl"), "/Users/me/.codex/sessions/2026/10/rollout-1.jsonl");
        assert_eq!(mask_project_folder("/Users/me/.claude/Projects/-Users-me-app/s.jsonl"), "/Users/me/.claude/Projects/…/s.jsonl");
    }

    #[test]
    fn a_project_hidden_on_its_own_keeps_its_log_folder_out_of_warnings() {
        let hidden = [tracker_core::sources::claude_code::encode_dir("/Users/me/secret")];
        let log = |folder: &str| format!("/Users/me/.claude/projects/{folder}/s.jsonl");
        assert!(in_hidden_project(&log("-Users-me-secret"), &hidden));
        assert!(in_hidden_project(&log("-users-me-secret-api"), &hidden), "a folder inside it");
        assert!(!in_hidden_project(&log("-Users-me-secretary"), &hidden));
        assert!(!in_hidden_project(&log("-Users-me-app"), &hidden));
        assert!(!in_hidden_project("/Users/me/.codex/sessions/2026/10/rollout-1.jsonl", &hidden));
        assert!(in_hidden_project(r"C:\Users\me\.claude\projects\-Users-me-secret\s.jsonl", &hidden));
    }

    #[test]
    fn place_widget_checks_window_label_and_corner() {
        for c in ["top-left", "top-right", "bottom-left", "bottom-right"] {
            assert!(valid_corner(c), "{c}");
        }
        for bad in ["", "center", "TOP-LEFT", "top-left ", "bottom", "left"] {
            assert!(!valid_corner(bad), "{bad}");
        }
        assert!(place_widget_allowed(windows::MAIN, true));
        assert!(!place_widget_allowed(windows::WIDGET, true));
        assert!(!place_widget_allowed(crate::panel::PANEL, true));
        assert!(place_widget_allowed(windows::MAIN, false));
        assert!(place_widget_allowed(windows::WIDGET, false));
        assert!(!place_widget_allowed(crate::panel::PANEL, false));
        assert!(!place_widget_allowed(crate::pdf::LABEL, false));
    }
}
