//! Codex limit reads through the documented `codex app-server` JSON-RPC interface (opt-in).
//! Uses the user's own Codex install and login; this app never touches Codex credentials.
//!
//! Protocol (JSONL over stdio, `"jsonrpc"` omitted): `initialize` → `initialized` notification →
//! `account/rateLimits/read`, whose result holds `rateLimits` and `rateLimitsByLimitId` with
//! `primary`/`secondary` `{usedPercent, windowDurationMins, resetsAt (epoch s)}` and `planType`.
//! Codex ≥ 0.163 also names the signed-in `accountId`; only its digest is kept.

use crate::discovery::{codex_homes, Env, ExtraPaths};
use crate::model::{account_digest, window_name, Accuracy, LimitSnapshot, Provider, Tool};
use crate::sources::{f64_at, i64_at, str_at};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const SOURCE: &str = "codex_app_server";

/// Install locations only: a Codex home added as a log folder is never run from.
pub fn candidates(env: &Env, configured: Option<&Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(p) = configured {
        v.push(p.to_owned());
    }
    let codex = super::exe("codex");
    #[cfg(windows)]
    {
        // Codex's own installer; on PATH only for processes started after it ran
        v.extend(env.local.iter().map(|l| l.join("Programs").join("OpenAI").join("Codex").join("bin").join(&codex)));
        v.extend(super::path_dirs().into_iter().map(|d| d.join(&codex)));
    }
    #[cfg(not(windows))]
    v.extend(super::unix_bin_dirs(env).into_iter().map(|d| d.join(&codex)));
    if let Some(home) = codex_homes(env, &ExtraPaths::default()).into_iter().next() {
        // the Codex desktop app keeps a runnable copy of the CLI here
        v.push(home.join(".sandbox-bin").join(&codex));
    }
    #[cfg(target_os = "macos")]
    {
        // the Codex desktop app bundles the CLI, and so does the ChatGPT app that hosts Codex
        for bundled in ["Codex.app/Contents/Resources/codex", "ChatGPT.app/Contents/Resources/codex-cli/bin/codex"] {
            v.push(Path::new("/Applications").join(bundled));
            v.extend(env.home.iter().map(|h| h.join("Applications").join(bundled)));
        }
    }
    for root in super::npm_roots(env) {
        v.push(root.join("@openai/codex/vendor").join(CODEX_TARGET).join("codex").join(&codex));
    }
    v
}

/// The platform folder inside the npm package's `vendor`.
const CODEX_TARGET: &str = if cfg!(windows) {
    "x86_64-pc-windows-msvc"
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "aarch64-apple-darwin"
} else if cfg!(target_os = "macos") {
    "x86_64-apple-darwin"
} else if cfg!(target_arch = "aarch64") {
    "aarch64-unknown-linux-musl"
} else {
    "x86_64-unknown-linux-musl"
};

/// The CLI the user set, else the newest one installed: an app's bundled copy can lag behind
/// another install, and only a recent Codex names the signed-in account.
pub fn find_codex(env: &Env, configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(c) = configured.filter(|c| c.is_file()) {
        return Some(c.to_owned());
    }
    let found: Vec<PathBuf> = candidates(env, None).into_iter().filter(|p| p.is_file()).collect();
    // the first of the newest, so the usual order still decides between equal versions
    let newest = found.iter().filter_map(|p| version(p)).max();
    found.iter().find(|p| newest.is_none() || version(p) == newest).cloned()
}

type Version = (u64, u64, u64);
/// A file by path, size and change time.
type FileKey = (PathBuf, u64, Option<std::time::SystemTime>);
type Seen<T> = std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<FileKey, T>>>;

/// What a CLI answered, remembered per file, so a poll does not start every install again.
fn remembered<T: Copy>(seen: &Seen<T>, bin: &Path, ask: impl FnOnce() -> T) -> Option<T> {
    let meta = std::fs::metadata(bin).ok()?;
    let key = (bin.to_owned(), meta.len(), meta.modified().ok());
    if let Some(v) = seen.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Some(*v);
    }
    let v = ask();
    seen.lock().unwrap_or_else(|e| e.into_inner()).insert(key, v);
    Some(v)
}

/// `codex --version` → `codex-cli 0.164.0-alpha.11.1`.
fn version(bin: &Path) -> Option<Version> {
    static SEEN: Seen<Option<Version>> = Seen::new(Default::default);
    remembered(&SEEN, bin, || run_cli(bin, "--version").as_deref().and_then(parse_version)).flatten()
}

/// A recent Codex runs a conversation through a shared background server, which only a full
/// install can start: the Codex desktop app's copy stops at once unless told `--no-daemon`.
pub fn has_no_daemon(bin: &Path) -> bool {
    static SEEN: Seen<bool> = Seen::new(Default::default);
    remembered(&SEEN, bin, || run_cli(bin, "--help").is_some_and(|h| h.contains("--no-daemon"))).unwrap_or(false)
}

fn parse_version(out: &str) -> Option<Version> {
    let word = out.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let mut parts = word.split(|c: char| !c.is_ascii_digit()).map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0)))
}

fn run_cli(bin: &Path, arg: &str) -> Option<String> {
    run_cli_with_timeout(bin, arg, Duration::from_secs(10))
}

fn run_cli_with_timeout(bin: &Path, arg: &str, timeout: Duration) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg(arg).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    super::set_child_path(&mut cmd, bin);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    // read on a thread: something the CLI started may keep its output open after it exits
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut stdout, 64 << 10), &mut buf);
        let _ = tx.send(buf);
    });
    let out = match rx.recv_timeout(timeout) {
        Ok(out) => out,
        Err(_) => {
            super::kill_tree(&mut child);
            return None;
        }
    };
    super::stop_tree(&mut child, None, super::EXIT_GRACE);
    Some(String::from_utf8_lossy(&out).into_owned())
}

pub fn parse_result(result: &Value, now_ms: i64) -> Vec<LimitSnapshot> {
    let mut snaps = Vec::new();
    let account = str_at(result, "accountId").filter(|a| !a.is_empty()).map(account_digest);
    let buckets: Vec<(Option<&str>, &Value)> = match result.get("rateLimitsByLimitId").and_then(Value::as_object) {
        Some(m) if !m.is_empty() => m.iter().map(|(k, b)| (Some(k.as_str()), b)).collect(),
        _ => result.get("rateLimits").map(|b| (None, b)).into_iter().collect(),
    };
    for (key, b) in buckets {
        let limit_id = str_at(b, "limitId").filter(|s| !s.is_empty()).or(key).unwrap_or("codex").to_owned();
        let plan = str_at(b, "planType").map(str::to_owned);
        for slot in ["primary", "secondary"] {
            let Some(w) = b.get(slot).filter(|w| w.is_object()) else { continue };
            // classify by duration, not slot: `secondary` can be absent
            let Some(window) = i64_at(w, "windowDurationMins").and_then(window_name) else { continue };
            snaps.push(LimitSnapshot {
                ts_ms: now_ms,
                provider: Provider::OpenAI,
                tool: Tool::Codex,
                account: account.clone(),
                limit_id: limit_id.clone(),
                window,
                used_pct: f64_at(w, "usedPercent"),
                resets_at: i64_at(w, "resetsAt"),
                status: str_at(b, "rateLimitReachedType").map(|s| format!("reached:{s}")),
                plan: plan.clone(),
                source: SOURCE.into(),
                accuracy: Accuracy::Captured,
            });
        }
    }
    snaps
}

/// Codex answers `codex account authentication required to read rate limits` without a sign-in.
pub const NOT_SIGNED_IN: &str = "codex_not_signed_in";
/// An answer without limits: only a ChatGPT sign-in has them, so an API key gets none.
pub const NO_PLAN_LIMITS: &str = "codex_no_plan_limits";

/// Distinct Codex homes to poll for limits: `discovery::codex_homes` plus K2/T3 Code Codex shadow
/// homes that hold their own `auth.json`, deduplicated by canonical directory and `auth.json`
/// target so homes sharing a symlinked `auth.json` are never polled twice. `None` denotes the
/// default `~/.codex` home (leaving `CODEX_HOME` unset).
pub fn poll_homes(env: &Env, extra: &ExtraPaths) -> Vec<Option<PathBuf>> {
    let mut candidates = codex_homes(env, extra);
    let t3_bases: Vec<PathBuf> = if let Some(h) = &env.t3code_home {
        vec![PathBuf::from(h)]
    } else if let Some(h) = &env.home {
        vec![h.join(".k2"), h.join(".t3")]
    } else {
        Vec::new()
    };
    for base in t3_bases {
        for state in ["userdata", "dev"] {
            let Ok(rd) = std::fs::read_dir(base.join(state).join("providers").join("codex")) else { continue };
            let mut entries: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path().join("shadow"))
                .filter(|shadow| shadow.join("auth.json").is_file())
                .collect();
            entries.sort();
            candidates.extend(entries);
        }
    }

    let default_home = env.codex_home.is_none().then(|| env.home.as_ref().map(|h| h.join(".codex"))).flatten();
    let mut seen_homes: HashSet<PathBuf> = HashSet::new();
    let mut seen_auth: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    for (idx, home) in candidates.into_iter().enumerate() {
        if idx > 0 && !home.is_dir() {
            continue;
        }
        let canon_home = std::fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
        if !seen_homes.insert(canon_home) {
            continue;
        }
        if let Ok(canon_auth) = std::fs::canonicalize(home.join("auth.json"))
            && !seen_auth.insert(canon_auth)
        {
            continue;
        }
        if default_home.as_deref() == Some(home.as_path()) {
            out.push(None);
        } else {
            out.push(Some(home));
        }
    }
    if out.is_empty() {
        out.push(None);
    }
    out
}

pub fn query(bin: &Path, codex_home: Option<&Path>, timeout: Duration, now_ms: i64) -> Result<Vec<LimitSnapshot>, String> {
    let mut cmd = Command::new(bin);
    // even when the user's config.toml turns analytics on
    cmd.args(["-c", "analytics.enabled=false", "app-server"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    match codex_home {
        Some(home) => {
            cmd.env("CODEX_HOME", home);
        }
        None => {
            cmd.env_remove("CODEX_HOME");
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
    let mut child = cmd.spawn().map_err(|e| format!("cannot start codex: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let rx = super::json_lines(stdout);
    let send = |stdin: &mut std::process::ChildStdin, v: Value| -> Result<(), String> {
        writeln!(stdin, "{v}").and_then(|_| stdin.flush()).map_err(|e| format!("codex closed its input: {e}"))
    };
    let deadline = Instant::now() + timeout;
    let wait_for = |id: i64| -> Result<Value, String> {
        loop {
            let left = deadline.checked_duration_since(Instant::now()).ok_or("codex did not answer in time")?;
            let msg = rx.recv_timeout(left).map_err(|e| super::no_answer(e, "codex"))?;
            if msg.get("id").and_then(Value::as_i64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    let text = str_at(err, "message").unwrap_or("codex returned an error");
                    // a 401 from the usage service is a sign-in that expired
                    let signed_out = text.contains("authentication required") || text.contains("401 Unauthorized");
                    return Err(if signed_out { NOT_SIGNED_IN.into() } else { text.to_owned() });
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    };
    let result = (|| {
        send(&mut stdin, json!({"id": 0, "method": "initialize", "params": {"clientInfo": {"name": "ai_usage_tracker", "title": "AI Usage Tracker", "version": env!("CARGO_PKG_VERSION")}}}))?;
        wait_for(0)?;
        send(&mut stdin, json!({"method": "initialized", "params": {}}))?;
        send(&mut stdin, json!({"id": 1, "method": "account/rateLimits/read"}))?;
        wait_for(1)
    })();
    super::stop_tree(&mut child, Some(stdin), super::EXIT_GRACE);
    let result = result?;
    let snaps = parse_result(&result, now_ms);
    if snaps.is_empty() {
        return Err(NO_PLAN_LIMITS.into());
    }
    Ok(snaps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_buckets_by_window_duration() {
        let r = json!({"rateLimits": {"limitId": "codex"}, "rateLimitsByLimitId": {"codex": {
            "limitId": "codex", "planType": "plus",
            "primary": {"usedPercent": 12, "windowDurationMins": 300, "resetsAt": 1790973694},
            "secondary": {"usedPercent": 66, "windowDurationMins": 10080, "resetsAt": 1791386558},
            "rateLimitReachedType": null}}});
        let s = parse_result(&r, 5);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].window.as_str(), s[0].used_pct, s[0].resets_at), ("five_hour", Some(12.0), Some(1790973694)));
        assert_eq!(s[1].window, "seven_day");
        assert!(s.iter().all(|x| x.plan.as_deref() == Some("plus") && x.accuracy == Accuracy::Captured && x.ts_ms == 5));
        assert!(s.iter().all(|x| x.account.is_none()), "Codex before 0.163 names no account");
    }

    #[test]
    fn the_signed_in_account_is_kept_only_as_a_digest() {
        let r = json!({"accountId": "acc-123", "rateLimits": {"primary": {"usedPercent": 3, "windowDurationMins": 10080, "resetsAt": 1791386558}}});
        let s = parse_result(&r, 1);
        assert_eq!(s[0].account.as_deref(), Some(account_digest("acc-123").as_str()));
        assert!(!s[0].account.as_deref().unwrap().contains("acc-123"));
    }

    #[test]
    fn falls_back_to_the_single_bucket_and_tolerates_a_missing_secondary() {
        let r = json!({"rateLimits": {"primary": {"usedPercent": 3, "windowDurationMins": 10080}, "secondary": null}});
        let s = parse_result(&r, 1);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].window, "seven_day");
        assert!(parse_result(&json!({}), 1).is_empty());
    }

    #[test]
    fn a_bucket_without_its_own_id_takes_the_map_key() {
        let w = json!({"usedPercent": 1, "windowDurationMins": 300});
        let r = json!({"rateLimitsByLimitId": {"codex": {"limitId": "codex", "primary": w}, "codex_other": {"limitId": null, "primary": w}}});
        let mut ids: Vec<String> = parse_result(&r, 1).into_iter().map(|s| s.limit_id).collect();
        ids.sort();
        assert_eq!(ids, ["codex", "codex_other"]);
    }

    #[test]
    fn only_the_default_codex_home_is_an_executable_location() {
        let home = std::env::temp_dir().join("aiut-home");
        let env = Env { home: Some(home.clone()), roaming: None, local: None, claude_config_dir: None, codex_home: None, antigravity_data_dir: None, t3code_home: None, xdg_data_home: None, opencode_db: None };
        let c = candidates(&env, None);
        let sandbox: Vec<&PathBuf> = c.iter().filter(|p| p.starts_with(home.join(".codex"))).collect();
        assert_eq!(sandbox, [&home.join(".codex").join(".sandbox-bin").join(super::super::exe("codex"))]);
        assert!(c.iter().all(|p| p.is_absolute()));
    }

    #[cfg(windows)]
    #[test]
    fn codexs_own_installer_location_is_a_candidate() {
        let local = std::env::temp_dir().join("aiut-local");
        let env = Env { local: Some(local.clone()), ..Default::default() };
        assert!(candidates(&env, None).contains(&local.join(r"Programs\OpenAI\Codex\bin\codex.exe")));
    }

    #[cfg(unix)]
    #[test]
    fn a_codex_without_a_sign_in_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("codex");
        std::fs::write(
            &bin,
            "#!/bin/sh\nread l; echo '{\"id\":0,\"result\":{}}'\nread l; read l\necho '{\"error\":{\"code\":-32600,\"message\":\"codex account authentication required to read rate limits\"},\"id\":1}'\nsleep 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(query(&bin, None, Duration::from_secs(5), 0), Err(NOT_SIGNED_IN.to_owned()));

        std::fs::write(
            &bin,
            "#!/bin/sh\nread l; echo '{\"id\":0,\"result\":{}}'\nread l; read l\necho '{\"error\":{\"code\":-32603,\"message\":\"failed to fetch codex rate limits: GET https://chatgpt.com/backend-api/wham/usage failed: 401 Unauthorized\"},\"id\":1}'\nsleep 1\n",
        )
        .unwrap();
        assert_eq!(query(&bin, None, Duration::from_secs(5), 0), Err(NOT_SIGNED_IN.to_owned()), "an expired sign-in");

        std::fs::write(&bin, "#!/bin/sh\nread l; echo '{\"id\":0,\"result\":{}}'\nread l; read l\necho '{\"id\":1,\"result\":{}}'\nsleep 1\n").unwrap();
        assert_eq!(query(&bin, None, Duration::from_secs(5), 0), Err(NO_PLAN_LIMITS.to_owned()), "an answer without limits is no sign-out");
    }

    #[test]
    fn versions_are_read_from_the_cli_banner() {
        assert_eq!(parse_version("codex-cli 0.164.0-alpha.11.1\n"), Some((0, 164, 0)));
        assert_eq!(parse_version("codex-cli 0.131.0"), Some((0, 131, 0)));
        assert_eq!(parse_version("codex 1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("codex"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_newest_installed_codex_is_used() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let env = Env { home: Some(home.path().to_owned()), ..Default::default() };
        let make = |dir: PathBuf, v: &str| {
            std::fs::create_dir_all(&dir).unwrap();
            let bin = dir.join("codex");
            std::fs::write(&bin, format!("#!/bin/sh\necho 'codex-cli {v}'\n")).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            bin
        };
        let old = make(home.path().join(".local/bin"), "0.131.0-alpha.9");
        // above any real install, since the apps in /Applications are candidates too
        let new = make(home.path().join(".codex/.sandbox-bin"), "999.0.0");
        assert_eq!(find_codex(&env, None), Some(new));
        assert_eq!(find_codex(&env, Some(&old)), Some(old.clone()), "a path the user set always wins");
    }

    #[cfg(unix)]
    #[test]
    fn only_a_codex_that_has_a_background_server_is_told_to_skip_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, help: &str| {
            let bin = dir.path().join(name);
            std::fs::write(&bin, format!("#!/bin/sh\nprintf '%s\\n' 'Usage: codex [OPTIONS] [PROMPT]' '{help}'\n")).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            bin
        };
        assert!(has_no_daemon(&make("new", "      --no-daemon")));
        assert!(!has_no_daemon(&make("old", "  -m, --model <MODEL>")));
        assert!(!has_no_daemon(&dir.path().join("missing")));
    }

    #[cfg(unix)]
    #[test]
    fn poll_homes_deduplicates_symlinked_auth_and_query_sets_codex_home() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_owned();
        let default_codex = home.join(".codex");
        std::fs::create_dir_all(default_codex.join("sessions")).unwrap();
        std::fs::write(default_codex.join("auth.json"), "{}").unwrap();

        // K2 shadow sharing auth.json via symlink must not be polled twice
        let linked = home.join(".k2/userdata/providers/codex/c_linked/shadow");
        std::fs::create_dir_all(&linked).unwrap();
        symlink(default_codex.join("auth.json"), linked.join("auth.json")).unwrap();
        symlink(default_codex.join("sessions"), linked.join("sessions")).unwrap();

        // K2 shadow with its own auth.json (even with symlinked sessions) MUST be polled
        let own = home.join(".k2/userdata/providers/codex/c_own/shadow");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("auth.json"), "{}").unwrap();
        symlink(default_codex.join("sessions"), own.join("sessions")).unwrap();

        // extra home with its own auth.json
        let extra_home = dir.path().join("extra-codex");
        std::fs::create_dir_all(&extra_home).unwrap();
        std::fs::write(extra_home.join("auth.json"), "{}").unwrap();

        let env = Env { home: Some(home.clone()), ..Default::default() };
        let extra = ExtraPaths { codex_homes: vec![extra_home.clone()], ..Default::default() };
        let homes = poll_homes(&env, &extra);
        assert_eq!(homes, vec![None, Some(extra_home.clone()), Some(own.clone())]);

        // query passes CODEX_HOME when provided
        let bin = dir.path().join("codex");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\nread l; echo '{{\"id\":0,\"result\":{{}}}}'\nread l; read l\nif [ \"$CODEX_HOME\" = \"{}\" ]; then echo '{{\"id\":1,\"result\":{{\"accountId\":\"acc-b\",\"rateLimits\":{{\"primary\":{{\"usedPercent\":20,\"windowDurationMins\":300}}}}}}}}'; else echo '{{\"error\":{{\"code\":-32600,\"message\":\"codex account authentication required\"}},\"id\":1}}'; fi\n",
                own.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let snaps = query(&bin, Some(&own), Duration::from_secs(5), 10).unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].account.as_deref(), Some(account_digest("acc-b").as_str()));
        assert_eq!(query(&bin, None, Duration::from_secs(5), 10), Err(NOT_SIGNED_IN.to_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn run_cli_kills_grandchildren_when_stdout_times_out() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("leaked");
        let bin = dir.path().join("codex");
        // child spawns a grandchild holding stdout open and exits immediately
        std::fs::write(&bin, format!("#!/bin/sh\n(sleep 1; touch '{}') &\nexit 0\n", mark.display())).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = Instant::now();
        assert_eq!(run_cli_with_timeout(&bin, "--version", Duration::from_millis(250)), None);
        assert!(started.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(1200));
        assert!(!mark.exists(), "grandchild holding stdout open must be killed on timeout");
    }

    #[test]
    fn a_missing_binary_is_an_error_not_a_panic() {
        let missing = std::env::temp_dir().join("aiut-nope").join(super::super::exe("codex"));
        assert!(query(&missing, None, Duration::from_secs(1), 0).is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn homebrew_and_npm_codex_installs_are_candidates() {
        let home = std::env::temp_dir().join("aiut-home-unix");
        let env = Env { home: Some(home.clone()), roaming: None, local: None, claude_config_dir: None, codex_home: None, antigravity_data_dir: None, t3code_home: None, xdg_data_home: None, opencode_db: None };
        let c = candidates(&env, None);
        for p in [
            home.join(".local/bin/codex"),
            PathBuf::from("/opt/homebrew/bin/codex"),
            PathBuf::from("/usr/local/bin/codex"),
            PathBuf::from(format!("/opt/homebrew/lib/node_modules/@openai/codex/vendor/{CODEX_TARGET}/codex/codex")),
            home.join(format!(".npm-global/lib/node_modules/@openai/codex/vendor/{CODEX_TARGET}/codex/codex")),
            #[cfg(target_os = "macos")]
            PathBuf::from("/Applications/Codex.app/Contents/Resources/codex"),
        ] {
            assert!(c.contains(&p), "{} missing", p.display());
        }
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(CODEX_TARGET, "aarch64-apple-darwin");
        }
    }
}
