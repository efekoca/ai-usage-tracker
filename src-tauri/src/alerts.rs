//! System notifications when a limit in use passes the warning threshold, fills up, and starts
//! again after filling, when a weekly limit is about to reset with much of it unused, when the
//! monthly budget gets close or is exceeded, when a signed-out CLI leaves the limits unread, and
//! shortly before Claude Code's cache runs out. Clicking one opens the page it is about.

use crate::caches::Cache;
use crate::capture::SignIn;
use crate::settings::{NotifySettings, Settings};
use crate::tray_text::{name, shown_value, Format, Reading};
use chrono::TimeZone;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Manager};
use tracker_core::analytics::LIVE_READING_MS;
use tracker_core::capture::handoff::Agent;
use tracker_core::model::Provider;

/// Readings round their reset time differently; a larger move is a window that started again.
const MOVED_SECS: i64 = 15 * 60;

static SEEN: LazyLock<Mutex<HashMap<Limit, Seen>>> = LazyLock::new(Default::default);
static BUDGET: Mutex<Option<BudgetSeen>> = Mutex::new(None);
static SIGNED_OUT: LazyLock<Mutex<HashSet<Provider>>> = LazyLock::new(Default::default);
/// When the cache already told about runs out; read from disk on first use, as a restart inside a
/// cache's last minutes (an update, a relaunch) would otherwise tell it again.
static CACHE_TOLD: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);
/// The reset of each week already told to be largely unused; read from disk on first use, as a
/// start in a week's last hours would otherwise tell it again.
static UNUSED_TOLD: Mutex<Option<HashMap<Limit, i64>>> = Mutex::new(None);
/// A week with this much left this close to its reset is told about, while there is time to use it.
const UNUSED_LEFT_PCT: f64 = 30.0;
const UNUSED_LEAD_S: i64 = 12 * 3600;
/// An older reading may miss use from elsewhere (the web, a phone, another computer).
const UNUSED_READING_MS: i64 = 24 * 3600 * 1000;

/// The budget sums the whole month, so it is checked only every few minutes.
const BUDGET_EVERY_MS: i64 = 5 * 60_000;
const BUDGET_CLOSE_PCT: f64 = 80.0;

/// What became of a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Sent {
    Shown,
    /// The user did not allow the app's notifications (macOS) or turned them off (Windows).
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Denied,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Limit {
    provider: Provider,
    pool: String,
    window: String,
    /// Each account's limits are followed apart, so switching accounts is not a reset.
    account: Option<String>,
}

impl Limit {
    fn tag(&self) -> String {
        match self.account.as_deref().filter(|a| !a.is_empty()) {
            Some(account) => {
                let short: String = account.chars().take(8).collect();
                format!("{}-{}-{}-{}", self.provider.as_str(), self.pool, self.window, short)
            }
            None => format!("{}-{}-{}", self.provider.as_str(), self.pool, self.window),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Below,
    Close,
    Full,
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    /// The highest step already told in this window.
    step: Step,
    resets_at: Option<i64>,
    /// The share in the last reading of this window.
    used: f64,
}

struct BudgetSeen {
    month: String,
    step: Step,
    budget_usd: f64,
    checked_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
struct BudgetAlert {
    over: bool,
    used_pct: f64,
    spent_usd: f64,
    budget_usd: f64,
    projected_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
enum Alert {
    Close { limit: Limit, used: f64, fills_at_ms: Option<i64>, resets_at: Option<i64> },
    Full { limit: Limit, resets_at: Option<i64> },
    Reset { limit: Limit, was_full: bool },
}

impl Alert {
    fn limit(&self) -> &Limit {
        match self {
            Alert::Close { limit, .. } | Alert::Full { limit, .. } | Alert::Reset { limit, .. } => limit,
        }
    }
}

/// Moves on with each [`forget`], so a check that read its readings before it changes nothing.
static FORGOTTEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Taken before the readings are read and handed to [`check`].
pub(crate) fn epoch() -> u64 {
    FORGOTTEN.load(std::sync::atomic::Ordering::SeqCst)
}

/// After "Delete all data" nothing seen before is told about later.
pub(crate) fn forget(data_dir: &std::path::Path) {
    FORGOTTEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *BUDGET.lock().unwrap_or_else(|e| e.into_inner()) = None;
    SIGNED_OUT.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *CACHE_TOLD.lock().unwrap_or_else(|e| e.into_inner()) = Some(HashMap::new());
    *UNUSED_TOLD.lock().unwrap_or_else(|e| e.into_inner()) = Some(HashMap::new());
    let _ = std::fs::remove_file(unused_file(data_dir));
    let _ = std::fs::remove_file(cache_file(data_dir));
}

fn cache_file(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("cache-told.json")
}

/// Only caches still running are kept.
fn load_cache_told(data_dir: &std::path::Path, now_ms: i64) -> HashMap<String, i64> {
    let told: HashMap<String, i64> = std::fs::read(cache_file(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    told.into_iter().filter(|(_, at)| *at > now_ms).collect()
}

fn unused_file(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("unused-told.json")
}

fn load_unused(data_dir: &std::path::Path) -> HashMap<Limit, i64> {
    let rows: Vec<(Provider, String, String, Option<String>, i64)> = std::fs::read(unused_file(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    rows.into_iter().map(|(provider, pool, window, account, at)| (Limit { provider, pool, window, account }, at)).collect()
}

/// Only weeks still running are kept.
fn save_unused(data_dir: &std::path::Path, told: &HashMap<Limit, i64>, now_ms: i64) {
    let rows: Vec<_> = told.iter().filter(|(_, at)| **at * 1000 > now_ms).map(|(l, at)| (l.provider, &l.pool, &l.window, &l.account, *at)).collect();
    if let Ok(bytes) = serde_json::to_vec(&rows) {
        let _ = std::fs::write(unused_file(data_dir), bytes);
    }
}

pub(crate) fn check(app: &AppHandle, s: &Settings, readings: &[Reading], caches: &[Cache], epoch: u64) {
    // readings from before "Delete all data" would fill what it emptied again
    if !s.onboarded || epoch != self::epoch() {
        return;
    }
    let n = &s.notify;
    let early_at = match n.early.as_str() {
        "high" => s.widget.high_at,
        "off" => f64::INFINITY,
        _ => s.widget.warn_at,
    };
    // every limit is followed even while its notifications are off, so turning them on never
    // reports what happened before
    let now_ms = chrono::Utc::now().timestamp_millis();
    let providers = crate::commands::enabled_providers(s);
    // checked again under each lock: a wipe that lands meanwhile empties it after this check
    let alerts = {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if epoch != self::epoch() {
            return;
        }
        // a source switched off is no longer followed: turned on again, its limits only record first
        seen.retain(|l, _| providers.contains(&l.provider));
        changes(&mut seen, readings, early_at, now_ms / 1000)
    };
    let budget = budget(app, s, now_ms, epoch);
    let live = |p| readings.iter().any(|r| r.active && r.provider == p && r.observed_ms.is_some_and(|t| now_ms - t < LIVE_READING_MS));
    let sign_ins = crate::capture::sign_ins(app, s);
    let signed_out = {
        let mut seen = SIGNED_OUT.lock().unwrap_or_else(|e| e.into_inner());
        if epoch != self::epoch() {
            return;
        }
        newly_out(&mut seen, &sign_ins, live)
    };
    // a cache refreshed by itself, or on its way to it, is not told about
    let caches: Vec<Cache> = caches.iter().filter(|c| !(c.auto && !c.auto_capped && (c.refreshable || c.refreshing))).cloned().collect();
    let cache = {
        let mut told = CACHE_TOLD.lock().unwrap_or_else(|e| e.into_inner());
        if epoch != self::epoch() {
            return;
        }
        let data_dir = &app.state::<crate::state::AppState>().data_dir;
        let told = told.get_or_insert_with(|| load_cache_told(data_dir, now_ms));
        let due = cache_due(told, &caches, now_ms);
        if !due.is_empty()
            && let Ok(bytes) = serde_json::to_vec(&*told)
        {
            let _ = std::fs::write(cache_file(data_dir), bytes);
        }
        due
    };
    let unused = {
        let mut told = UNUSED_TOLD.lock().unwrap_or_else(|e| e.into_inner());
        if epoch != self::epoch() {
            return;
        }
        let data_dir = &app.state::<crate::state::AppState>().data_dir;
        let told = told.get_or_insert_with(|| load_unused(data_dir));
        let due = unused_due(told, readings, now_ms);
        if !due.is_empty() {
            save_unused(data_dir, told, now_ms);
        }
        due
    };
    if !n.enabled {
        return;
    }
    let f = crate::tray::format(s, &s.tray);
    // which account to switch to is worked out only when the account in use fills; a full Fable
    // week only asks for another model
    let fills = |a: &Alert| matches!(a, Alert::Full { limit, .. } if limit.window != "seven_day_fable");
    let routes = if s.account_router && n.route && alerts.iter().any(fills) {
        crate::commands::routes(&app.state::<crate::state::AppState>()).unwrap_or_default()
    } else {
        Vec::new()
    };
    let names = if routes.is_empty() { Default::default() } else { crate::tray::account_tags(app, s) };
    let switch = |a: &Alert| match a {
        Alert::Full { limit, .. } if fills(a) => routes.iter().find(|r| r.provider == limit.provider).map(|r| route_text(r, &names, f.tr)),
        _ => None,
    };
    for a in alerts.iter() {
        let hint = switch(a);
        if wanted(a, n) {
            let (title, body) = text(a, &f);
            log::info!("limit notification: {}", a.limit().tag());
            let body = hint.map_or(body.clone(), |h| [body, h].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" "));
            send(app, &a.limit().tag(), &title, &body, |_| {});
        } else if let Some(h) = hint {
            // the full limit's own notification is off, but the way out is still worth telling
            let (title, _) = text(a, &f);
            log::info!("account suggestion: {}", a.limit().tag());
            send(app, &format!("route-{}", a.limit().provider.as_str()), &title, &h, |_| {});
        }
    }
    for (l, used, at) in unused.into_iter().filter(|_| n.unused) {
        let (title, body) = unused_text(&l, used, at, &f);
        log::info!("unused week notification: {}", l.tag());
        send(app, &format!("unused-{}", l.tag()), &title, &body, |_| {});
    }
    if let Some(b) = budget.filter(|_| n.budget) {
        let (title, body) = budget_text(&b, &f);
        log::info!("budget notification");
        send(app, "budget", &title, &body, |_| {});
    }
    for p in signed_out.into_iter().filter(|_| n.sign_in) {
        let (title, body) = sign_in_text(p, f.tr);
        log::info!("sign-in notification: {}", p.as_str());
        send(app, &format!("signin-{}", p.as_str()), &title, &body, |_| {});
    }
    for (c, minutes) in cache.into_iter().filter(|_| s.cache_timer && n.cache) {
        let (title, body) = cache_text(c, minutes, f.tr);
        log::info!("cache notification");
        let refresh = [(REFRESH, refresh_label(f.tr))];
        let buttons: &[(&str, &str)] = if c.refreshable { &refresh } else { &[] };
        let (data_dir, id, expires) = (app.state::<crate::state::AppState>().data_dir.clone(), c.session_id.clone(), c.expires_ms);
        send_with(app, &format!("cache-{}", c.session_id), &title, &body, buttons, move |sent| {
            // one the system did not take is told again while there is time
            if matches!(sent, Sent::Failed) {
                untell_cache(&data_dir, &id, expires, epoch);
            }
        });
    }
}

/// Only the record this notification made: a late answer must not take back a newer expiry told
/// meanwhile, nor write a record again after "Delete all data".
fn untell_cache(data_dir: &std::path::Path, session_id: &str, expires_ms: i64, epoch: u64) {
    let mut told = CACHE_TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if epoch == self::epoch()
        && let Some(told) = told.as_mut()
        && told.get(session_id) == Some(&expires_ms)
        && told.remove(session_id).is_some()
        && let Ok(bytes) = serde_json::to_vec(&*told)
    {
        let _ = std::fs::write(cache_file(data_dir), bytes);
    }
}

/// The weekly limits of the accounts in use with much left shortly before they reset, each week
/// once. A reading with use after it, or an old one, could leave out what was used meanwhile.
fn unused_due(told: &mut HashMap<Limit, i64>, readings: &[Reading], now_ms: i64) -> Vec<(Limit, f64, i64)> {
    let now = now_ms / 1000;
    let mut due = Vec::new();
    for r in readings.iter().filter(|r| r.active && r.window == "seven_day" && !r.behind && r.observed_ms.is_some_and(|t| now_ms - t <= UNUSED_READING_MS)) {
        let Some(at) = r.resets_at.filter(|at| *at > now && *at - now <= UNUSED_LEAD_S) else { continue };
        let limit = Limit { provider: r.provider, pool: r.pool.clone(), window: r.window.clone(), account: r.account.clone() };
        // a reset time read a little differently is the same week
        if 100.0 - r.used < UNUSED_LEFT_PCT || told.get(&limit).is_some_and(|was| (was - at).abs() <= MOVED_SECS) {
            continue;
        }
        told.insert(limit.clone(), at);
        due.push((limit, r.used, at));
    }
    due
}

fn unused_text<Tz: TimeZone>(l: &Limit, used: f64, at: i64, f: &Format<'_, Tz>) -> (String, String) {
    let (left, who) = (shown_value(used, true), name(l.provider, &l.pool, f.tr));
    let hours = ((at - f.now_ms / 1000 + 1800) / 3600).max(1);
    let clock = f.clock(at).unwrap_or_default();
    if f.tr {
        (format!("{who} haftalık limit: %{left} kullanılmadı"), format!("{hours} saat sonra ({clock}) sıfırlanacak. Kalan kısım sonraki haftaya geçmez."))
    } else {
        let unit = if hours == 1 { "hour" } else { "hours" };
        (format!("{who} weekly limit: {left}% unused"), format!("It resets in {hours} {unit} ({clock}). What is left does not carry over."))
    }
}

/// Each cache is told once, when its time left drops to a minute of a five-minute cache or five
/// of an hour's: still time to continue. Returns those due with their minutes left.
fn cache_due<'a>(told: &mut HashMap<String, i64>, caches: &'a [Cache], now_ms: i64) -> Vec<(&'a Cache, i64)> {
    // a conversation that ran out is forgotten
    told.retain(|id, _| caches.iter().any(|c| &c.session_id == id));
    let mut due = Vec::new();
    for c in caches {
        let lead = if c.ttl_ms <= 5 * 60_000 { 60_000 } else { 5 * 60_000 };
        let left = c.expires_ms - now_ms;
        if left <= 0 || left > lead || told.get(&c.session_id) == Some(&c.expires_ms) {
            continue;
        }
        told.insert(c.session_id.clone(), c.expires_ms);
        due.push((c, (left + 59_999) / 60_000));
    }
    due
}

fn cache_text(c: &Cache, minutes: i64, tr: bool) -> (String, String) {
    let title = match (tr, minutes) {
        (true, _) => format!("Önbellek {minutes} dakika sonra silinecek"),
        (false, 1) => "Cache runs out in 1 minute".into(),
        (false, _) => format!("Cache runs out in {minutes} minutes"),
    };
    (title, crate::caches::label(c, tr).unwrap_or_else(|| "Claude Code".into()))
}

/// Unlike a limit, a sign-out is told at the first read after a start too: it is something to do
/// now. It is told again only after a read that worked, so a read that failed some other way in
/// between changes nothing.
fn newly_out(seen: &mut HashSet<Provider>, states: &[(Provider, SignIn)], live: impl Fn(Provider) -> bool) -> Vec<Provider> {
    let mut new = Vec::new();
    for &(p, state) in states {
        match state {
            SignIn::Clear => {
                seen.remove(&p);
            }
            SignIn::Out if !live(p) && seen.insert(p) => new.push(p),
            _ => {}
        }
    }
    new
}

fn route_text(r: &tracker_core::analytics::Route, names: &HashMap<String, String>, tr: bool) -> String {
    let to = names.get(&r.to).map_or(r.to.as_str(), String::as_str);
    let pct = |v: f64| {
        let v = shown_value(v, false);
        if tr { format!("%{v}") } else { format!("{v}%") }
    };
    // requests after its reading, or a reading over a day old: the figures are the reading's, not today's
    match (r.renewed, r.behind, tr) {
        (true, _, true) => format!("“{to}” ile devam edin: haftalık limiti sıfırlandı."),
        (true, _, false) => format!("Continue with “{to}”: its week has started again."),
        (false, false, true) => match r.five_hour {
            Some(five) => format!("“{to}” ile devam edin: haftalık {}, 5 saatlik {} dolu.", pct(r.seven_day), pct(five)),
            None => format!("“{to}” ile devam edin: haftalık {} dolu.", pct(r.seven_day)),
        },
        (false, false, false) => match r.five_hour {
            Some(five) => format!("Continue with “{to}”: weekly {}, 5-hour {} used.", pct(r.seven_day), pct(five)),
            None => format!("Continue with “{to}”: weekly {} used.", pct(r.seven_day)),
        },
        (false, true, true) => match r.five_hour {
            Some(five) => format!("“{to}” ile devam edin: son okumada haftalık {}, 5 saatlik {} doluydu. Sonra değişmiş olabilir.", pct(r.seven_day), pct(five)),
            None => format!("“{to}” ile devam edin: son okumada haftalık {} doluydu. Sonra değişmiş olabilir.", pct(r.seven_day)),
        },
        (false, true, false) => match r.five_hour {
            Some(five) => format!("Continue with “{to}”: weekly {}, 5-hour {} used at its last reading. It may have changed since.", pct(r.seven_day), pct(five)),
            None => format!("Continue with “{to}”: weekly {} used at its last reading. It may have changed since.", pct(r.seven_day)),
        },
    }
}

fn sign_in_text(p: Provider, tr: bool) -> (String, String) {
    let title = match (p, tr) {
        (Provider::Anthropic, true) => "Claude Code'da giriş yapın",
        (Provider::Anthropic, false) => "Sign in to Claude Code",
        (Provider::OpenAI, true) => "Codex'te giriş yapın",
        (Provider::OpenAI, false) => "Sign in to Codex",
        (Provider::Google, true) => "Antigravity'de giriş yapın",
        (Provider::Google, false) => "Sign in to Antigravity",
    };
    let body = if tr {
        "Giriş yapılmadığı için limitleriniz okunamıyor. Adımları görmek için tıklayın."
    } else {
        "Your limits can't be read while you're signed out. Click to see how to sign in."
    };
    (title.into(), body.into())
}

fn budget(app: &AppHandle, s: &Settings, now_ms: i64, epoch: u64) -> Option<BudgetAlert> {
    let mut seen = BUDGET.lock().unwrap_or_else(|e| e.into_inner());
    if epoch != self::epoch() {
        return None;
    }
    if s.monthly_budget_usd <= 0.0 {
        // a budget set later starts from where the month stands then
        *seen = None;
        return None;
    }
    // a clock set back makes the last check look ahead of now: it is due then, not skipped
    if seen.as_ref().is_some_and(|b| now_ms >= b.checked_ms && now_ms - b.checked_ms < BUDGET_EVERY_MS) {
        return None;
    }
    let state = app.state::<crate::state::AppState>();
    let spend = {
        let store = state.db();
        let book = state.book.read().unwrap();
        tracker_core::analytics::month_spend(&store, &book, &chrono::Local, now_ms).ok()?
    };
    let used_pct = spend.spent_usd / s.monthly_budget_usd * 100.0;
    let step = budget_change(&mut seen, &spend.month, s.monthly_budget_usd, used_pct, now_ms)?;
    Some(BudgetAlert {
        over: step == Step::Full,
        used_pct,
        spent_usd: spend.spent_usd,
        budget_usd: s.monthly_budget_usd,
        projected_usd: spend.projected_usd,
    })
}

/// Like a limit, the budget is first only recorded, and a new month starts from below.
fn budget_change(seen: &mut Option<BudgetSeen>, month: &str, budget_usd: f64, used_pct: f64, now_ms: i64) -> Option<Step> {
    let now_step = if used_pct >= 100.0 {
        Step::Full
    } else if used_pct >= BUDGET_CLOSE_PCT {
        Step::Close
    } else {
        Step::Below
    };
    let Some(b) = seen else {
        *seen = Some(BudgetSeen { month: month.into(), step: now_step, budget_usd, checked_ms: now_ms });
        return None;
    };
    b.checked_ms = now_ms;
    if b.month != month {
        (b.month, b.step) = (month.into(), Step::Below);
    }
    // a raised budget can be reached again; a lowered one notifies at once
    if b.budget_usd != budget_usd {
        (b.budget_usd, b.step) = (budget_usd, b.step.min(now_step));
    }
    (now_step > b.step).then(|| {
        b.step = now_step;
        now_step
    })
}

/// Sends a sample notification and waits for how it went; on a Mac, until the user answers
/// whether the app may send notifications.
pub(crate) fn test(app: &AppHandle, s: &Settings) -> Sent {
    let (title, body) = if crate::tray::turkish(s) {
        ("Bildirimler açık", "Limitleriniz dolmaya yaklaşınca böyle bir bildirim alırsınız.")
    } else {
        ("Notifications are on", "You'll get a notification like this when a limit gets close.")
    };
    let (tx, rx) = std::sync::mpsc::channel();
    send(app, "test", title, body, move |r| {
        let _ = tx.send(r);
    });
    rx.recv_timeout(std::time::Duration::from_secs(300)).unwrap_or(Sent::Failed)
}

/// The budget is on the Overview and the cache on the Cache page; every other notification is
/// about the Limits page.
const REFRESH: &str = "refresh";
const CODEX: &str = "codex";
const CLAUDE: &str = "claude";
const ANTIGRAVITY: &str = "antigravity";
const NOTE: &str = "note";

/// A notification's buttons: Refresh on a cache's; Continue in Codex or in Claude, Continue in
/// Antigravity and Open the note on a handoff note's. A click, or a button that cannot do its job,
/// opens the app on the page the notification is about.
fn act(app: &AppHandle, tag: &str, action: &str) {
    if let Some(id) = tag.strip_prefix("handoff-")
        && [CODEX, CLAUDE, ANTIGRAVITY, NOTE].contains(&action)
    {
        // macOS calls this on the main thread, and starting a terminal takes a moment
        let (app, tag, id, action) = (app.clone(), tag.to_owned(), id.to_owned(), action.to_owned());
        std::thread::spawn(move || {
            let done = match action.as_str() {
                CODEX => crate::handoff::continue_in_codex(&app, &id),
                CLAUDE => crate::handoff::continue_in_claude(&app, &id),
                ANTIGRAVITY => crate::handoff::continue_in_antigravity(&app, &id),
                _ => crate::handoff::open_note(&app, &id),
            };
            if let Err(e) = done {
                log::info!("handoff from a notification: {e}");
                open(&app, &tag);
            }
        });
        return;
    }
    if action == REFRESH
        && let Some(session) = tag.strip_prefix("cache-")
    {
        // macOS calls this on the main thread, and a refresh waits for the database
        let (app, tag, session) = (app.clone(), tag.to_owned(), session.to_owned());
        std::thread::spawn(move || {
            if let Err(e) = crate::refresh::refresh_now(&app, &session) {
                log::info!("refresh from a notification: {e}");
                open(&app, &tag);
            }
        });
        return;
    }
    open(app, tag);
}

fn send(app: &AppHandle, tag: &str, title: &str, body: &str, done: impl FnOnce(Sent) + Send + 'static) {
    send_with(app, tag, title, body, &[], done);
}

fn refresh_label(tr: bool) -> &'static str {
    if tr { "Tazele" } else { "Refresh" }
}

fn codex_label(tr: bool) -> &'static str {
    if tr { "Codex'te devam et" } else { "Continue in Codex" }
}

fn claude_label(tr: bool) -> &'static str {
    if tr { "Claude'da devam et" } else { "Continue in Claude" }
}

fn antigravity_label(tr: bool) -> &'static str {
    if tr { "Antigravity'de devam et" } else { "Continue in Antigravity" }
}

fn note_label(tr: bool) -> &'static str {
    if tr { "Notu aç" } else { "Open the note" }
}

fn other_tool(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => CODEX,
        Agent::Codex => CLAUDE,
    }
}

/// The tools a handoff note can go on in from its notification, each only when found here.
fn handoff_tools(agent: Agent, other_found: bool, agy_found: bool) -> Vec<&'static str> {
    [(other_tool(agent), other_found), (ANTIGRAVITY, agy_found)].into_iter().filter_map(|(tool, found)| found.then_some(tool)).collect()
}

fn handoff_buttons(tr: bool, tools: &[&str]) -> Vec<(&'static str, &'static str)> {
    let button = |tool: &str| match tool {
        CODEX => (CODEX, codex_label(tr)),
        CLAUDE => (CLAUDE, claude_label(tr)),
        _ => (ANTIGRAVITY, antigravity_label(tr)),
    };
    tools.iter().map(|t| button(t)).chain([(NOTE, note_label(tr))]).collect()
}

/// Names the tools offered. With none found it still names the other tool, where the note can be
/// pasted by hand. Only a Claude Code conversation `resumes` by itself after the reset.
fn handoff_text(tr: bool, name: &str, at: &str, resumes: bool, agent: Agent, tools: &[&str]) -> String {
    let other = [other_tool(agent)];
    let tools = if tools.is_empty() { &other[..] } else { tools };
    // in Turkish with its ending
    let named = |tool: &str| match (tool, tr) {
        (CODEX, false) => "Codex",
        (CODEX, true) => "Codex'te",
        (CLAUDE, false) => "Claude",
        (CLAUDE, true) => "Claude'da",
        (_, false) => "Antigravity",
        (_, true) => "Antigravity'de",
    };
    let place = tools.iter().map(|t| named(t)).collect::<Vec<_>>().join(if tr { " ya da " } else { " or " });
    match (tr, resumes) {
        (true, true) => format!("{name}: limit {at} sularında sıfırlanınca konuşma kendiliğinden devam eder. Beklemek istemezseniz işi notla {place} sürdürebilirsiniz."),
        (true, false) => format!("{name}: limit {at} sularında sıfırlanıyor. İşi notla {place} sürdürebilirsiniz."),
        (false, true) => format!("{name}: the conversation goes on by itself when the limit resets around {at}. You can also carry on in {place} now."),
        (false, false) => format!("{name}: the limit resets around {at}. You can carry on in {place} with the note."),
    }
}

/// A conversation that wrote its handoff note was stopped by the limit; the user can go on in the
/// other tool or in Antigravity with that very note. `id` is the conversation.
pub(crate) fn handoff_ready(app: &AppHandle, s: &Settings, id: &str, project: &str, resets_ms: i64, agent: Agent) {
    if !s.onboarded || !s.notify.enabled || !s.notify.handoff {
        return;
    }
    let tr = crate::tray::turkish(s);
    // a weekly reset days away carries its day
    let at = crate::tray::format(s, &s.tray).clock(resets_ms / 1000).unwrap_or_default();
    let (own, other_found) = match agent {
        Agent::Claude => ("Claude Code", crate::capture::codex_binary(s).is_some()),
        Agent::Codex => ("Codex", crate::capture::claude_binary(s).is_some()),
    };
    let name = if project.is_empty() { own } else { project };
    let title = if tr { "Devir notu hazır" } else { "Handoff note ready" };
    let tools = handoff_tools(agent, other_found, crate::capture::agy_binary(s).is_some());
    let body = handoff_text(tr, name, &at, s.limit_resume && agent == Agent::Claude, agent, &tools);
    log::info!("handoff notification");
    send_with(app, &format!("handoff-{id}"), title, &body, &handoff_buttons(tr, &tools), |_| {});
}

/// A conversation the limit stopped went on by itself after the limit started again.
pub(crate) fn resumed(app: &AppHandle, s: &Settings, session: &str, label: Option<String>) {
    if !s.onboarded || !s.notify.enabled || !s.notify.resume {
        return;
    }
    let tr = crate::tray::turkish(s);
    let title = if tr { "Limit sıfırlandı, konuşma devam ediyor" } else { "The limit reset and the conversation continued" };
    log::info!("resume notification");
    send(app, &format!("resume-{session}"), title, &label.unwrap_or_else(|| "Claude Code".into()), |_| {});
}

fn target(tag: &str) -> &'static str {
    match tag {
        "budget" => "overview",
        t if t.starts_with("cache") => "cache",
        t if t.starts_with("resume-") => "automations:resume",
        t if t.starts_with("handoff-") => "automations:handoff",
        _ => "limits",
    }
}

fn open(app: &AppHandle, tag: &str) {
    crate::windows::show_main_at(app, Some(target(tag)));
}

fn wanted(a: &Alert, n: &NotifySettings) -> bool {
    let kind = match a {
        Alert::Close { .. } => true,
        Alert::Full { .. } => n.full,
        Alert::Reset { .. } => n.reset,
    };
    let window = match a.limit().window.as_str() {
        "five_hour" | "one_day" => n.five_hour,
        _ => n.seven_day,
    };
    kind && window
}

fn step(used: f64, early_at: f64) -> Step {
    if shown_value(used, false) >= 100 {
        Step::Full
    } else if used >= early_at {
        Step::Close
    } else {
        Step::Below
    }
}

/// Long rolling windows (7-day or 30-day) tell their reset whenever used; shorter windows and
/// per-model weeks stay quiet unless full.
fn weekly(limit: &Limit) -> bool {
    matches!(limit.window.as_str(), "seven_day" | "thirty_day")
}

/// A week tells its reset whenever it was used at all, any other window only after it was full.
fn tells_reset(limit: &Limit, s: &Seen) -> bool {
    s.step == Step::Full || (weekly(limit) && shown_value(s.used, false) >= 1)
}

/// A limit seen for the first time only records where it stands, so starting the app or a new
/// account never notifies. Readings from before a reset are left out. A limit resets quietly when
/// another account of its provider is known to be in use: the notification would read as if the
/// limit in use were free again. A reading that has expired is not passed in, so with no current
/// reading of the provider the reset is still told.
fn changes(seen: &mut HashMap<Limit, Seen>, readings: &[Reading], early_at: f64, now: i64) -> Vec<Alert> {
    let mut out = Vec::new();
    let in_use: HashMap<Provider, HashSet<Option<&str>>> = readings.iter().filter(|r| r.active).fold(HashMap::new(), |mut m, r| {
        m.entry(r.provider).or_default().insert(r.account.as_deref());
        m
    });
    let another = |l: &Limit| in_use.get(&l.provider).is_some_and(|a| !a.contains(&l.account.as_deref()));
    for (limit, s) in seen.iter_mut() {
        if s.resets_at.is_some_and(|at| at <= now) {
            if tells_reset(limit, s) && !another(limit) {
                out.push(Alert::Reset { limit: limit.clone(), was_full: s.step == Step::Full });
            }
            *s = Seen { step: Step::Below, resets_at: None, used: 0.0 };
        }
    }
    for r in readings.iter().filter(|r| r.active && r.resets_at.is_none_or(|at| at > now)) {
        let limit = Limit { provider: r.provider, pool: r.pool.clone(), window: r.window.clone(), account: r.account.clone() };
        let now_step = step(r.used, early_at);
        let Some(s) = seen.get_mut(&limit) else {
            seen.insert(limit, Seen { step: now_step, resets_at: r.resets_at, used: r.used });
            continue;
        };
        // e.g. a Claude week that starts again early; a reset time that only moves while the
        // limit stays where it was is not a new window
        if let (Some(was), Some(at)) = (s.resets_at, r.resets_at)
            && (was - at).abs() > MOVED_SECS
            && (now_step < s.step || (weekly(&limit) && shown_value(r.used, false) < shown_value(s.used, false)))
        {
            if tells_reset(&limit, s) {
                out.push(Alert::Reset { limit: limit.clone(), was_full: s.step == Step::Full });
            }
            s.step = Step::Below;
        }
        s.resets_at = r.resets_at.or(s.resets_at);
        s.used = r.used;
        if now_step > s.step {
            s.step = now_step;
            out.push(match now_step {
                Step::Full => Alert::Full { limit, resets_at: r.resets_at },
                _ => Alert::Close { limit, used: r.used, fills_at_ms: r.fills_at_ms, resets_at: r.resets_at },
            });
        }
    }
    out
}

/// Title and body. Numbers and times carry no Turkish suffix, which would depend on how they read.
fn text<Tz: TimeZone>(a: &Alert, f: &Format<'_, Tz>) -> (String, String) {
    let tr = f.tr;
    let limit = |l: &Limit| {
        let window = match (l.window.as_str(), tr) {
            ("five_hour", true) => "5 saatlik",
            ("five_hour", false) => "5-hour",
            ("one_day", true) => "günlük",
            ("one_day", false) => "daily",
            ("thirty_day", true) => "30 günlük",
            ("thirty_day", false) => "30-day",
            ("seven_day_fable", true) => "Fable haftalık",
            ("seven_day_fable", false) => "Fable weekly",
            (_, true) => "haftalık",
            (_, false) => "weekly",
        };
        format!("{} {window}", name(l.provider, &l.pool, tr))
    };
    let resets = |at: Option<i64>| at.and_then(|at| f.clock(at)).map(|c| if tr { format!("Sıfırlanma: {c}.") } else { format!("Resets: {c}.") });
    match a {
        Alert::Close { limit: l, used, fills_at_ms, resets_at } => {
            let v = shown_value(*used, f.app_remaining);
            let title = match (tr, f.app_remaining) {
                (true, false) => format!("{} limit: %{v} kullanıldı", limit(l)),
                (true, true) => format!("{} limit: %{v} kaldı", limit(l)),
                (false, false) => format!("{} limit: {v}% used", limit(l)),
                (false, true) => format!("{} limit: {v}% left", limit(l)),
            };
            let fills = fills_at_ms
                .map(|ms| ms / 1000)
                .filter(|at| resets_at.is_none_or(|r| *at < r))
                .and_then(|at| f.clock(at))
                .map(|c| if tr { format!("Bu hızla {c} civarında dolacak.") } else { format!("At this pace it will fill around {c}.") });
            (title, [fills, resets(*resets_at)].into_iter().flatten().collect::<Vec<_>>().join(" "))
        }
        Alert::Full { limit: l, resets_at } => {
            let title = if tr { format!("{} limitiniz doldu", limit(l)) } else { format!("Your {} limit is full", limit(l)) };
            (title, resets(*resets_at).unwrap_or_default())
        }
        Alert::Reset { limit: l, was_full } => {
            let title = if tr { format!("{} limitiniz sıfırlandı", limit(l)) } else { format!("Your {} limit has reset", limit(l)) };
            let body = match (tr, was_full) {
                (true, true) => "Kullanmaya başlayabilirsiniz.",
                (true, false) => "Limitin tamamı yeniden kullanılabilir.",
                (false, true) => "You can start using it.",
                (false, false) => "The whole limit is available again.",
            };
            (title, body.to_owned())
        }
    }
}

/// Lets notifications show while the app is in front too, and opens their page on a click.
#[cfg(target_os = "macos")]
pub(crate) fn init(app: &AppHandle) {
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass};
    use objc2_user_notifications::{
        UNNotification, UNNotificationPresentationOptions, UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and Delegate does not implement Drop.
        #[unsafe(super(NSObject))]
        #[name = "AIUsageTrackerNotificationDelegate"]
        #[ivars = AppHandle]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(&self, _: &UNUserNotificationCenter, _: &UNNotification, done: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
                done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(&self, _: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &block2::DynBlock<dyn Fn()>) {
                act(self.ivars(), &response.notification().request().identifier().to_string(), &response.actionIdentifier().to_string());
                done.call(());
            }
        }
    );

    if !in_bundle() {
        return;
    }
    let this = Delegate::alloc().set_ivars(app.clone());
    let delegate: Retained<Delegate> = unsafe { msg_send![super(this), init] };
    UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // the center holds its delegate weakly
    std::mem::forget(delegate);
    let tr = crate::tray::turkish(&app.state::<crate::state::AppState>().settings.read().unwrap());
    let own = |set: &[(&str, &str)]| set.iter().map(|(id, label)| ((*id).to_owned(), (*label).to_owned())).collect::<Vec<_>>();
    register_category(own(&[(REFRESH, refresh_label(tr))]));
    for tools in [&[CODEX, ANTIGRAVITY][..], &[CLAUDE, ANTIGRAVITY], &[CODEX], &[CLAUDE], &[ANTIGRAVITY], &[]] {
        register_category(own(&handoff_buttons(tr, tools)));
    }
}

/// The notification center throws outside an app bundle, e.g. in a development build.
#[cfg(target_os = "macos")]
fn in_bundle() -> bool {
    objc2_foundation::NSBundle::mainBundle().bundlePath().to_string().ends_with(".app")
}

fn budget_text<Tz: TimeZone>(b: &BudgetAlert, f: &Format<'_, Tz>) -> (String, String) {
    let (spent, budget) = (f.money(b.spent_usd), f.money(b.budget_usd));
    if b.over {
        return if f.tr {
            ("Aylık bütçenizi aştınız".into(), format!("Bu ay {spent} / {budget}."))
        } else {
            ("You are over your monthly budget".into(), format!("{spent} of {budget} this month."))
        };
    }
    let pct = (b.used_pct.round() as u32).min(99);
    let title = if f.tr { format!("Aylık bütçe: %{pct} kullanıldı") } else { format!("Monthly budget: {pct}% used") };
    let pace = b.projected_usd.map(|p| f.money(p));
    let body = match (f.tr, pace) {
        (true, Some(p)) => format!("Bu ay {spent} / {budget}. Bu hızla ay sonunda {p}."),
        (true, None) => format!("Bu ay {spent} / {budget}."),
        (false, Some(p)) => format!("{spent} of {budget} this month. At this pace: {p} by the month's end."),
        (false, None) => format!("{spent} of {budget} this month."),
    };
    (title, body)
}

/// A notification's buttons live in a category named by them. Setting the categories replaces
/// them all, so every one known goes along; the app's own are known from the start, so the buttons
/// of a notification left from before a relaunch keep working.
#[cfg(target_os = "macos")]
type Buttons = Vec<(String, String)>;

#[cfg(target_os = "macos")]
static CATEGORIES: LazyLock<Mutex<HashMap<String, Buttons>>> = LazyLock::new(Default::default);

/// Adds or updates the category of `buttons` and sets them all; returns its name.
#[cfg(target_os = "macos")]
fn register_category(buttons: Buttons) -> String {
    use objc2_foundation::{NSArray, NSSet, NSString};
    use objc2_user_notifications::{UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions, UNUserNotificationCenter};
    let name = buttons.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>().join("-");
    let mut known = CATEGORIES.lock().unwrap_or_else(|e| e.into_inner());
    known.insert(name.clone(), buttons);
    let categories: Vec<_> = known
        .iter()
        .map(|(n, set)| {
            let actions: Vec<_> = set.iter().map(|(id, label)| UNNotificationAction::actionWithIdentifier_title_options(&NSString::from_str(id), &NSString::from_str(label), UNNotificationActionOptions::empty())).collect();
            UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(&NSString::from_str(n), &NSArray::from_retained_slice(&actions), &NSArray::new(), UNNotificationCategoryOptions::empty())
        })
        .collect();
    drop(known);
    UNUserNotificationCenter::currentNotificationCenter().setNotificationCategories(&NSSet::from_retained_slice(&categories));
    name
}

/// macOS answers in callbacks; the first answer counts.
#[cfg(target_os = "macos")]
type Done = std::sync::Arc<Mutex<Option<Box<dyn FnOnce(Sent) + Send>>>>;

#[cfg(target_os = "macos")]
fn finish(done: &Done, r: Sent) {
    if let Some(f) = done.lock().unwrap_or_else(|e| e.into_inner()).take() {
        f(r);
    }
}

/// A newer notification of the same limit replaces the older one.
#[cfg(target_os = "macos")]
fn send_with(_: &AppHandle, tag: &str, title: &str, body: &str, buttons: &[(&str, &str)], done: impl FnOnce(Sent) + Send + 'static) {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_user_notifications::{UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter};

    let done: Done = std::sync::Arc::new(Mutex::new(Some(Box::new(done))));
    if !in_bundle() {
        log::info!("notifications need the app bundle");
        return finish(&done, Sent::Failed);
    }
    let (tag, title, body) = (tag.to_owned(), title.to_owned(), body.to_owned());
    let buttons: Vec<(String, String)> = buttons.iter().map(|(id, label)| ((*id).to_owned(), (*label).to_owned())).collect();
    // macOS asks once; later calls answer at once
    let then = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        if !granted.as_bool() {
            // SAFETY: an error macOS hands over lives for this call
            let why = unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
            log::info!("notifications not allowed: {}", why.unwrap_or_default());
            return finish(&done, Sent::Denied);
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&title));
        content.setBody(&NSString::from_str(&body));
        if !buttons.is_empty() {
            // set again each time so the buttons follow the app's language
            content.setCategoryIdentifier(&NSString::from_str(&register_category(buttons.clone())));
        }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&tag), &content, None);
        let done = done.clone();
        let added = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: as above
            match unsafe { error.as_ref() } {
                Some(e) => {
                    log::warn!("notification: {}", e.localizedDescription());
                    finish(&done, Sent::Failed);
                }
                None => finish(&done, Sent::Shown),
            }
        });
        UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, Some(&added));
    });
    UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &then);
}

/// Per-conversation notification prefixes that would grow without bound unless capped.
#[cfg_attr(target_os = "macos", allow(dead_code))]
const BOUNDED_PREFIXES: [&str; 3] = ["cache-", "handoff-", "resume-"];
/// Maximum number of entries kept per bounded prefix before evicting the oldest (FIFO).
#[cfg_attr(target_os = "macos", allow(dead_code))]
const PREFIX_CAP: usize = 8;

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn bounded_prefix(tag: &str) -> Option<&'static str> {
    BOUNDED_PREFIXES.into_iter().find(|p| tag.starts_with(p))
}

/// Maps notification tags to platform handles/ids while bounding per-conversation prefixes with
/// per-prefix FIFO eviction so older entries drop one at a time instead of wiping a whole prefix
/// at once or growing without bound.
#[cfg_attr(target_os = "macos", allow(dead_code))]
struct TagCache<V> {
    entries: HashMap<String, V>,
    order: HashMap<&'static str, std::collections::VecDeque<String>>,
    cap: usize,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl<V> TagCache<V> {
    fn new(cap: usize) -> Self {
        Self { entries: HashMap::new(), order: HashMap::new(), cap }
    }

    fn insert(&mut self, tag: String, value: V) {
        if let Some(prefix) = bounded_prefix(&tag) {
            let queue = self.order.entry(prefix).or_default();
            if self.entries.contains_key(&tag) {
                if let Some(pos) = queue.iter().position(|k| k == &tag) {
                    queue.remove(pos);
                }
            } else {
                while queue.len() >= self.cap {
                    if let Some(oldest) = queue.pop_front() {
                        self.entries.remove(&oldest);
                    }
                }
            }
            queue.push_back(tag.clone());
        }
        self.entries.insert(tag, value);
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn get(&self, tag: &str) -> Option<&V> {
        self.entries.get(tag)
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn iter(&self) -> impl Iterator<Item = (&String, &V)> {
        self.entries.iter()
    }
}

/// Toasts kept so a click on one still reaches the app while it is on screen.
#[cfg(windows)]
static TOASTS: LazyLock<Mutex<TagCache<windows::UI::Notifications::ToastNotification>>> = LazyLock::new(|| Mutex::new(TagCache::new(PREFIX_CAP)));

/// Gives Windows the name and icon of the app id its toasts carry. The Start menu shortcut names
/// that id, which the installer keeps up to date (see `installer-hooks.nsh`).
#[cfg(windows)]
pub(crate) fn init(app: &AppHandle) {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    const ICON: &[u8] = include_bytes!("../icons/128x128.png");
    let icon = app.state::<crate::state::AppState>().data_dir.join("notification-icon.png");
    if std::fs::read(&icon).ok().as_deref() != Some(ICON)
        && let Err(e) = std::fs::write(&icon, ICON)
    {
        log::warn!("notification icon: {e}");
    }
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let key = wide(&format!(r"Software\Classes\AppUserModelId\{}", app.config().identifier));
    for (name, value) in [("DisplayName", "AI Usage Tracker".to_owned()), ("IconUri", icon.to_string_lossy().into_owned())] {
        let data = wide(&value);
        // SAFETY: NUL-terminated UTF-16 strings that outlive the call; the size counts the NUL.
        let rc = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), wide(name).as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
        if rc != 0 {
            log::warn!("notification registration: registry error {rc}");
        }
    }
}

#[cfg(windows)]
fn send_with(app: &AppHandle, tag: &str, title: &str, body: &str, buttons: &[(&str, &str)], done: impl FnOnce(Sent) + Send + 'static) {
    use windows::core::{IInspectable, Interface, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};

    let show = || -> windows::core::Result<Sent> {
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app.config().identifier.as_str()))?;
        // off for this app or for all of them: Windows would drop the toast without a word
        if notifier.Setting()? != NotificationSetting::Enabled {
            return Ok(Sent::Denied);
        }
        let xml = XmlDocument::new()?;
        let actions = if buttons.is_empty() {
            String::new()
        } else {
            let each: String = buttons.iter().map(|(id, label)| format!(r#"<action content="{}" arguments="{}" activationType="foreground"/>"#, escape(label), escape(id))).collect();
            format!("<actions>{each}</actions>")
        };
        xml.LoadXml(&HSTRING::from(format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{actions}</toast>"#,
            escape(title),
            escape(body)
        )))?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        let toast_tag = windows_toast_tag(tag);
        toast.SetTag(&HSTRING::from(toast_tag.as_str()))?;
        let (clicked, page) = (app.clone(), tag.to_owned());
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
            // the body gives no arguments, a button its own
            let action = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()).and_then(|a| a.Arguments().ok()).map(|h| h.to_string()).unwrap_or_default();
            act(&clicked, &page, &action);
            Ok(())
        }))?;
        notifier.Show(&toast)?;
        TOASTS.lock().unwrap_or_else(|e| e.into_inner()).insert(tag.to_owned(), toast);
        Ok(Sent::Shown)
    };
    match show() {
        Ok(r) => done(r),
        Err(e) => {
            log::warn!("notification: {e}");
            done(Sent::Failed);
        }
    }
}

#[cfg(any(windows, test))]
fn windows_toast_tag(tag: &str) -> String {
    const MAX_LEN: usize = 64;
    if tag.encode_utf16().count() <= MAX_LEN {
        return tag.to_owned();
    }
    let suffix = tracker_core::model::account_digest(tag);
    // 16 hex chars + '-' = 17 UTF-16 code units, leaving 47 for a readable prefix
    let budget = MAX_LEN - suffix.len() - 1;
    let mut prefix = String::new();
    let mut units = 0usize;
    for ch in tag.chars() {
        let w = ch.len_utf16();
        if units + w > budget {
            break;
        }
        prefix.push(ch);
        units += w;
    }
    format!("{prefix}-{suffix}")
}

#[cfg(any(windows, test))]
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[cfg(target_os = "linux")]
const BUS: &str = "org.freedesktop.Notifications";
#[cfg(target_os = "linux")]
const BUS_PATH: &str = "/org/freedesktop/Notifications";

/// The server's id for each limit's newest notification, which the next one replaces.
#[cfg(target_os = "linux")]
static IDS: LazyLock<Mutex<TagCache<u32>>> = LazyLock::new(|| Mutex::new(TagCache::new(PREFIX_CAP)));

/// One connection for every notification and for the clicks: GNOME takes an app's
/// notifications away as soon as the connection that sent them closes.
#[cfg(target_os = "linux")]
static SESSION: Mutex<Option<zbus::blocking::Connection>> = Mutex::new(None);

#[cfg(target_os = "linux")]
fn session() -> zbus::Result<zbus::blocking::Connection> {
    let mut held = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = held.as_ref() {
        return Ok(c.clone());
    }
    // a notification service that stopped answering costs seconds, not the thread waiting on it
    let c = zbus::blocking::connection::Builder::session()?.method_timeout(std::time::Duration::from_secs(5)).build()?;
    *held = Some(c.clone());
    Ok(c)
}

/// Runs `job` on the notification thread, in the order given, so the tray thread (which also
/// checks the alerts and refreshes caches) never waits for the notification service.
#[cfg(target_os = "linux")]
fn in_turn(job: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static QUEUE: LazyLock<std::sync::mpsc::Sender<Job>> = LazyLock::new(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let _ = std::thread::Builder::new().name("notifications".into()).spawn(move || {
            for job in rx {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        });
        tx
    });
    let _ = QUEUE.send(Box::new(job));
}

#[cfg(target_os = "linux")]
fn send_with(app: &AppHandle, tag: &str, title: &str, body: &str, buttons: &[(&str, &str)], done: impl FnOnce(Sent) + Send + 'static) {
    use zbus::zvariant::Value;
    static LISTENING: std::sync::Once = std::sync::Once::new();

    let (app, tag, title, body) = (app.clone(), tag.to_owned(), title.to_owned(), body.to_owned());
    let buttons: Vec<String> = buttons.iter().flat_map(|(id, label)| [(*id).to_owned(), (*label).to_owned()]).collect();
    in_turn(move || {
        let replaces = IDS.lock().unwrap_or_else(|e| e.into_inner()).get(&tag).copied().unwrap_or(0);
        let show = || -> zbus::Result<u32> {
            let hints = HashMap::from([("desktop-entry", Value::from("ai-usage-tracker"))]);
            let actions: Vec<&str> = ["default", ""].into_iter().chain(buttons.iter().map(String::as_str)).collect();
            let reply = session()?.call_method(Some(BUS), BUS_PATH, Some(BUS), "Notify", &("AI Usage Tracker", replaces, "ai-usage-tracker", title.as_str(), body.as_str(), actions, hints, -1i32))?;
            reply.body().deserialize::<u32>()
        };
        match show() {
            Ok(id) => {
                IDS.lock().unwrap_or_else(|e| e.into_inner()).insert(tag, id);
                LISTENING.call_once(|| listen_for_clicks(app));
                done(Sent::Shown);
            }
            Err(e) => {
                log::warn!("notification: {e}");
                done(Sent::Failed);
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn listen_for_clicks(app: AppHandle) {
    let _ = std::thread::Builder::new().name("notification-clicks".into()).spawn(move || {
        let run = || -> zbus::Result<()> {
            let c = session()?;
            for m in zbus::blocking::Proxy::new(&c, BUS, BUS_PATH, BUS)?.receive_signal("ActionInvoked")? {
                let (id, key): (u32, String) = m.body().deserialize()?;
                let tag = IDS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(_, v)| **v == id).map(|(t, _)| t.clone());
                if let Some(tag) = tag {
                    act(&app, &tag, &key);
                }
            }
            Ok(())
        };
        if let Err(e) = run() {
            log::warn!("notification clicks: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::TraySettings;
    use chrono::FixedOffset;

    const NOW: i64 = 1_800_000_000;

    fn read(provider: Provider, window: &str, used: f64, resets_in: i64) -> Reading {
        Reading {
            provider,
            pool: if provider == Provider::OpenAI { "codex".into() } else { String::new() },
            window: window.into(),
            used,
            behind: false,
            resets_at: Some(NOW + resets_in),
            fills_at_ms: None,
            at_reset: None,
            account: None,
            observed_ms: None,
            blocked: false,
            active: true,
        }
    }

    fn kinds(alerts: &[Alert]) -> Vec<&'static str> {
        alerts
            .iter()
            .map(|a| match a {
                Alert::Close { .. } => "close",
                Alert::Full { .. } => "full",
                Alert::Reset { .. } => "reset",
            })
            .collect()
    }

    #[test]
    fn a_handoff_note_offers_the_other_tool_and_antigravity_when_each_is_found() {
        assert_eq!(handoff_tools(Agent::Claude, true, true), [CODEX, ANTIGRAVITY]);
        assert_eq!(handoff_tools(Agent::Codex, false, true), [ANTIGRAVITY]);
        assert_eq!(handoff_tools(Agent::Codex, true, false), [CLAUDE]);
        assert!(handoff_tools(Agent::Claude, false, false).is_empty());
        let ids = |tools: &[&str]| handoff_buttons(false, tools).iter().map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(ids(&[CODEX, ANTIGRAVITY]), [CODEX, ANTIGRAVITY, NOTE]);
        assert_eq!(ids(&[]), [NOTE]);
        assert_eq!(handoff_buttons(true, &[CLAUDE, ANTIGRAVITY])[1], (ANTIGRAVITY, "Antigravity'de devam et"));

        assert_eq!(
            handoff_text(true, "Quick", "14:30", false, Agent::Claude, &[CODEX, ANTIGRAVITY]),
            "Quick: limit 14:30 sularında sıfırlanıyor. İşi notla Codex'te ya da Antigravity'de sürdürebilirsiniz."
        );
        assert_eq!(
            handoff_text(true, "Quick", "14:30", true, Agent::Claude, &[ANTIGRAVITY]),
            "Quick: limit 14:30 sularında sıfırlanınca konuşma kendiliğinden devam eder. Beklemek istemezseniz işi notla Antigravity'de sürdürebilirsiniz."
        );
        assert_eq!(
            handoff_text(false, "Quick", "14:30", true, Agent::Claude, &[CODEX, ANTIGRAVITY]),
            "Quick: the conversation goes on by itself when the limit resets around 14:30. You can also carry on in Codex or Antigravity now."
        );
        // with neither found the note can still be pasted into the other tool
        assert_eq!(handoff_text(false, "Codex", "14:30", false, Agent::Codex, &[]), "Codex: the limit resets around 14:30. You can carry on in Claude with the note.");
    }

    #[test]
    fn a_limit_notifies_once_per_step_and_again_after_it_resets() {
        let mut seen = HashMap::new();
        let at = |used| [read(Provider::Anthropic, "five_hour", used, 3600)];
        assert!(changes(&mut seen, &at(80.0), 70.0, NOW).is_empty(), "the first reading only records");
        assert!(changes(&mut seen, &at(85.0), 70.0, NOW).is_empty(), "already past the threshold");
        assert_eq!(kinds(&changes(&mut seen, &at(100.0), 70.0, NOW + 60)), ["full"]);
        assert!(changes(&mut seen, &at(100.0), 70.0, NOW + 120).is_empty());
        assert_eq!(kinds(&changes(&mut seen, &at(100.0), 70.0, NOW + 3600)), ["reset"], "at the reset time, before a newer reading");
        assert!(changes(&mut seen, &[], 70.0, NOW + 3700).is_empty());
        let next = [read(Provider::Anthropic, "five_hour", 75.0, 4 * 3600)];
        assert_eq!(kinds(&changes(&mut seen, &next, 70.0, NOW)), ["close"], "the new window starts from below");
    }

    #[test]
    fn a_week_with_much_left_is_told_once_shortly_before_it_resets() {
        let now_ms = NOW * 1000;
        let week = |used: f64, resets_in: i64| Reading { observed_ms: Some(now_ms - 3_600_000), ..read(Provider::Anthropic, "seven_day", used, resets_in) };
        let mut told = HashMap::new();
        assert!(unused_due(&mut told, &[week(40.0, 2 * 86_400)], now_ms).is_empty(), "two days before the reset");
        assert!(unused_due(&mut told, &[week(75.0, 6 * 3600)], now_ms).is_empty(), "a quarter left is not much");
        let due = unused_due(&mut told, &[week(40.0, 6 * 3600), read(Provider::Anthropic, "five_hour", 0.0, 3600)], now_ms);
        assert_eq!(due.iter().map(|(l, used, _)| (l.window.as_str(), *used)).collect::<Vec<_>>(), [("seven_day", 40.0)], "the week, not the five hours");
        assert!(unused_due(&mut told, &[week(40.0, 6 * 3600 + 60)], now_ms).is_empty(), "the same week read again");
        // a start later in the same week does not tell it again
        let dir = tempfile::tempdir().unwrap();
        save_unused(dir.path(), &told, now_ms);
        let mut kept = load_unused(dir.path());
        assert!(unused_due(&mut kept, &[week(40.0, 6 * 3600)], now_ms).is_empty());
        let later_ms = now_ms + (7 * 86_400 - 13 * 3600) * 1000;
        let next = Reading { observed_ms: Some(later_ms - 60_000), ..read(Provider::Anthropic, "seven_day", 10.0, 7 * 86_400 - 3600) };
        assert_eq!(unused_due(&mut told, &[next], later_ms).len(), 1, "the next week is told again");

        let mut fresh = HashMap::new();
        let stale = Reading { observed_ms: Some(now_ms - 2 * 86_400_000), ..week(40.0, 6 * 3600) };
        let used_since = Reading { behind: true, ..week(40.0, 6 * 3600) };
        let other = Reading { active: false, ..week(40.0, 6 * 3600) };
        assert!(unused_due(&mut fresh, &[stale, used_since, other], now_ms).is_empty(), "an old reading, use after it, or an account not in use");

        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let cfg = TraySettings::default();
        let f = |tr| Format { cfg: &cfg, tr, app_remaining: false, warn_at: 70.0, currency: "USD", fx: 1.0, now_ms, tz: &tz, hour12: false };
        let (l, used, at) = &due[0];
        let clock = f(true).clock(*at).unwrap();
        assert_eq!(unused_text(l, *used, *at, &f(true)), ("Claude haftalık limit: %60 kullanılmadı".into(), format!("6 saat sonra ({clock}) sıfırlanacak. Kalan kısım sonraki haftaya geçmez.")));
        assert_eq!(unused_text(l, *used, *at, &f(false)).0, "Claude weekly limit: 60% unused");
    }

    #[test]
    fn a_week_that_starts_again_early_counts_as_a_reset() {
        let mut seen = HashMap::new();
        changes(&mut seen, &[read(Provider::Anthropic, "seven_day", 60.0, 3 * 86_400)], 70.0, NOW);
        assert_eq!(kinds(&changes(&mut seen, &[read(Provider::Anthropic, "seven_day", 100.0, 3 * 86_400 + 30)], 70.0, NOW)), ["full"]);
        let moved = [read(Provider::Anthropic, "seven_day", 100.0, 5 * 86_400)];
        assert!(changes(&mut seen, &moved, 70.0, NOW).is_empty(), "a reset time that moves while the limit stays full is not a new window");
        let restarted = [read(Provider::Anthropic, "seven_day", 2.0, 7 * 86_400)];
        assert_eq!(kinds(&changes(&mut seen, &restarted, 70.0, NOW)), ["reset"]);
    }

    #[test]
    fn a_week_tells_every_reset_it_was_used_in_and_five_hours_only_when_full() {
        let mut seen = HashMap::new();
        let week = |used, resets_in| [read(Provider::OpenAI, "seven_day", used, resets_in)];
        changes(&mut seen, &week(14.0, 3600), 70.0, NOW);
        assert_eq!(changes(&mut seen, &[], 70.0, NOW + 3601), [Alert::Reset { limit: Limit { provider: Provider::OpenAI, pool: "codex".into(), window: "seven_day".into(), account: None }, was_full: false }]);
        changes(&mut seen, &week(0.4, 7 * 86_400), 70.0, NOW + 3700);
        assert!(changes(&mut seen, &[], 70.0, NOW + 8 * 86_400).is_empty(), "a week nobody used resets quietly");

        let mut early = HashMap::new();
        changes(&mut early, &[read(Provider::Anthropic, "seven_day", 30.0, 3 * 86_400)], 70.0, NOW);
        let restarted = [read(Provider::Anthropic, "seven_day", 1.0, 7 * 86_400)];
        assert_eq!(kinds(&changes(&mut early, &restarted, 70.0, NOW)), ["reset"], "a week that starts again early");
        let moved = [read(Provider::Anthropic, "seven_day", 1.0, 9 * 86_400)];
        assert!(changes(&mut early, &moved, 70.0, NOW).is_empty(), "the reset time moving alone is no new week");

        let mut five = HashMap::new();
        changes(&mut five, &[read(Provider::Anthropic, "five_hour", 85.0, 3600)], 70.0, NOW);
        assert!(changes(&mut five, &[], 70.0, NOW + 3601).is_empty(), "a 5-hour limit that was not full resets quietly");

        let mut opus = HashMap::new();
        changes(&mut opus, &[read(Provider::Anthropic, "seven_day_opus", 40.0, 3600)], 70.0, NOW);
        assert!(changes(&mut opus, &[], 70.0, NOW + 3601).is_empty(), "a model's week ends with the whole week, which tells it");
    }

    #[test]
    fn switching_to_another_account_is_not_a_reset() {
        let mut seen = HashMap::new();
        let on = |account: &str, used, resets_in| Reading { account: Some(account.into()), ..read(Provider::Anthropic, "five_hour", used, resets_in) };
        changes(&mut seen, &[on("a", 90.0, 3600)], 70.0, NOW);
        assert_eq!(kinds(&changes(&mut seen, &[on("a", 100.0, 3600)], 70.0, NOW)), ["full"]);
        assert!(changes(&mut seen, &[on("b", 75.0, 9000)], 70.0, NOW).is_empty(), "b is only recorded");
        assert_eq!(kinds(&changes(&mut seen, &[on("b", 100.0, 9000)], 70.0, NOW)), ["full"]);
        assert!(changes(&mut seen, &[on("b", 100.0, 9000)], 70.0, NOW + 3601).is_empty(), "a's reset while b is in use and full stays quiet");
        let mut alone = HashMap::new();
        changes(&mut alone, &[on("a", 90.0, 3600)], 70.0, NOW);
        changes(&mut alone, &[on("a", 100.0, 3600)], 70.0, NOW);
        assert_eq!(kinds(&changes(&mut alone, &[], 70.0, NOW + 3601)), ["reset"], "no current reading at the reset: still told");
        assert_eq!(kinds(&changes(&mut seen, &[on("a", 100.0, 20_000)], 70.0, NOW + 3700)), ["full"], "a fills again after switching back");
    }

    #[test]
    fn only_limits_in_use_and_readings_from_the_current_window_count() {
        let mut seen = HashMap::new();
        let mut other = read(Provider::OpenAI, "five_hour", 10.0, 3600);
        other.active = false;
        let stale = read(Provider::Anthropic, "five_hour", 10.0, -60);
        changes(&mut seen, &[other.clone(), stale.clone()], 70.0, NOW);
        assert!(seen.is_empty());
        other.used = 100.0;
        assert!(changes(&mut seen, &[other], 70.0, NOW).is_empty());
    }

    #[test]
    fn the_settings_pick_the_kinds_and_windows_that_notify() {
        let mut seen = HashMap::new();
        let at = |used, window| [read(Provider::Anthropic, window, used, 3600)];
        changes(&mut seen, &at(10.0, "five_hour"), f64::INFINITY, NOW);
        assert_eq!(kinds(&changes(&mut seen, &at(95.0, "five_hour"), f64::INFINITY, NOW)), Vec::<&str>::new(), "no early warning");
        assert_eq!(kinds(&changes(&mut seen, &at(100.0, "five_hour"), f64::INFINITY, NOW)), ["full"]);

        let n = NotifySettings { full: false, seven_day: false, ..Default::default() };
        let limit = |window: &str| Limit { provider: Provider::Anthropic, pool: String::new(), window: window.into(), account: None };
        assert!(wanted(&Alert::Close { limit: limit("five_hour"), used: 80.0, fills_at_ms: None, resets_at: None }, &n));
        assert!(!wanted(&Alert::Full { limit: limit("five_hour"), resets_at: None }, &n));
        assert!(wanted(&Alert::Reset { limit: limit("five_hour"), was_full: true }, &n));
        assert!(!wanted(&Alert::Reset { limit: limit("seven_day"), was_full: false }, &n));
    }

    #[test]
    fn the_budget_notifies_once_at_80_percent_and_once_past_it_each_month() {
        let mut seen = None;
        assert_eq!(budget_change(&mut seen, "2026-11-01", 500.0, 85.0, 0), None, "the first check only records");
        assert_eq!(budget_change(&mut seen, "2026-11-01", 500.0, 90.0, 1), None);
        assert_eq!(budget_change(&mut seen, "2026-11-01", 500.0, 101.0, 2), Some(Step::Full));
        assert_eq!(budget_change(&mut seen, "2026-11-01", 500.0, 120.0, 3), None);
        assert_eq!(budget_change(&mut seen, "2026-12-01", 500.0, 2.0, 4), None, "a new month starts from below");
        assert_eq!(budget_change(&mut seen, "2026-12-01", 500.0, 80.0, 5), Some(Step::Close));
    }

    #[test]
    fn a_raised_budget_notifies_again_and_a_lowered_one_at_once() {
        let mut seen = None;
        budget_change(&mut seen, "2026-11-01", 500.0, 50.0, 0);
        assert_eq!(budget_change(&mut seen, "2026-11-01", 500.0, 102.0, 1), Some(Step::Full));
        assert_eq!(budget_change(&mut seen, "2026-11-01", 1000.0, 51.0, 2), None, "raised: $510 of $1000");
        assert_eq!(budget_change(&mut seen, "2026-11-01", 1000.0, 80.0, 3), Some(Step::Close));
        assert_eq!(budget_change(&mut seen, "2026-11-01", 1000.0, 100.0, 4), Some(Step::Full));
        assert_eq!(budget_change(&mut seen, "2026-11-01", 2000.0, 60.0, 5), None);
        assert_eq!(budget_change(&mut seen, "2026-11-01", 1000.0, 120.0, 6), Some(Step::Full), "lowered under the spend");
    }

    #[test]
    fn a_sign_out_is_told_at_once_and_again_only_after_a_sign_in() {
        let mut seen = HashSet::new();
        let codex = |state| [(Provider::Anthropic, SignIn::Out), (Provider::OpenAI, state)];
        let told = |seen: &mut HashSet<Provider>, state| newly_out(seen, &codex(state), |_| false);
        assert_eq!(told(&mut seen, SignIn::Out), vec![Provider::Anthropic, Provider::OpenAI], "the first read after a start");
        assert_eq!(told(&mut seen, SignIn::Out), vec![]);
        assert_eq!(told(&mut seen, SignIn::Unknown), vec![], "a read that timed out says nothing");
        assert_eq!(told(&mut seen, SignIn::Out), vec![], "still the same sign-out");
        assert_eq!(told(&mut seen, SignIn::Clear), vec![], "signed in to Codex");
        assert_eq!(told(&mut seen, SignIn::Out), vec![Provider::OpenAI], "signed out of Codex again");
        assert_eq!(sign_in_text(Provider::OpenAI, true).0, "Codex'te giriş yapın");
    }

    #[test]
    fn only_a_recent_reading_of_the_account_in_use_holds_a_sign_out_back() {
        let at = |age_ms: i64, active| Reading { observed_ms: Some(NOW * 1000 - age_ms), active, ..read(Provider::OpenAI, "seven_day", 33.0, 86_400) };
        let told = |r: Reading| {
            let live = |p| r.active && r.provider == p && r.observed_ms.is_some_and(|t| NOW * 1000 - t < LIVE_READING_MS);
            newly_out(&mut HashSet::new(), &[(Provider::OpenAI, SignIn::Out)], live)
        };
        assert_eq!(told(at(60_000, true)), vec![], "a minute old: the limits still arrive");
        assert_eq!(told(at(5 * 86_400_000, true)), vec![Provider::OpenAI], "five days old, its week still running");
        assert_eq!(told(at(60_000, false)), vec![Provider::OpenAI], "another account's");

        let mut seen = HashSet::new();
        newly_out(&mut seen, &[(Provider::OpenAI, SignIn::Out)], |_| true);
        assert_eq!(newly_out(&mut seen, &[(Provider::OpenAI, SignIn::Out)], |_| false), vec![Provider::OpenAI], "told once the reading ages");
    }

    #[test]
    fn a_full_account_points_to_the_one_with_room() {
        let r = tracker_core::analytics::Route {
            provider: Provider::Anthropic,
            from: Some("a".into()),
            from_room: 0.0,
            to: "b".into(),
            to_room: 88.0,
            five_hour: Some(0.0),
            seven_day: 12.4,
            renewed: false,
            observed_ms: None,
            behind: false,
        };
        let names = HashMap::from([("b".to_owned(), "Kişisel".to_owned())]);
        assert_eq!(route_text(&r, &names, true), "“Kişisel” ile devam edin: haftalık %12, 5 saatlik %0 dolu.");
        assert_eq!(route_text(&tracker_core::analytics::Route { renewed: true, ..r.clone() }, &HashMap::new(), false), "Continue with “b”: its week has started again.");
        let behind = tracker_core::analytics::Route { behind: true, ..r };
        assert_eq!(route_text(&behind, &names, true), "“Kişisel” ile devam edin: son okumada haftalık %12, 5 saatlik %0 doluydu. Sonra değişmiş olabilir.");
        assert_eq!(route_text(&behind, &HashMap::new(), false), "Continue with “b”: weekly 12%, 5-hour 0% used at its last reading. It may have changed since.");
    }

    #[test]
    fn texts_name_the_limit_and_avoid_suffixes_after_numbers() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let cfg = TraySettings::default();
        let f = |tr, remaining| Format { cfg: &cfg, tr, app_remaining: remaining, warn_at: 70.0, currency: "USD", fx: 1.0, now_ms: NOW * 1000, tz: &tz, hour12: false };
        let claude = Limit { provider: Provider::Anthropic, pool: String::new(), window: "five_hour".into(), account: None };
        let close = Alert::Close { limit: claude.clone(), used: 72.0, fills_at_ms: Some((NOW + 1800) * 1000), resets_at: Some(NOW + 3600) };
        let clock = |secs| f(true, false).clock(NOW + secs).unwrap();
        let (half, hour) = (clock(1800), clock(3600));
        assert_eq!(text(&close, &f(true, false)), ("Claude 5 saatlik limit: %72 kullanıldı".into(), format!("Bu hızla {half} civarında dolacak. Sıfırlanma: {hour}.")));
        assert_eq!(text(&close, &f(false, true)), ("Claude 5-hour limit: 28% left".into(), format!("At this pace it will fill around {half}. Resets: {hour}.")));
        let week = Limit { provider: Provider::OpenAI, pool: "codex".into(), window: "seven_day".into(), account: None };
        assert_eq!(text(&Alert::Full { limit: week.clone(), resets_at: None }, &f(true, false)), ("Codex haftalık limitiniz doldu".into(), String::new()));
        assert_eq!(text(&Alert::Reset { limit: week.clone(), was_full: true }, &f(false, false)).0, "Your Codex weekly limit has reset");
        assert_eq!(text(&Alert::Reset { limit: week, was_full: false }, &f(true, false)), ("Codex haftalık limitiniz sıfırlandı".into(), "Limitin tamamı yeniden kullanılabilir.".into()));
        assert_eq!(escape(r#"<a & "b">"#), "&lt;a &amp; &quot;b&quot;&gt;");

        let b = BudgetAlert { over: false, used_pct: 82.4, spent_usd: 412.0, budget_usd: 500.0, projected_usd: Some(610.0) };
        assert_eq!(budget_text(&b, &f(true, false)), ("Aylık bütçe: %82 kullanıldı".into(), "Bu ay $412,00 / $500,00. Bu hızla ay sonunda $610,00.".into()));
        let over = BudgetAlert { over: true, used_pct: 103.0, spent_usd: 515.0, projected_usd: None, ..b };
        assert_eq!(budget_text(&over, &f(false, false)), ("You are over your monthly budget".into(), "$515.00 of $500.00 this month.".into()));
    }

    #[test]
    fn each_cache_is_told_once_while_there_is_still_time() {
        const MIN: i64 = 60_000;
        let cache = |id: &str, expires_ms, ttl_ms| Cache { session_id: id.into(), project: "notes".into(), branch: Some("main".into()), ttl_ms, expires_ms, ..Cache::default() };
        let ids = |due: Vec<(&Cache, i64)>| due.into_iter().map(|(c, m)| (c.session_id.clone(), m)).collect::<Vec<_>>();
        let mut told = HashMap::new();
        let first = [cache("a", 10 * MIN, 5 * MIN), cache("b", 60 * MIN, 60 * MIN)];
        assert!(cache_due(&mut told, &first, 8 * MIN).is_empty(), "two minutes left");
        assert_eq!(ids(cache_due(&mut told, &first, 9 * MIN + 20_000)), [("a".into(), 1)]);
        assert!(cache_due(&mut told, &first, 9 * MIN + 40_000).is_empty(), "already told");
        let later = [cache("a", 15 * MIN, 5 * MIN), cache("b", 60 * MIN, 60 * MIN)];
        assert_eq!(ids(cache_due(&mut told, &later, 14 * MIN + 30_000)), [("a".into(), 1)], "a later request");
        assert!(cache_due(&mut told, &later, 15 * MIN).is_empty(), "run out");
        assert_eq!(ids(cache_due(&mut told, &later[1..], 55 * MIN)), [("b".into(), 5)], "each conversation on its own");
        assert_eq!(told.len(), 1, "one that ran out is forgotten");
        assert_eq!(cache_text(&first[0], 1, true), ("Önbellek 1 dakika sonra silinecek".into(), "notes (main)".into()));
        assert_eq!(cache_text(&cache("x", 0, 0), 5, false).0, "Cache runs out in 5 minutes");
    }

    static GLOBAL_STATE_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn a_late_failed_answer_takes_back_only_its_own_cache_notice() {
        let _guard = GLOBAL_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let id = "late-answer-session";
        let epoch = epoch();
        CACHE_TOLD.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id.into(), 2_000);
        // the first notice (expiry 1,000) failed only after the next expiry was told
        untell_cache(dir.path(), id, 1_000, epoch);
        assert_eq!(CACHE_TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap().get(id), Some(&2_000));
        untell_cache(dir.path(), id, 2_000, epoch.wrapping_sub(1));
        assert_eq!(CACHE_TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap().get(id), Some(&2_000), "from before a wipe");
        untell_cache(dir.path(), id, 2_000, epoch);
        assert_eq!(CACHE_TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap().get(id), None);
    }

    #[test]
    fn the_fable_week_is_named_and_follows_the_weekly_switch() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let cfg = TraySettings::default();
        let f = |tr| Format { cfg: &cfg, tr, app_remaining: false, warn_at: 70.0, currency: "USD", fx: 1.0, now_ms: NOW * 1000, tz: &tz, hour12: false };
        let hour = f(true).clock(NOW + 3600).unwrap();
        let fable = Limit { provider: Provider::Anthropic, pool: String::new(), window: "seven_day_fable".into(), account: None };
        let full = Alert::Full { limit: fable, resets_at: Some(NOW + 3600) };
        assert_eq!(text(&full, &f(true)), ("Claude Fable haftalık limitiniz doldu".into(), format!("Sıfırlanma: {hour}.")));
        assert_eq!(text(&full, &f(false)).0, "Your Claude Fable weekly limit is full");
        assert!(wanted(&full, &NotifySettings::default()));
    }

    #[test]
    fn limit_tag_distinguishes_accounts_with_short_suffix() {
        let bare = Limit { provider: Provider::Anthropic, pool: String::new(), window: "five_hour".into(), account: None };
        assert_eq!(bare.tag(), "anthropic--five_hour");
        let a = Limit { account: Some("0123456789abcdef".into()), ..bare.clone() };
        let b = Limit { account: Some("fedcba9876543210".into()), ..bare };
        assert_eq!(a.tag(), "anthropic--five_hour-01234567");
        assert_eq!(b.tag(), "anthropic--five_hour-fedcba98");
        assert_ne!(a.tag(), b.tag());
        assert_eq!(target(&a.tag()), "limits");
    }

    #[test]
    fn forget_clears_signed_out_and_bumps_epoch() {
        let _guard = GLOBAL_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let before = epoch();
        SIGNED_OUT.lock().unwrap_or_else(|e| e.into_inner()).insert(Provider::OpenAI);
        forget(dir.path());
        assert_ne!(epoch(), before);
        assert!(SIGNED_OUT.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
    }

    #[test]
    fn forget_recovers_from_poisoned_alert_mutexes() {
        let _guard = GLOBAL_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let _ = std::panic::catch_unwind(|| {
            let mut g = SIGNED_OUT.lock().unwrap_or_else(|e| e.into_inner());
            g.insert(Provider::Anthropic);
            panic!("simulated panic while holding SIGNED_OUT");
        });
        assert!(SIGNED_OUT.is_poisoned());
        forget(dir.path());
        assert!(SIGNED_OUT.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
        SIGNED_OUT.clear_poison();
    }

    #[test]
    fn tag_cache_uses_bounded_per_prefix_fifo_eviction() {
        let mut cache = TagCache::new(PREFIX_CAP);
        cache.insert("budget".into(), 100);
        cache.insert("anthropic--five_hour".into(), 101);
        for i in 1..=10 {
            cache.insert(format!("cache-s{i}"), i);
            cache.insert(format!("handoff-h{i}"), 1000 + i);
            cache.insert(format!("resume-r{i}"), 2000 + i);
        }
        // oldest two of each prefix evicted; newest 8 stay intact (not wiped all at once)
        for prefix in ["cache-s", "handoff-h", "resume-r"] {
            assert!(cache.get(&format!("{prefix}1")).is_none(), "{prefix}1 should be evicted");
            assert!(cache.get(&format!("{prefix}2")).is_none(), "{prefix}2 should be evicted");
            for i in 3..=10 {
                assert!(cache.get(&format!("{prefix}{i}")).is_some(), "{prefix}{i} should remain");
            }
        }
        // non-prefixed tags stay untouched
        assert_eq!(cache.get("budget"), Some(&100));
        assert_eq!(cache.get("anthropic--five_hour"), Some(&101));

        // refreshing an existing tag moves it to the back of the FIFO queue
        cache.insert("cache-s3".into(), 33);
        cache.insert("cache-s11".into(), 11);
        assert_eq!(cache.get("cache-s3"), Some(&33), "refreshed tag stays");
        assert!(cache.get("cache-s4").is_none(), "next oldest unrefreshed tag is evicted");
        assert_eq!(cache.get("cache-s11"), Some(&11));
        assert!(cache.iter().any(|(k, v)| k == "cache-s11" && *v == 11));
    }

    #[test]
    fn windows_toast_tag_caps_length_at_64_utf16_units_deterministically() {
        assert_eq!(windows_toast_tag("cache-short"), "cache-short");
        let exact = "a".repeat(64);
        assert_eq!(windows_toast_tag(&exact), exact);
        let long_a = format!("cache-{}-a", "x".repeat(70));
        let long_b = format!("cache-{}-b", "x".repeat(70));
        let tag_a = windows_toast_tag(&long_a);
        let tag_b = windows_toast_tag(&long_b);
        assert!(tag_a.encode_utf16().count() <= 64, "{tag_a}");
        assert!(tag_b.encode_utf16().count() <= 64, "{tag_b}");
        assert_ne!(tag_a, tag_b, "distinct long tags stay distinct after truncation");
        assert!(tag_a.starts_with("cache-"));
    }

    #[test]
    fn notification_clicks_open_their_target_page() {
        assert_eq!(target("budget"), "overview");
        assert_eq!(target("cache-abc"), "cache");
        assert_eq!(target("resume-s1"), "automations:resume");
        assert_eq!(target("handoff-h1"), "automations:handoff");
        assert_eq!(target("limit-claude"), "limits");
    }

    #[test]
    fn daily_and_thirty_day_windows_produce_localized_alert_texts_and_follow_settings() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let cfg = TraySettings::default();
        let f = |tr| Format { cfg: &cfg, tr, app_remaining: false, warn_at: 70.0, currency: "USD", fx: 1.0, now_ms: NOW * 1000, tz: &tz, hour12: false };

        let daily = Limit { provider: Provider::OpenAI, pool: "codex".into(), window: "one_day".into(), account: None };
        let monthly = Limit { provider: Provider::OpenAI, pool: "codex".into(), window: "thirty_day".into(), account: None };

        let daily_close = Alert::Close { limit: daily.clone(), used: 80.0, fills_at_ms: None, resets_at: None };
        assert_eq!(text(&daily_close, &f(false)).0, "Codex daily limit: 80% used");
        assert_eq!(text(&daily_close, &f(true)).0, "Codex günlük limit: %80 kullanıldı");
        assert_eq!(text(&Alert::Full { limit: daily.clone(), resets_at: None }, &f(false)).0, "Your Codex daily limit is full");
        assert_eq!(text(&Alert::Reset { limit: daily, was_full: true }, &f(true)).0, "Codex günlük limitiniz sıfırlandı");

        let monthly_close = Alert::Close { limit: monthly.clone(), used: 85.0, fills_at_ms: None, resets_at: None };
        assert_eq!(text(&monthly_close, &f(false)).0, "Codex 30-day limit: 85% used");
        assert_eq!(text(&monthly_close, &f(true)).0, "Codex 30 günlük limit: %85 kullanıldı");
        assert_eq!(text(&Alert::Full { limit: monthly, resets_at: None }, &f(true)).0, "Codex 30 günlük limitiniz doldu");

        let no_weekly = NotifySettings { seven_day: false, ..NotifySettings::default() };
        assert!(wanted(&daily_close, &no_weekly), "daily window stays enabled when weekly alerts are off");
        assert!(!wanted(&monthly_close, &no_weekly), "30-day window follows the weekly/long-window switch");
        assert!(wanted(&monthly_close, &NotifySettings::default()));
    }
}
