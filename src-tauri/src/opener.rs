//! Opens Claude's five-hour window at a set time of day. The window starts with the first request
//! and ends five hours later, so one small request early in the morning puts the reset in the
//! middle of the working day. The request goes through the user's own Claude Code.

use crate::settings::{OpenerSettings, Settings};
use crate::state::AppState;
use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tracker_core::capture::claude_usage;
use tracker_core::discovery::{Env, SourceId};
use tracker_core::accounts::Account;
use tracker_core::analytics::{self, LimitState, LimitView};
use tracker_core::model::{Accuracy, LimitSnapshot, Provider};
use tracker_core::plans::PlansFile;

const LOG_KEY: &str = "window_opener_runs";
const KEPT: usize = 30;
/// A time missed by more than this (the computer slept, the app was closed) is let go: the
/// window would open too late for what the time was chosen for.
const GRACE_MS: i64 = 15 * 60_000;
const TIMEOUT: Duration = Duration::from_secs(60);
const TRIES: usize = 3;
const RETRY_MS: i64 = 3 * 60_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Run {
    at_ms: i64,
    /// The local day it ran for, `YYYY-MM-DD`; `None` for one started by hand.
    day: Option<String>,
    /// "sent": the request went out; "open": a window was already open, so none was sent; "failed".
    outcome: String,
    /// When the window ends, as Claude named it.
    resets_ms: Option<i64>,
    /// The request's tokens, in and out.
    tokens: Option<u64>,
    error: Option<String>,
    /// The account the request went with, when its sign-in was known.
    #[serde(default)]
    account: Option<String>,
}

#[derive(Default)]
struct Book {
    loaded: bool,
    runs: Vec<Run>,
    running: bool,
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
    b.runs = state.db().setting(LOG_KEY).ok().flatten().and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
}

fn save(state: &AppState, b: &mut Book) {
    let extra = b.runs.len().saturating_sub(KEPT);
    b.runs.drain(..extra);
    if let Err(e) = state.db().set_setting(LOG_KEY, &serde_json::to_string(&b.runs).unwrap_or_default()) {
        log::warn!("could not keep the window opener's runs: {e}");
    }
}

fn day_of<Tz: TimeZone>(t: &DateTime<Tz>) -> String {
    t.date_naive().format("%Y-%m-%d").to_string()
}

/// The moment the opener runs on the day `days` after `now`'s, if it runs that day. A time the
/// clock skips that day (daylight saving) has none.
fn scheduled<Tz: TimeZone>(o: &OpenerSettings, now: &DateTime<Tz>, days: i64) -> Option<DateTime<Tz>> {
    let date = now.date_naive() + Days::days(days);
    if !o.days.contains(&(date.weekday().number_from_monday() as u8)) {
        return None;
    }
    let time = NaiveTime::from_num_seconds_from_midnight_opt(u32::from(o.minute) * 60, 0)?;
    date.and_time(time).and_local_timezone(now.timezone()).earliest()
}

/// The tries already made for the run of the day of `at`.
fn tries_of<'a, Tz: TimeZone>(runs: &'a [Run], at: &DateTime<Tz>) -> Vec<&'a Run> {
    let day = day_of(at);
    runs.iter().filter(|r| r.day.as_deref() == Some(&day)).collect()
}

/// The day to run for now: its time has come, not more than the grace ago, and its run is not
/// done yet. One that failed (no network right after the computer woke, say) is tried again a
/// few minutes later, three times in all. A time just before midnight keeps both into the next day.
fn due<Tz: TimeZone>(o: &OpenerSettings, runs: &[Run], now: &DateTime<Tz>) -> Option<String> {
    let now_ms = now.timestamp_millis();
    [0, -1].into_iter().find_map(|d| {
        let at = scheduled(o, now, d)?;
        let tries = tries_of(runs, &at);
        let again = tries.len() < TRIES && tries.iter().all(|r| r.outcome == "failed" && now_ms - r.at_ms >= RETRY_MS);
        ((0..GRACE_MS).contains(&(now_ms - at.timestamp_millis())) && again).then(|| day_of(&at))
    })
}

/// The next time it runs, looking a week ahead, by the rule [`due`] goes by: a day's run is over
/// once one went out or found a window open, or after the last try; a try that failed is made
/// again a little later, while the time is not missed.
fn next_ms<Tz: TimeZone>(o: &OpenerSettings, runs: &[Run], now: &DateTime<Tz>) -> Option<i64> {
    let now_ms = now.timestamp_millis();
    (-1..=7).filter_map(|d| Some((d, scheduled(o, now, d)?))).find_map(|(d, at)| {
        let t = at.timestamp_millis();
        if d > 0 {
            return Some(t);
        }
        let tries = tries_of(runs, &at);
        let over = tries.len() >= TRIES || tries.iter().any(|r| r.outcome != "failed");
        let again = tries.iter().map(|r| r.at_ms + RETRY_MS).max().map_or(t, |a| a.max(t));
        (!over && now_ms - t < GRACE_MS && again - t < GRACE_MS).then_some(again)
    })
}

/// When the window the opener's own earlier request opened for `account` ends, if it is still open.
fn opened_until(runs: &[Run], account: Option<&str>, now: i64) -> Option<i64> {
    runs.iter().filter(|r| r.outcome == "sent" && account.is_some() && r.account.as_deref() == account).filter_map(|r| r.resets_ms).filter(|&r| r > now).max()
}

/// A failure in words the card can show in the user's language.
fn error_code(e: &str) -> String {
    match e {
        e if e.starts_with("claude did not answer in time") => "claude_timeout".into(),
        e if e.starts_with("claude stopped before answering") => "claude_stopped".into(),
        e if e.starts_with("cannot start claude") => "claude_not_started".into(),
        e => e.to_owned(),
    }
}

/// A reading with its owner.
type Owned<'a> = &'a (LimitSnapshot, Option<String>);

/// When the window of the account the request would go to ends, if its readings show one open
/// now. `target` is that account when its sign-in is known; another account's open window says
/// nothing about it. Without a known account the readings count only while they are all one
/// account's.
fn open_until(limits: &[(LimitSnapshot, Option<String>)], target: Option<&str>, now: i64) -> Option<i64> {
    // each tool's newest reading of an owner: an older one of another source may name a window
    // that started again early, while a newer reading without a reset time does not shadow an
    // older live reading that carries a valid future reset time
    let mut newest: std::collections::HashMap<(tracker_core::model::Tool, Option<&str>), Owned> = std::collections::HashMap::new();
    let rank = |l: &LimitSnapshot| (l.resets_at_ms().is_some(), l.ts_ms);
    for r in limits.iter().filter(|(l, _)| l.provider == Provider::Anthropic && l.window == "five_hour") {
        let e = newest.entry((r.0.tool, r.1.as_deref())).or_insert(r);
        if rank(&r.0) > rank(&e.0) {
            *e = r;
        }
    }
    let five: Vec<Owned> = newest.into_values().collect();
    let owners: std::collections::BTreeSet<Option<&str>> = five.iter().map(|(_, o)| o.as_deref()).collect();
    let counts = |owner: Option<&str>| match target {
        Some(t) => owner == Some(t),
        None => owners.len() == 1,
    };
    five.iter().filter(|(_, o)| counts(o.as_deref())).filter_map(|(l, _)| l.resets_at_ms()).filter(|&r| r > now).max()
}

/// Whether the request would go to Claude on a plan rather than at API rates. The account it goes
/// to decides first: a plan chosen for it, then the provider's plan (none chosen anywhere counts as
/// a plan), then the plan its newest reading names while Claude has several accounts, as the
/// Limits page lists them (`onSubscription`). While that account is not known, only the
/// provider's plan counts: another account's plan says nothing of it.
fn on_plan(s: &Settings, account: Option<&str>, accounts: &[Account]) -> bool {
    let api = |p: &str| p == "api";
    let provider = s.plans.get("anthropic").map(String::as_str);
    let Some(a) = account else { return !provider.is_some_and(api) };
    if let Some(own) = s.account_plans.get(a) {
        return !api(own);
    }
    if !provider.is_some_and(api) {
        return true;
    }
    accounts.iter().any(|x| x.provider == Provider::Anthropic && x.id.as_deref() == Some(a) && x.read_plan.as_deref().is_some_and(|p| !p.is_empty() && !api(p)))
}

/// Whether the account the request would go to has a five-hour limit to open: its plan has one, or
/// a current reading lists one (Ultra keeps one until the account is verified). The plan is settled as
/// the Limits page settles it, and one not known counts as having one.
fn has_five_hour(s: &Settings, account: Option<&str>, views: &[LimitView]) -> bool {
    let mine: Vec<&LimitView> = views
        .iter()
        // as the account suggestion weighs them: a limit the user set here is no reading of the plan
        .filter(|v| v.provider == Provider::Anthropic && v.limit_id.is_empty() && v.accuracy != Accuracy::Estimated)
        .filter(|v| account.is_none() || v.account.is_none() || v.account.as_deref() == account)
        .collect();
    // a window that ended shows a limit the account had, not that its plan still has one
    if mine.iter().any(|v| v.window == "five_hour" && matches!(v.state, LimitState::Fresh | LimitState::Behind)) {
        return true;
    }
    let read = mine.iter().filter(|v| v.plan.is_some()).max_by_key(|v| v.observed_ms).and_then(|v| v.plan.as_deref());
    let plans = PlansFile::bundled();
    let chosen = account.and_then(|a| s.account_plans.get(a)).map(String::as_str);
    let plan = plans.account_plan(Provider::Anthropic, chosen, read, s.plans.get("anthropic").map(String::as_str));
    plan.and_then(|p| plans.find(Provider::Anthropic, &p)).is_none_or(|p| p.windows.iter().any(|w| w == "five_hour"))
}

/// Sends the request, unless a scheduled run finds a window already open: then there is nothing to open.
/// None when the run was called off before the request went out: "Delete all data" came, or a
/// scheduled run's opener, source or setup is no longer on.
fn run(app: &AppHandle, day: Option<String>, earlier: &[Run], wipes: u64) -> Option<Run> {
    use crate::capture::CliSignIn;
    let state = app.state::<AppState>();
    let s = state.settings.read().unwrap().clone();
    let at_ms = now_ms();
    let sign_in = crate::capture::claude_cli_sign_in(&s);
    let account = match &sign_in {
        CliSignIn::Account(a) => Some(a.clone()),
        _ => None,
    };
    let base = Run { at_ms, day: day.clone(), outcome: "failed".into(), resets_ms: None, tokens: None, error: None, account: account.clone() };
    // a request billed by use opens no plan window
    if sign_in == CliSignIn::OwnKey {
        return Some(Run { error: Some("claude_own_key".into()), ..base });
    }
    let limits = state.db().latest_owned_limits().unwrap_or_default();
    // one account per provider lists none, as on the Limits page
    let accounts = if day.is_some() { tracker_core::accounts::accounts(&state.db()).unwrap_or_default() } else { Vec::new() };
    // a scheduled run sends nothing while Claude is set to API rates here; "Open now" is asked for
    if day.is_some() && !on_plan(&s, account.as_deref(), &accounts) {
        return Some(Run { error: Some("claude_api_plan".into()), ..base });
    }
    let views = if day.is_some() { analytics::limits_summary(&state.db(), &state.book.read().unwrap(), at_ms, &s.thresholds).unwrap_or_default() } else { Vec::new() };
    // a scheduled run sends nothing to an account without a five-hour limit: there is no window to open
    if day.is_some() && !has_five_hour(&s, account.as_deref(), &views) {
        return Some(Run { error: Some("claude_no_five_hour".into()), ..base });
    }
    let open = || open_until(&limits, account.as_deref(), at_ms).or_else(|| opened_until(earlier, account.as_deref(), at_ms));
    if day.is_some()
        && let Some(resets) = open()
    {
        return Some(Run { outcome: "open".into(), resets_ms: Some(resets), ..base });
    }
    let Some(bin) = crate::capture::claude_binary(&s) else { return Some(Run { error: Some("claude_not_found".into()), ..base }) };
    let work = state.data_dir.join("claude-usage");
    if let Err(e) = std::fs::create_dir_all(&work) {
        return Some(Run { error: Some(e.to_string()), ..base });
    }
    let config = claude_usage::config_dir(&Env::from_system(), &s.extra_paths);
    // asked again right before the request goes out: the settings may have changed meanwhile
    // a plan changed to API or to one without a five-hour limit meanwhile also stops a scheduled run here
    let go = || {
        let now = state.settings.read().unwrap();
        state.capture.wipes.load(std::sync::atomic::Ordering::SeqCst) == wipes
            && (day.is_none() || (may_run(&now) && on_plan(&now, account.as_deref(), &accounts) && has_five_hour(&now, account.as_deref(), &views)))
    };
    match claude_usage::open_window(&bin, &work, config.as_deref(), TIMEOUT, &go) {
        Ok(o) => Some(Run { outcome: "sent".into(), resets_ms: o.resets_at.map(|r| r * 1000), tokens: Some(o.tokens), ..base }),
        Err(claude_usage::UsageError::Stopped) => None,
        Err(e) => Some(Run { error: Some(error_code(&e.to_string())), ..base }),
    }
}

/// A day's run goes ahead only while the setup is done, the opener is on and Claude Code is read,
/// as the app's other background Claude requests do.
fn may_run(s: &Settings) -> bool {
    s.window_opener.enabled && crate::capture::reads_allowed(s, &[SourceId::ClaudeCode])
}

struct RunningGuard(bool);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        if self.0 {
            BOOK.lock().unwrap_or_else(|e| e.into_inner()).running = false;
        }
    }
}

/// One run at a time; its outcome is kept and the limits are read again.
fn run_and_keep(app: &AppHandle, day: Option<String>) -> Option<Run> {
    let state = app.state::<AppState>();
    let wipes = state.capture.wipes.load(std::sync::atomic::Ordering::SeqCst);
    let earlier = {
        let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
        load(&state, &mut b);
        // a day's run that waited is checked again: the opener, the source or the data may be gone
        if b.running || (day.is_some() && !may_run(&state.settings.read().unwrap())) {
            return None;
        }
        b.running = true;
        b.runs.clone()
    };
    let mut running = RunningGuard(true);
    let done = run(app, day, &earlier, wipes);
    let _writing = state.writer_read();
    let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    b.running = false;
    running.0 = false;
    let Some(done) = done else {
        log::info!("window opener: called off before the request");
        return None;
    };
    log::info!("window opener: {}", done.outcome);
    // "Delete all data" came while it ran: its record goes with the rest
    let keep = state.capture.wipes.load(std::sync::atomic::Ordering::SeqCst) == wipes && state.settings.read().unwrap().onboarded;
    if keep {
        b.runs.push(done.clone());
        save(&state, &mut b);
    }
    drop(b);
    drop(_writing);
    if keep {
        crate::capture::wake_claude(app);
        let _ = app.emit("data-changed", ());
    }
    Some(done)
}

/// Called with every tray refresh: starts the day's run when its time has come.
pub fn tick(app: &AppHandle, s: &Settings, _now: i64) {
    if !may_run(s) {
        return;
    }
    let state = app.state::<AppState>();
    let day = {
        let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
        load(&state, &mut b);
        if b.running {
            return;
        }
        due(&s.window_opener, &b.runs, &Local::now())
    };
    if let Some(day) = day {
        let app = app.clone();
        // the request can take a while; the tray goes on meanwhile
        std::thread::spawn(move || run_and_keep(&app, Some(day)));
    }
}

#[derive(Debug, Serialize)]
pub struct OpenerInfo {
    /// Claude Code was found, so a request can be sent.
    available: bool,
    running: bool,
    /// The next time it runs; `None` while it is off or Claude Code is not read.
    next_ms: Option<i64>,
    /// The latest runs, the newest first.
    runs: Vec<Run>,
    /// The hours Claude is used on the days it runs, and when to open a window for them.
    day: Option<tracker_core::insights::WorkingDay>,
}

fn info(state: &AppState) -> OpenerInfo {
    let s = state.settings.read().unwrap().clone();
    // the record only: the tray's tick waits on it, not on the reads below
    let (running, runs) = {
        let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
        load(state, &mut b);
        (b.running, b.runs.clone())
    };
    OpenerInfo {
        available: crate::capture::claude_binary(&s).is_some(),
        running,
        next_ms: may_run(&s).then(|| next_ms(&s.window_opener, &runs, &Local::now())).flatten(),
        runs: runs.iter().rev().take(5).cloned().collect(),
        day: tracker_core::insights::working_day(&state.db(), Local::now().timestamp_millis(), &Local, &s.window_opener.days).ok().flatten(),
    }
}

#[tauri::command]
pub async fn window_opener_info(app: AppHandle) -> Result<OpenerInfo, String> {
    tauri::async_runtime::spawn_blocking(move || info(&app.state::<AppState>())).await.map_err(|e| e.to_string())
}

/// Sends the request now, whatever the time: from the main window, to try it out.
#[tauri::command]
pub async fn open_window_now(window: WebviewWindow, app: AppHandle) -> Result<OpenerInfo, String> {
    if window.label() != crate::windows::MAIN {
        return Err("not_allowed".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        run_and_keep(&app, None).ok_or_else(|| "running".to_owned())?;
        Ok(info(&app.state::<AppState>()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Delete all data" takes the record of runs too.
pub fn forget(state: &AppState) {
    let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    b.runs.clear();
    b.loaded = true;
    save(state, &mut b);
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use tracker_core::model::{Accuracy, Tool};

    fn at(text: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn ran(day: &str) -> Run {
        Run { at_ms: 0, day: Some(day.into()), outcome: "sent".into(), resets_ms: None, tokens: None, error: None, account: None }
    }

    #[test]
    fn a_scheduled_run_follows_the_plan_of_the_account_it_goes_to() {
        // listed only while Claude has several accounts, as the Limits page shows them
        let listed = |id: &str, plan: Option<&str>| Account { provider: Provider::Anthropic, id: Some(id.into()), first_ms: 0, last_ms: 0, requests: 0, active: false, read_plan: plan.map(str::to_owned) };
        let mut s = Settings::default();
        assert!(on_plan(&s, Some("a1"), &[]), "no plan chosen counts as a plan");
        assert!(on_plan(&s, None, &[]));
        s.account_plans.insert("a1".into(), "api".into());
        assert!(!on_plan(&s, Some("a1"), &[listed("a1", Some("max"))]), "its own API choice wins over the provider's plan and a reading");
        s.account_plans.clear();
        s.plans.insert("anthropic".into(), "api".into());
        assert!(!on_plan(&s, Some("a1"), &[]), "one account: the provider's API choice, whatever it read before");
        assert!(on_plan(&s, Some("a1"), &[listed("a1", Some("max")), listed("a2", None)]), "one of several, its reading names a plan");
        assert!(!on_plan(&s, Some("a1"), &[listed("a1", Some("api")), listed("a2", None)]), "a reading that says API is no plan");
        assert!(!on_plan(&s, Some("a1"), &[listed("a1", None), listed("a2", Some("max"))]), "another account's reading says nothing of it");
        assert!(!on_plan(&s, None, &[listed("a2", Some("max"))]), "nor while the account is not known");
        s.account_plans.insert("a1".into(), "max5x".into());
        assert!(on_plan(&s, Some("a1"), &[]), "a plan of its own");
    }

    #[test]
    fn a_scheduled_run_skips_an_account_without_a_five_hour_limit() {
        use tracker_core::analytics::Totals;
        let read = |account: Option<&str>, window: &str, state: LimitState| LimitView {
            provider: Provider::Anthropic,
            account: account.map(str::to_owned),
            active: true,
            limit_id: String::new(),
            local_usage: true,
            window: window.into(),
            window_minutes: None,
            used_pct: Some(10.0),
            resets_at: None,
            observed_ms: Some(1),
            source: "claude_usage".into(),
            status: None,
            plan: Some("max".into()),
            accuracy: Accuracy::Captured,
            state,
            window_start_ms: None,
            window_usage: Totals::default(),
            usage_since: Totals::default(),
            forecast: None,
            projects: Vec::new(),
            unlogged_pct: None,
            blocked: false,
        };
        let fresh = LimitState::Fresh;
        let week = [read(None, "seven_day", fresh)];
        let mut s = Settings::default();
        assert!(has_five_hour(&s, None, &week), "a plan not known: \"max\" is Max 5x or Ultra");
        s.plans.insert("anthropic".into(), "max5x".into());
        assert!(has_five_hour(&s, None, &week), "Max 5x");
        s.plans.insert("anthropic".into(), "pro".into());
        assert!(has_five_hour(&s, None, &[]), "Pro without a reading");
        s.plans.insert("anthropic".into(), "max20x".into());
        assert!(!has_five_hour(&s, None, &week), "Ultra, one account read on its week alone");
        assert!(!has_five_hour(&s, None, &[week[0].clone(), read(None, "five_hour", LimitState::Stale)]), "a five-hour reading left from its Max days");
        assert!(!has_five_hour(&s, None, &[week[0].clone(), read(None, "five_hour", LimitState::Reset)]), "a five-hour window that ended");
        assert!(has_five_hour(&s, None, &[week[0].clone(), read(None, "five_hour", LimitState::Behind)]), "a current one with requests after it");
        assert!(has_five_hour(&s, None, &[week[0].clone(), read(None, "five_hour", fresh)]), "a current one: a limit held until it is verified");
        let set_here = LimitView { accuracy: Accuracy::Estimated, source: "user_threshold".into(), ..read(None, "five_hour", fresh) };
        assert!(!has_five_hour(&s, None, &[week[0].clone(), set_here]), "a limit set in the app is no reading");

        // several accounts: the one the request goes to decides, by its own plan
        s.plans.insert("anthropic".into(), "max5x".into());
        s.account_plans.insert("a1".into(), "max20x".into());
        let two = [read(Some("a1"), "seven_day", fresh), read(Some("a2"), "five_hour", fresh), read(Some("a2"), "seven_day", fresh)];
        assert!(!has_five_hour(&s, Some("a1"), &two), "another account's five hours say nothing of it");
        assert!(has_five_hour(&s, Some("a2"), &two));
    }

    #[test]
    fn one_account_s_plan_reaches_the_five_hour_check_as_the_limits_page_reads_it() {
        use tracker_core::model::Tool;
        use tracker_core::pricing::PriceBook;
        use tracker_core::store::Store;
        let now = 1_791_000_000_000;
        let snap = |window: &str, resets_ms: i64| LimitSnapshot {
            ts_ms: now - 60_000,
            provider: Provider::Anthropic,
            tool: Tool::ClaudeCode,
            account: None,
            limit_id: String::new(),
            window: window.into(),
            used_pct: Some(10.0),
            resets_at: Some(resets_ms / 1000),
            status: None,
            plan: Some("max".into()),
            source: "claude_usage".into(),
            accuracy: Accuracy::Captured,
        };
        let views = |snaps: &[LimitSnapshot]| {
            let mut store = Store::open_in_memory().unwrap();
            let mut tx = store.transaction().unwrap();
            tx.insert_limits(snaps).unwrap();
            tx.commit().unwrap();
            analytics::limits_view(&store, &PriceBook::default_book(), now, &[]).unwrap()
        };
        let week = views(&[snap("seven_day", now + 3 * 86_400_000)]);
        let mut s = Settings::default();
        assert!(has_five_hour(&s, None, &week), "\"max\" alone may be Max 5x");
        s.plans.insert("anthropic".into(), "max20x".into());
        assert!(!has_five_hour(&s, None, &week), "Ultra");
        let both = views(&[snap("seven_day", now + 3 * 86_400_000), snap("five_hour", now + 3_600_000)]);
        assert!(has_five_hour(&s, None, &both), "a five-hour window it still reads");
        // the status line's reading of a window that ended an hour ago, without a plan name
        let ended = LimitSnapshot { ts_ms: now - 2 * 3_600_000, plan: None, source: "claude_statusline".into(), ..snap("five_hour", now - 3_600_000) };
        let old = views(&[LimitSnapshot { plan: Some("ultra".into()), ..snap("seven_day", now + 3 * 86_400_000) }, ended]);
        assert!(old.iter().any(|v| v.window == "five_hour" && v.state == LimitState::Reset), "{old:?}");
        assert!(!has_five_hour(&s, None, &old), "a five-hour window that ended before the week was read");
    }

    #[test]
    fn it_runs_once_at_its_time_on_its_days_and_lets_a_missed_time_go() {
        let o = OpenerSettings { enabled: true, minute: 6 * 60, days: vec![1, 2, 3, 4, 5], ..Default::default() };
        // 2026-11-13 is a Friday
        assert_eq!(due(&o, &[], &at("2026-11-13T05:59:59+03:00")), None, "not yet");
        assert_eq!(due(&o, &[], &at("2026-11-13T06:00:00+03:00")).as_deref(), Some("2026-11-13"));
        assert_eq!(due(&o, &[], &at("2026-11-13T06:14:59+03:00")).as_deref(), Some("2026-11-13"), "a little late still counts");
        assert_eq!(due(&o, &[], &at("2026-11-13T06:15:00+03:00")), None, "the computer woke too late");
        assert_eq!(due(&o, &[ran("2026-11-13")], &at("2026-11-13T06:00:20+03:00")), None, "once a day");
        assert_eq!(due(&o, &[ran("2026-11-12")], &at("2026-11-13T06:00:20+03:00")).as_deref(), Some("2026-11-13"));
        assert_eq!(due(&o, &[Run { day: None, ..ran("") }], &at("2026-11-13T06:00:20+03:00")).as_deref(), Some("2026-11-13"), "one started by hand is not the day's");
        assert_eq!(due(&o, &[], &at("2026-11-14T06:00:00+03:00")), None, "not on a Saturday");
        // a run that failed is tried again a little later, three times in all
        let failed = |clock: &str| Run { at_ms: at(clock).timestamp_millis(), outcome: "failed".into(), ..ran("2026-11-13") };
        let first = failed("2026-11-13T06:00:10+03:00");
        assert_eq!(due(&o, std::slice::from_ref(&first), &at("2026-11-13T06:02:00+03:00")), None, "too soon");
        assert_eq!(due(&o, std::slice::from_ref(&first), &at("2026-11-13T06:03:10+03:00")).as_deref(), Some("2026-11-13"));
        let two = [first.clone(), failed("2026-11-13T06:03:20+03:00")];
        assert_eq!(due(&o, &two, &at("2026-11-13T06:06:20+03:00")).as_deref(), Some("2026-11-13"));
        let three = [two[0].clone(), two[1].clone(), failed("2026-11-13T06:06:30+03:00")];
        assert_eq!(due(&o, &three, &at("2026-11-13T06:09:30+03:00")), None, "three tries are enough");
        let sent = [first, Run { at_ms: at("2026-11-13T06:03:20+03:00").timestamp_millis(), ..ran("2026-11-13") }];
        assert_eq!(due(&o, &sent, &at("2026-11-13T06:09:30+03:00")), None, "the second try went out");
    }

    #[test]
    fn the_next_run_is_the_next_chosen_day() {
        let o = OpenerSettings { enabled: true, minute: 6 * 60 + 30, days: vec![1, 5], ..Default::default() };
        let ms = |t: &str| Some(at(t).timestamp_millis());
        assert_eq!(next_ms(&o, &[], &at("2026-11-13T05:00:00+03:00")), ms("2026-11-13T06:30:00+03:00"));
        assert_eq!(next_ms(&o, &[], &at("2026-11-13T06:35:00+03:00")), ms("2026-11-13T06:30:00+03:00"), "due now");
        assert_eq!(next_ms(&o, &[ran("2026-11-13")], &at("2026-11-13T06:35:00+03:00")), ms("2026-11-16T06:30:00+03:00"), "done for today: Monday");
        assert_eq!(next_ms(&o, &[], &at("2026-11-13T07:00:00+03:00")), ms("2026-11-16T06:30:00+03:00"), "missed today");
        assert_eq!(next_ms(&o, &[], &at("2026-11-16T06:30:00+03:00")), ms("2026-11-16T06:30:00+03:00"));
        let never = OpenerSettings { days: Vec::new(), ..o.clone() };
        assert_eq!(next_ms(&never, &[], &at("2026-11-13T05:00:00+03:00")), None);

        // the time moved to later after today's run went out: nothing more is sent today, so none is promised
        let afternoon = OpenerSettings { minute: 15 * 60, ..o.clone() };
        assert_eq!(next_ms(&afternoon, &[ran("2026-11-13")], &at("2026-11-13T10:00:00+03:00")), ms("2026-11-16T15:00:00+03:00"));
        assert_eq!(due(&afternoon, &[ran("2026-11-13")], &at("2026-11-13T15:00:10+03:00")), None);
        // a try that failed is made again in a few minutes, and the card says so
        let failed = |clock: &str| Run { at_ms: at(clock).timestamp_millis(), outcome: "failed".into(), ..ran("2026-11-13") };
        assert_eq!(next_ms(&o, &[failed("2026-11-13T06:30:20+03:00")], &at("2026-11-13T06:31:00+03:00")), ms("2026-11-13T06:33:20+03:00"));
        let thrice = [failed("2026-11-13T06:30:20+03:00"), failed("2026-11-13T06:33:30+03:00"), failed("2026-11-13T06:36:40+03:00")];
        assert_eq!(next_ms(&o, &thrice, &at("2026-11-13T06:40:00+03:00")), ms("2026-11-16T06:30:00+03:00"), "out of tries");
    }

    #[test]
    fn a_time_just_before_midnight_keeps_its_grace_and_its_tries_into_the_next_day() {
        let o = OpenerSettings { enabled: true, minute: 23 * 60 + 55, days: vec![1, 2, 3, 4, 5, 6, 7], ..Default::default() };
        let ms = |t: &str| Some(at(t).timestamp_millis());
        assert_eq!(due(&o, &[], &at("2026-11-14T00:05:00+03:00")).as_deref(), Some("2026-11-13"), "the computer woke ten minutes late");
        let failed = Run { at_ms: at("2026-11-13T23:57:00+03:00").timestamp_millis(), outcome: "failed".into(), ..ran("2026-11-13") };
        assert_eq!(next_ms(&o, std::slice::from_ref(&failed), &at("2026-11-13T23:58:00+03:00")), ms("2026-11-14T00:00:00+03:00"));
        assert_eq!(due(&o, std::slice::from_ref(&failed), &at("2026-11-14T00:00:10+03:00")).as_deref(), Some("2026-11-13"), "the try the card promised");
        assert_eq!(due(&o, &[ran("2026-11-13")], &at("2026-11-14T00:05:00+03:00")), None, "yesterday's went out");
        assert_eq!(due(&o, &[], &at("2026-11-14T00:10:00+03:00")), None, "too late for yesterday's");
        assert_eq!(next_ms(&o, &[ran("2026-11-13")], &at("2026-11-14T00:05:00+03:00")), ms("2026-11-14T23:55:00+03:00"));
    }

    #[test]
    fn the_openers_own_request_keeps_the_next_one_from_going_out_twice() {
        let now = 1_000_000_000;
        let sent = |account: Option<&str>, resets_ms| Run { outcome: "sent".into(), resets_ms, account: account.map(Into::into), ..ran("2026-11-13") };
        let runs = [sent(Some("me"), Some(now + 600_000)), sent(Some("other"), Some(now + 9_000_000)), sent(None, Some(now + 9_000_000))];
        assert_eq!(opened_until(&runs, Some("me"), now), Some(now + 600_000));
        assert_eq!(opened_until(&runs, Some("me"), now + 600_000), None, "it ended");
        assert_eq!(opened_until(&runs, None, now), None, "whose window it was is not known");
        assert_eq!(opened_until(&[Run { outcome: "failed".into(), ..sent(Some("me"), Some(now + 600_000)) }], Some("me"), now), None);
        assert_eq!(error_code("claude did not answer in time"), "claude_timeout");
        assert_eq!(error_code("claude stopped before answering"), "claude_stopped");
        assert_eq!(error_code("cannot start claude: No such file"), "claude_not_started");
        assert_eq!(error_code("claude_limit_full"), "claude_limit_full");
    }

    #[test]
    fn a_window_is_open_while_a_reading_names_a_reset_still_to_come() {
        let limit = |provider, window: &str, resets_at| LimitSnapshot {
            ts_ms: 0,
            provider,
            tool: Tool::ClaudeCode,
            account: None,
            limit_id: String::new(),
            window: window.into(),
            used_pct: Some(10.0),
            resets_at,
            status: None,
            plan: None,
            source: "claude_code_usage".into(),
            accuracy: Accuracy::Captured,
        };
        let now = 1_000_000_000;
        let mine = |l: LimitSnapshot| (l, Some("me".to_owned()));
        let limits = [
            mine(limit(Provider::Anthropic, "five_hour", Some(now / 1000 + 600))),
            mine(limit(Provider::Anthropic, "seven_day", Some(now / 1000 + 9_000))),
            mine(limit(Provider::OpenAI, "five_hour", Some(now / 1000 + 9_000))),
        ];
        assert_eq!(open_until(&limits, Some("me"), now), Some(now + 600_000));
        assert_eq!(open_until(&limits, None, now), Some(now + 600_000), "one account's readings need no name");
        assert_eq!(open_until(&limits, Some("me"), now + 600_000), None, "it ended");
        assert_eq!(open_until(&[mine(limit(Provider::Anthropic, "five_hour", None))], Some("me"), now), None, "no window is open");

        // another account's open window does not stand for the one the request goes to
        let other = (limit(Provider::Anthropic, "five_hour", Some(now / 1000 + 3_600)), Some("other".to_owned()));
        assert_eq!(open_until(std::slice::from_ref(&other), Some("me"), now), None);
        let two = [limits[0].clone(), other.clone()];
        assert_eq!(open_until(&two, Some("me"), now), Some(now + 600_000));
        assert_eq!(open_until(&two, Some("other"), now), Some(now + 3_600_000));
        assert_eq!(open_until(&two, None, now), None, "which of the two the request goes to is not known");
        let unowned = (limit(Provider::Anthropic, "five_hour", Some(now / 1000 + 600)), None);
        assert_eq!(open_until(std::slice::from_ref(&unowned), Some("me"), now), None, "a reading no account is tied to is not mine for sure");
        assert_eq!(open_until(&[unowned], None, now), Some(now + 600_000));

        // a newer reading with resets_at: None must not shadow an older live reading with a future reset
        let live = mine(LimitSnapshot { ts_ms: 1_000, ..limit(Provider::Anthropic, "five_hour", Some(now / 1000 + 1_200)) });
        let newer_no_reset = mine(LimitSnapshot { ts_ms: 2_000, source: "claude_plan_history".into(), ..limit(Provider::Anthropic, "five_hour", None) });
        assert_eq!(open_until(&[live.clone(), newer_no_reset.clone()], Some("me"), now), Some(now + 1_200_000));
        assert_eq!(open_until(&[newer_no_reset, live.clone()], Some("me"), now), Some(now + 1_200_000));

        // a newer reading that DOES carry a reset time still takes precedence
        let newer_reset = mine(LimitSnapshot { ts_ms: 3_000, ..limit(Provider::Anthropic, "five_hour", Some(now / 1000 + 1_800)) });
        assert_eq!(open_until(&[live, newer_reset], Some("me"), now), Some(now + 1_800_000));
    }
}
