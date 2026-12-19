//! Claude plan-limit reads through Claude Code's own `get_usage` control request (opt-in).
//! Uses the user's own Claude Code install and login; this app never touches its credentials,
//! and no model request is made (the call reads plan usage only). The window opener, off by
//! default, is the one place a request is made: see [`open_window`].
//!
//! Protocol: `claude -p --input-format stream-json --output-format stream-json --verbose`, then
//! one stdin line `{"type":"control_request","request_id":…,"request":{"subtype":"get_usage",
//! "skip_behaviors":true}}`. The matching `control_response` carries `subscription_type`,
//! `rate_limits_available` and `rate_limits.{five_hour,seven_day,seven_day_opus,
//! seven_day_sonnet}` = `{utilization (0–100), resets_at (ISO 8601)}`, plus the per-model weeks in
//! `rate_limits.model_scoped[]` = `{display_name, utilization, resets_at}`. Claude Code marks the
//! SDK wrapper of this request experimental, so the parser accepts missing fields and reports a
//! clear error instead of guessing.

use crate::discovery::{claude_config_roots, Env, ExtraPaths};
use crate::model::{parse_ts_ms, Accuracy, LimitSnapshot, Provider, Tool};
use crate::sources::{f64_at, str_at};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const SOURCE: &str = "claude_code_usage";

/// Windows read from the answer.
const WINDOWS: [&str; 4] = ["five_hour", "seven_day", "seven_day_opus", "seven_day_sonnet"];

/// Per-model weeks read from `model_scoped` by display name; other names are left out (they
/// change often).
const MODEL_WEEKS: [(&str, &str); 1] = [("fable", "seven_day_fable")];

/// Documented opt-outs (code.claude.com/docs/en/data-usage), so a limit read neither reports
/// anything nor updates the install; `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` covers more.
pub const QUIET_ENV: [(&str, &str); 5] = [
    ("DISABLE_TELEMETRY", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
    ("DISABLE_FEEDBACK_COMMAND", "1"),
    ("CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
];

/// Where a usable `claude` binary may live, best first: an explicit path, the native
/// installer, PATH, the npm package, then the copy the Claude desktop app keeps for its Code tab.
pub fn candidates(env: &Env, configured: Option<&Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(p) = configured {
        v.push(p.to_owned());
    }
    let claude = super::exe("claude");
    #[cfg(windows)]
    {
        if let Some(h) = &env.home {
            v.push(h.join(".local").join("bin").join(&claude));
        }
        v.extend(super::path_dirs().into_iter().map(|d| d.join(&claude)));
    }
    #[cfg(not(windows))]
    v.extend(super::unix_bin_dirs(env).into_iter().map(|d| d.join(&claude)));
    for root in super::npm_roots(env) {
        let bin = root.join("@anthropic-ai/claude-code/bin");
        v.push(bin.join("claude.exe"));
        if !cfg!(windows) {
            v.push(bin.join("claude"));
        }
    }
    if let Some(r) = &env.roaming {
        // newest version folder first
        let dir = r.join("Claude").join("claude-code");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        versions.sort_by_key(|p| std::cmp::Reverse(version_key(p)));
        for p in versions {
            v.push(p.join(&claude));
            // on macOS each version holds `<build>/claude.app`
            #[cfg(target_os = "macos")]
            v.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|b| b.path().join("claude.app/Contents/MacOS/claude")));
        }
    }
    v
}

fn version_key(p: &Path) -> Vec<u64> {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("").split('.').map(|x| x.parse().unwrap_or(0)).collect()
}

pub fn find_claude(env: &Env, configured: Option<&Path>) -> Option<PathBuf> {
    candidates(env, configured).into_iter().find(|p| p.is_file())
}

/// The Claude Code config folder the CLI will use (for `CLAUDE_CONFIG_DIR`, when the user set one).
pub fn config_dir(env: &Env, extra: &ExtraPaths) -> Option<PathBuf> {
    env.claude_config_dir.as_ref()?;
    claude_config_roots(env, extra).into_iter().find(|p| p.is_dir())
}

/// A Claude Code config root to poll for plan limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollTarget {
    /// Config folder (used to read `.claude.json` and `settings.json`).
    pub root: PathBuf,
    /// Value passed as `CLAUDE_CONFIG_DIR`; `None` runs against Claude Code's default home.
    pub config_dir: Option<PathBuf>,
    /// Signed-in organisation digest from `.claude.json`, if known.
    pub account: Option<String>,
}

/// Distinct signed-in Claude Code config roots from [`claude_config_roots`], deduplicated by
/// canonical root path, config file, and signed-in organisation so two roots sharing an account
/// are never polled twice. Falls back to the primary root when no folder carries a known sign-in.
pub fn poll_targets(env: &Env, extra: &ExtraPaths) -> Vec<PollTarget> {
    let mut seen_roots: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    let mut seen_accounts: HashSet<String> = HashSet::new();
    let mut signed = Vec::new();
    for root in claude_config_roots(env, extra).into_iter().filter(|p| p.is_dir()) {
        let canon_root = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        if !seen_roots.insert(canon_root) {
            continue;
        }
        let cfg_file = super::claude_signin::config_file(env, &root);
        let canon_file = std::fs::canonicalize(&cfg_file).unwrap_or_else(|_| cfg_file.clone());
        if !seen_files.insert(canon_file) {
            continue;
        }
        let Some(account) = super::claude_signin::signed_in(&cfg_file).ok().flatten() else {
            continue;
        };
        if !seen_accounts.insert(account.clone()) {
            continue;
        }
        let cfg = (!super::claude_signin::is_default_home_config(env, &root)).then(|| root.clone());
        signed.push(PollTarget { root, config_dir: cfg, account: Some(account) });
    }
    if !signed.is_empty() {
        return signed;
    }
    let cfg = config_dir(env, extra);
    let root = cfg.clone().or_else(|| env.home.as_ref().map(|h| h.join(".claude")));
    root.into_iter().map(|root| PollTarget { root, config_dir: cfg.clone(), account: None }).collect()
}

/// What Claude Code answers without a plan (see [`UsageError::NotAvailable`]).
pub const NOT_SIGNED_IN: &str = "claude_no_plan_limits";

/// Why a read produced no limits, in words the UI can map.
#[derive(Debug, Clone, PartialEq)]
pub enum UsageError {
    /// Claude Code answered that it has no plan and no limits: not signed in, signed in with an
    /// API key, or the login expired.
    NotAvailable,
    /// An answer this version cannot read, such as a plan with only windows it does not know.
    /// It says nothing about the sign-in.
    Unreadable,
    /// Plan limits apply but the usage service gave no numbers this time (it limits how often
    /// it is asked); the last reading stays valid and a later read succeeds.
    Throttled,
    /// The caller called the request off after Claude Code started and before anything was sent.
    Stopped,
    Failed(String),
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UsageError::NotAvailable => f.write_str(NOT_SIGNED_IN),
            UsageError::Unreadable => f.write_str("claude_limits_unreadable"),
            UsageError::Throttled => f.write_str("claude_throttled"),
            UsageError::Stopped => f.write_str("claude_stopped_before_asking"),
            UsageError::Failed(e) => f.write_str(e),
        }
    }
}

pub fn parse_response(resp: &Value, now_ms: i64) -> Result<Vec<LimitSnapshot>, UsageError> {
    let plan = str_at(resp, "subscription_type").map(str::to_owned);
    match resp.get("rate_limits_available").and_then(Value::as_bool) {
        Some(true) => {}
        Some(false) if plan.is_none() => return Err(UsageError::NotAvailable),
        _ => return Err(UsageError::Unreadable),
    }
    let Some(limits) = resp.get("rate_limits").filter(|v| v.is_object()) else {
        return Err(UsageError::Throttled);
    };
    let scoped = limits.get("model_scoped").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let model_weeks = MODEL_WEEKS.iter().filter_map(|(name, w)| Some((*w, scoped.iter().find(|m| str_at(m, "display_name").is_some_and(|n| n.eq_ignore_ascii_case(name)))?)));
    let mut out = Vec::new();
    for (w, win) in WINDOWS.iter().filter_map(|w| Some((*w, limits.get(w)?))).chain(model_weeks) {
        let Some(used) = f64_at(win, "utilization") else { continue };
        out.push(LimitSnapshot {
            ts_ms: now_ms,
            provider: Provider::Anthropic,
            tool: Tool::ClaudeCode,
            account: None,
            limit_id: String::new(),
            window: w.to_owned(),
            used_pct: Some(used.clamp(0.0, 100.0)),
            resets_at: str_at(win, "resets_at").and_then(parse_ts_ms).map(|ms| ms / 1000),
            status: None,
            plan: plan.clone(),
            source: SOURCE.into(),
            accuracy: Accuracy::Captured,
        });
    }
    if out.is_empty() {
        return Err(UsageError::Unreadable);
    }
    Ok(out)
}

/// Claude Code headless, talking JSON lines, with no MCP servers and no hooks.
fn headless(bin: &Path, work_dir: &Path, config_dir: Option<&Path>, more: &[&str]) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--settings", r#"{"disableAllHooks":true}"#])
        .args(more)
        .current_dir(work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .envs(QUIET_ENV);
    match config_dir {
        Some(dir) => {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        None => {
            cmd.env_remove("CLAUDE_CONFIG_DIR");
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    super::set_child_path(&mut cmd, bin);
    // its own process group, so ending it also ends what the CLI started
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd
}

/// What the request that opens a five-hour window told about that window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Opened {
    /// When the window ends, in epoch seconds, as the answer named it.
    pub resets_at: Option<i64>,
    /// How full it is after the request, 0–100.
    pub used_pct: Option<f64>,
    /// Every token of the request, in and out.
    pub tokens: u64,
}

/// The limit turned the request down, so no window was opened.
pub const LIMIT_FULL: &str = "claude_limit_full";

/// Reads one message of the opening request's answer into `o`; `Some` once the request is over.
/// The window comes from the `rate_limit_event` Claude Code passes on with each answer
/// (`unifiedWindows.five_hour` = `{utilization (0–1), resetsAt}`), the tokens from the result.
fn note_opening(msg: &Value, o: &mut Opened) -> Option<Result<(), UsageError>> {
    match str_at(msg, "type") {
        Some("rate_limit_event") => {
            let info = msg.get("rate_limit_info")?;
            if str_at(info, "status") == Some("rejected") {
                return Some(Err(UsageError::Failed(LIMIT_FULL.into())));
            }
            let five = info.get("unifiedWindows").and_then(|w| w.get("five_hour"));
            let of_five = |key: &str| five.and_then(|f| f.get(key)).or_else(|| info.get(key).filter(|_| str_at(info, "rateLimitType") == Some("five_hour")));
            o.resets_at = of_five("resetsAt").and_then(Value::as_i64).or(o.resets_at);
            o.used_pct = five.and_then(|f| f64_at(f, "utilization")).map(|u| (u * 100.0).clamp(0.0, 100.0)).or(o.used_pct);
            None
        }
        Some("result") => {
            if msg.get("is_error").and_then(Value::as_bool) == Some(true) || str_at(msg, "subtype") != Some("success") {
                let why: String = str_at(msg, "result").unwrap_or("claude returned an error").chars().take(200).collect();
                return Some(Err(UsageError::Failed(why)));
            }
            let usage = msg.get("usage");
            o.tokens = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"].iter().filter_map(|k| usage?.get(k)?.as_u64()).sum();
            Some(Ok(()))
        }
        _ => None,
    }
}

/// Opens Claude's five-hour window with the smallest request Claude Code can make: the cheapest
/// model, no tools, a one-line system prompt and a one-word answer (1,000 to 1,500 tokens).
/// Nothing of it is kept on disk. `work_dir` should be an empty folder of this app's own.
/// `go` is asked last, right before the request is sent: false stops Claude Code unasked.
pub fn open_window(bin: &Path, work_dir: &Path, config_dir: Option<&Path>, timeout: Duration, go: &dyn Fn() -> bool) -> Result<Opened, UsageError> {
    let fail = |e: String| UsageError::Failed(e);
    let args = ["--no-session-persistence", "--model", "haiku", "--system-prompt", "Reply with OK.", "--disable-slash-commands", "--tools", ""];
    let mut child = headless(bin, work_dir, config_dir, &args).spawn().map_err(|e| fail(format!("cannot start claude: {e}")))?;
    let mut stdin = child.stdin.take().ok_or_else(|| fail("no stdin".into()))?;
    let stdout = child.stdout.take().ok_or_else(|| fail("no stdout".into()))?;
    let rx = super::json_lines(stdout);
    let result = (|| {
        if !go() {
            return Err(UsageError::Stopped);
        }
        let ask = json!({"type": "user", "message": {"role": "user", "content": "OK"}});
        writeln!(stdin, "{ask}").and_then(|_| stdin.flush()).map_err(|e| fail(format!("claude closed its input: {e}")))?;
        let deadline = Instant::now() + timeout;
        let mut opened = Opened::default();
        loop {
            let left = deadline.checked_duration_since(Instant::now()).ok_or_else(|| fail("claude did not answer in time".into()))?;
            let msg = rx.recv_timeout(left).map_err(|e| fail(super::no_answer(e, "claude")))?;
            if let Some(over) = note_opening(&msg, &mut opened) {
                return over.map(|()| opened);
            }
        }
    })();
    super::stop_tree(&mut child, Some(stdin), super::EXIT_GRACE);
    result
}

/// Starts Claude Code headless, asks for plan usage and stops it again. `work_dir` should be an
/// empty folder of this app's own, so no project settings or files are involved.
pub fn query(bin: &Path, work_dir: &Path, config_dir: Option<&Path>, timeout: Duration, now_ms: i64) -> Result<Vec<LimitSnapshot>, UsageError> {
    let fail = |e: String| UsageError::Failed(e);
    let mut child = headless(bin, work_dir, config_dir, &[]).spawn().map_err(|e| fail(format!("cannot start claude: {e}")))?;
    let mut stdin = child.stdin.take().ok_or_else(|| fail("no stdin".into()))?;
    let stdout = child.stdout.take().ok_or_else(|| fail("no stdout".into()))?;
    let rx = super::json_lines(stdout);
    let result = (|| {
        let req = json!({"type": "control_request", "request_id": "aut-usage", "request": {"subtype": "get_usage", "skip_behaviors": true}});
        writeln!(stdin, "{req}").and_then(|_| stdin.flush()).map_err(|e| fail(format!("claude closed its input: {e}")))?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.checked_duration_since(Instant::now()).ok_or_else(|| fail("claude did not answer in time".into()))?;
            let msg = rx.recv_timeout(left).map_err(|e| fail(super::no_answer(e, "claude")))?;
            let Some(r) = msg.get("response").filter(|_| str_at(&msg, "type") == Some("control_response")) else { continue };
            if str_at(r, "request_id") != Some("aut-usage") {
                continue;
            }
            if str_at(r, "subtype") == Some("error") {
                return Err(fail(str_at(r, "error").unwrap_or("claude returned an error").to_owned()));
            }
            return parse_response(r.get("response").unwrap_or(&Value::Null), now_ms);
        }
    })();
    super::stop_tree(&mut child, Some(stdin), super::EXIT_GRACE);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_windows_and_converts_reset_times() {
        let r = json!({"subscription_type": "max", "rate_limits_available": true, "rate_limits": {
            "five_hour": {"utilization": 42.5, "resets_at": "2026-10-02T20:00:00Z"},
            "seven_day": {"utilization": 31, "resets_at": "2026-10-07T09:00:00.000+00:00"},
            "seven_day_opus": null, "seven_day_oauth_apps": {"utilization": 3, "resets_at": null},
            "model_scoped": [{"display_name": "Haiku", "utilization": 4, "resets_at": null}]}});
        let s = parse_response(&r, 7).unwrap();
        assert_eq!(s.len(), 2, "a model week it does not know is left out");
        assert_eq!((s[0].window.as_str(), s[0].used_pct), ("five_hour", Some(42.5)));
        assert_eq!(s[0].resets_at, parse_ts_ms("2026-10-02T20:00:00Z").map(|m| m / 1000));
        assert_eq!(s[1].window, "seven_day");
        assert!(s.iter().all(|x| x.plan.as_deref() == Some("max") && x.accuracy == Accuracy::Captured && x.ts_ms == 7 && x.limit_id.is_empty()));
    }

    #[test]
    fn the_fable_week_is_read_from_the_model_weeks() {
        // as Claude Code answered on a Max plan in 2026-12, trimmed
        let r = json!({"subscription_type": "max", "rate_limits_available": true, "rate_limits": {
            "five_hour": {"utilization": 12, "utilization_precise": 11.5, "resets_at": "2026-12-08T19:00:00.632070+00:00"},
            "seven_day": {"utilization": 9, "utilization_precise": 8.7, "resets_at": "2026-12-14T13:00:00.632096+00:00"},
            "seven_day_opus": null, "seven_day_sonnet": null,
            "weekly_scoped_shares": [{"limit_index": 2, "used_percent_of_weekly": 0, "allowance_percent_of_weekly": 50}],
            "model_scoped": [{"display_name": "Fable", "utilization": 37.5, "resets_at": "2026-12-14T13:00:00+00:00"}]}});
        let s = parse_response(&r, 7).unwrap();
        assert_eq!(s.iter().map(|x| x.window.as_str()).collect::<Vec<_>>(), ["five_hour", "seven_day", "seven_day_fable"]);
        assert_eq!((s[2].used_pct, s[2].resets_at), (Some(37.5), parse_ts_ms("2026-12-14T13:00:00Z").map(|m| m / 1000)));

        for scoped in [json!(null), json!([]), json!({"display_name": "Fable"}), json!([{"display_name": "Fable", "utilization": null}])] {
            let r = json!({"subscription_type": "max", "rate_limits_available": true, "rate_limits": {
                "seven_day": {"utilization": 9, "resets_at": null}, "model_scoped": scoped}});
            assert_eq!(parse_response(&r, 7).unwrap().len(), 1, "{scoped}");
        }
    }

    #[test]
    fn the_opening_request_tells_when_its_window_ends_and_what_it_took() {
        // as Claude Code 2.1.322 answers
        let event = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed", "resetsAt": 1794594000, "rateLimitType": "five_hour",
            "unifiedWindows": {"five_hour": {"utilization": 0.64, "resetsAt": 1794594000, "status": "allowed"}, "seven_day": {"utilization": 0.21, "resetsAt": 1794834000}}}});
        let result = json!({"type": "result", "subtype": "success", "is_error": false, "result": "OK",
            "usage": {"input_tokens": 2, "cache_creation_input_tokens": 1048, "cache_read_input_tokens": 0, "output_tokens": 4, "server_tool_use": {"web_search_requests": 0}}});
        let mut o = Opened::default();
        assert_eq!(note_opening(&json!({"type": "system", "subtype": "init"}), &mut o), None);
        assert_eq!(note_opening(&event, &mut o), None);
        assert_eq!(note_opening(&result, &mut o), Some(Ok(())));
        assert_eq!(o, Opened { resets_at: Some(1794594000), used_pct: Some(64.0), tokens: 1054 });

        // an older shape: only the limit the request counted against
        let mut older = Opened::default();
        note_opening(&json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed", "resetsAt": 5, "rateLimitType": "five_hour"}}), &mut older);
        assert_eq!(older, Opened { resets_at: Some(5), ..Opened::default() });
        let mut weekly = Opened::default();
        note_opening(&json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed", "resetsAt": 5, "rateLimitType": "seven_day"}}), &mut weekly);
        assert_eq!(weekly, Opened::default(), "the week's end is not the window's");
    }

    #[test]
    fn a_request_the_limit_or_the_sign_in_turns_down_opens_nothing() {
        let mut o = Opened::default();
        let full = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1794229200, "rateLimitType": "seven_day"}});
        assert_eq!(note_opening(&full, &mut o), Some(Err(UsageError::Failed(LIMIT_FULL.into()))));
        let out = json!({"type": "result", "subtype": "success", "is_error": true, "result": "Invalid API key · Please run /login"});
        assert_eq!(note_opening(&out, &mut o), Some(Err(UsageError::Failed("Invalid API key · Please run /login".into()))));
        let cut = json!({"type": "result", "subtype": "error_during_execution"});
        assert!(matches!(note_opening(&cut, &mut o), Some(Err(UsageError::Failed(_)))));
        let missing = std::env::temp_dir().join("aiut-nope").join(super::super::exe("claude"));
        assert!(matches!(open_window(&missing, &std::env::temp_dir(), None, Duration::from_secs(1), &|| true), Err(UsageError::Failed(_))));
    }

    #[test]
    fn no_plan_limits_is_its_own_error() {
        // what an expired login or an API-key session answers
        let r = json!({"subscription_type": null, "rate_limits_available": false, "rate_limits": null});
        assert_eq!(parse_response(&r, 1), Err(UsageError::NotAvailable));
    }

    #[test]
    fn an_answer_that_cannot_be_read_says_nothing_about_the_sign_in() {
        let unknown = json!({"subscription_type": "max", "rate_limits_available": true, "rate_limits": {"ten_day": {"utilization": 3}}});
        assert_eq!(parse_response(&unknown, 1), Err(UsageError::Unreadable), "a window this version does not know");
        let plan = json!({"subscription_type": "max", "rate_limits_available": false, "rate_limits": null});
        assert_eq!(parse_response(&plan, 1), Err(UsageError::Unreadable), "a plan, so not signed out");
        assert_eq!(parse_response(&json!({}), 1), Err(UsageError::Unreadable));
    }

    #[test]
    fn limits_that_apply_but_are_not_given_are_a_throttled_read() {
        // what Claude Code answers when asked again too soon
        let r = json!({"subscription_type": "max", "rate_limits_available": true, "rate_limits": null});
        assert_eq!(parse_response(&r, 1), Err(UsageError::Throttled));
    }

    #[test]
    fn a_missing_binary_is_an_error_not_a_panic() {
        let missing = std::env::temp_dir().join("aiut-nope").join(super::super::exe("claude"));
        let r = query(&missing, &std::env::temp_dir(), None, Duration::from_secs(1), 0);
        assert!(matches!(r, Err(UsageError::Failed(_))));
    }

    #[cfg(not(windows))]
    #[test]
    fn node_version_manager_installs_are_candidates_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_owned();
        for d in [".nvm/versions/node/v9.11.2/bin", ".nvm/versions/node/v22.3.0/bin", ".local/share/fnm/node-versions/v20.1.0/installation/bin"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        let env = Env { home: Some(home.clone()), roaming: None, local: None, claude_config_dir: None, codex_home: None, antigravity_data_dir: None, t3code_home: None, xdg_data_home: None, opencode_db: None };
        let c = candidates(&env, None);
        let at = |p: &str| c.iter().position(|x| x == &home.join(p)).unwrap_or_else(|| panic!("{p} missing"));
        assert!(at(".nvm/versions/node/v22.3.0/bin/claude") < at(".nvm/versions/node/v9.11.2/bin/claude"));
        at(".volta/bin/claude");
        at(".bun/bin/claude");
        at(".local/share/fnm/node-versions/v20.1.0/installation/bin/claude");
    }

    #[cfg(not(windows))]
    #[test]
    fn native_homebrew_and_npm_claude_installs_are_candidates() {
        let home = std::env::temp_dir().join("aiut-home-unix");
        let env = Env { home: Some(home.clone()), roaming: None, local: None, claude_config_dir: None, codex_home: None, antigravity_data_dir: None, t3code_home: None, xdg_data_home: None, opencode_db: None };
        let c = candidates(&env, None);
        for p in [
            home.join(".local/bin/claude"),
            PathBuf::from("/opt/homebrew/bin/claude"),
            PathBuf::from("/opt/homebrew/lib/node_modules/@anthropic-ai/claude-code/bin/claude"),
        ] {
            assert!(c.contains(&p), "{} missing", p.display());
        }
        assert!(c.iter().all(|p| p.extension().is_none_or(|e| e == "exe")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_claude_desktop_apps_copy_is_a_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Claude/claude-code/2.1.288/48d54124d3c3/claude.app/Contents/MacOS");
        std::fs::create_dir_all(&app).unwrap();
        let env = Env { home: None, roaming: Some(dir.path().to_owned()), local: None, claude_config_dir: None, codex_home: None, antigravity_data_dir: None, t3code_home: None, xdg_data_home: None, opencode_db: None };
        assert!(candidates(&env, None).contains(&app.join("claude")));
    }

    #[test]
    fn poll_targets_discovers_distinct_signed_in_roots_and_deduplicates_orgs() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_owned();
        let org_a = "11111111-1111-4111-8111-111111111111";
        let org_b = "22222222-2222-4222-8222-222222222222";
        let write_signin = |file: PathBuf, org: Option<&str>| {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let body = match org {
                Some(o) => format!(r#"{{"oauthAccount":{{"organizationUuid":"{o}"}}}}"#),
                None => "{}".into(),
            };
            std::fs::write(file, body).unwrap();
        };
        let default_root = home.join(".claude");
        std::fs::create_dir_all(&default_root).unwrap();
        write_signin(home.join(".claude.json"), Some(org_a));

        // K2 managed home with a second distinct org
        let k2_b = home.join(".k2/userdata/providers/claudeAgent/ca_b/home");
        write_signin(k2_b.join(".claude.json"), Some(org_b));
        // K2 managed home with duplicate org_a must not be polled twice
        let k2_dup = home.join(".k2/userdata/providers/claudeAgent/ca_dup/home");
        write_signin(k2_dup.join(".claude.json"), Some(org_a));
        // unsigned K2 managed home is skipped when signed-in roots exist
        let k2_out = home.join(".k2/userdata/providers/claudeAgent/ca_out/home");
        write_signin(k2_out.join(".claude.json"), None);

        let env = Env { home: Some(home.clone()), ..Default::default() };
        let targets = poll_targets(&env, &ExtraPaths::default());
        assert_eq!(
            targets,
            vec![
                PollTarget { root: default_root.clone(), config_dir: None, account: Some(crate::model::claude_account(org_a)) },
                PollTarget { root: k2_b.clone(), config_dir: Some(k2_b.clone()), account: Some(crate::model::claude_account(org_b)) },
            ]
        );

        // when CLAUDE_CONFIG_DIR points elsewhere and ~/.claude is in extra_paths, ~/.claude still reads ~/.claude.json with config_dir: None
        let env_set = Env { claude_config_dir: Some(k2_b.to_string_lossy().into_owned()), ..env };
        let extra = ExtraPaths { claude_config_dirs: vec![default_root.clone()], ..Default::default() };
        let targets_set = poll_targets(&env_set, &extra);
        assert_eq!(
            targets_set,
            vec![
                PollTarget { root: k2_b.clone(), config_dir: Some(k2_b.clone()), account: Some(crate::model::claude_account(org_b)) },
                PollTarget { root: default_root, config_dir: None, account: Some(crate::model::claude_account(org_a)) },
            ]
        );

        // fallback when no root has a known sign-in
        let empty = tempfile::tempdir().unwrap();
        let empty_env = Env { home: Some(empty.path().to_owned()), ..Default::default() };
        assert_eq!(
            poll_targets(&empty_env, &ExtraPaths::default()),
            vec![PollTarget { root: empty.path().join(".claude"), config_dir: None, account: None }]
        );

        // headless strips inherited CLAUDE_CONFIG_DIR when config_dir is None
        let cmd_none = headless(Path::new("claude"), dir.path(), None, &[]);
        let envs_none: Vec<_> = cmd_none.get_envs().collect();
        assert!(envs_none.contains(&(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR"), None)));
        let cmd_some = headless(Path::new("claude"), dir.path(), Some(&k2_b), &[]);
        let envs_some: Vec<_> = cmd_some.get_envs().collect();
        assert!(envs_some.contains(&(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR"), Some(k2_b.as_os_str()))));
    }

    #[test]
    fn newest_desktop_copy_comes_first() {
        let mut v = [PathBuf::from("x/2.1.9"), PathBuf::from("x/2.1.280"), PathBuf::from("x/2.1.75")];
        v.sort_by_key(|p| std::cmp::Reverse(version_key(p)));
        assert_eq!(v[0], PathBuf::from("x/2.1.280"));
    }
}
