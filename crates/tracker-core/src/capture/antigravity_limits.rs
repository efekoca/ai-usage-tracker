//! Antigravity limit reads through the `agy` CLI's own `/usage` command in print mode
//! (`agy -p /usage --output-format json`). The command makes no model request and starts no
//! conversation; it uses the user's own CLI and Google sign-in.
//!
//! Output: `command.data.groups[]` (`name`, `buckets[]`), each bucket
//! `{id, window: "5h" | "weekly", remaining_fraction, reset_time (RFC 3339)}`. Gemini models
//! share one pool (`gemini-5h`, `gemini-weekly`), Claude and GPT-OSS another (`3p-…`).

use crate::discovery::Env;
use crate::model::{account_digest, parse_ts_ms, Accuracy, LimitSnapshot, Provider, Tool};
use crate::sources::{f64_at, str_at};
use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const SOURCE: &str = "antigravity_cli_usage";
/// `limit_id` of the pool Gemini models draw from; any other pool holds the remaining models.
pub const GEMINI_POOL: &str = "gemini";

pub fn candidates(env: &Env, configured: Option<&Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(p) = configured {
        v.push(p.to_owned());
    }
    let agy = super::exe("agy");
    #[cfg(windows)]
    {
        v.extend(env.local.iter().map(|l| l.join("agy").join("bin").join(&agy)));
        v.extend(super::path_dirs().into_iter().map(|d| d.join(&agy)));
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            v.push(PathBuf::from(pf).join("Google").join("antigravity-cli").join(&agy));
        }
    }
    #[cfg(not(windows))]
    v.extend(super::unix_bin_dirs(env).into_iter().map(|d| d.join(&agy)));
    // the Antigravity 2.0 app's own copy, kept off PATH; last, so a CLI installed apart wins
    v.extend(env.home.iter().map(|h| h.join(".gemini").join("bin").join(&agy)));
    v.retain(|p| p.is_absolute());
    v
}

pub fn find_agy(env: &Env, configured: Option<&Path>) -> Option<PathBuf> {
    candidates(env, configured).into_iter().find(|p| p.is_file())
}

/// An Antigravity profile home to poll. `gemini_home: None` uses the CLI's default home
/// (`~/.gemini`, clearing any inherited `GEMINI_HOME`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub gemini_home: Option<PathBuf>,
    /// Hashed profile digest when polling multiple or non-default profiles; `None` when only the
    /// default `~/.gemini` profile exists so single-profile behavior stays unchanged.
    pub account: Option<String>,
}

fn t3code_homes(env: &Env) -> Vec<PathBuf> {
    if let Some(h) = &env.t3code_home {
        vec![PathBuf::from(h)]
    } else if let Some(h) = &env.home {
        vec![h.join(".k2"), h.join(".t3")]
    } else {
        Vec::new()
    }
}

fn has_profile_data(home: &Path) -> bool {
    let acp = home.join("antigravity-acp");
    let cli = home.join("antigravity-cli");
    acp.join("antigravity-oauth-token").is_file()
        || cli.join("antigravity-oauth-token").is_file()
        || acp.join("conversations").is_dir()
        || cli.join("conversations").is_dir()
}

fn installation_ids(home: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    for surface in ["antigravity-acp", "antigravity-cli", "antigravity"] {
        let Ok(raw) = std::fs::read_to_string(home.join(surface).join("installation_id")) else { continue };
        let id = raw.trim();
        if !id.is_empty() && id.len() <= 128 && !ids.iter().any(|x| x == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

fn profile_digest(id: Option<&str>, canon: Option<&Path>) -> String {
    if let Some(id) = id {
        account_digest(&format!("antigravity:{id}"))
    } else if let Some(p) = canon {
        account_digest(&format!("antigravity-home:{}", p.to_string_lossy()))
    } else {
        account_digest("antigravity:default")
    }
}

/// Discovers distinct Antigravity profile homes to poll: the default `~/.gemini` plus K2/T3 Code
/// managed instances under `<home>/{userdata,dev}/providers/antigravity/<instance>` that hold
/// auth or conversation data, deduplicated by canonical path and installation id.
pub fn profiles(env: &Env) -> Vec<Profile> {
    let default_dir = env.home.as_ref().map(|h| h.join(".gemini"));
    let default_exists = default_dir.as_deref().is_some_and(Path::is_dir);
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut default_canon = None;
    let mut default_id = None;
    if let Some(dir) = default_dir.as_deref().filter(|d| d.is_dir()) {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        seen_paths.insert(canon.clone());
        default_canon = Some(canon);
        let ids = installation_ids(dir);
        default_id = ids.first().cloned();
        seen_ids.extend(ids);
    }

    let mut candidates = Vec::new();
    for base in t3code_homes(env) {
        for state in ["userdata", "dev"] {
            let Ok(rd) = std::fs::read_dir(base.join(state).join("providers").join("antigravity")) else { continue };
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            entries.sort();
            candidates.extend(entries);
        }
    }

    let mut managed: Vec<(PathBuf, PathBuf, Option<String>)> = Vec::new();
    for dir in candidates {
        if !has_profile_data(&dir) {
            continue;
        }
        let canon = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !seen_paths.insert(canon.clone()) {
            continue;
        }
        let ids = installation_ids(&dir);
        if ids.iter().any(|id| seen_ids.contains(id)) {
            continue;
        }
        let primary_id = ids.first().cloned();
        seen_ids.extend(ids);
        managed.push((dir, canon, primary_id));
    }

    if managed.is_empty() {
        return vec![Profile { gemini_home: None, account: None }];
    }

    let mut out = Vec::with_capacity(managed.len() + usize::from(default_exists));
    if default_exists {
        out.push(Profile {
            gemini_home: None,
            account: Some(profile_digest(default_id.as_deref(), default_canon.as_deref())),
        });
    }
    for (dir, canon, id) in managed {
        out.push(Profile {
            gemini_home: Some(dir),
            account: Some(profile_digest(id.as_deref(), Some(&canon))),
        });
    }
    out
}

fn window_of(w: &str) -> Option<&'static str> {
    match w.to_ascii_lowercase().as_str() {
        "5h" | "five_hour" => Some("five_hour"),
        "weekly" | "7d" | "seven_day" => Some("seven_day"),
        "daily" | "1d" => Some("one_day"),
        _ => None,
    }
}

/// The pool a bucket belongs to: its id without the window (`gemini-5h` → `gemini`).
fn pool_of(bucket: &Value, group: &Value) -> String {
    let id = str_at(bucket, "id").unwrap_or("");
    match id.rsplit_once('-') {
        Some((pool, _)) if !pool.is_empty() => pool.to_ascii_lowercase(),
        _ => str_at(group, "name").unwrap_or("antigravity").to_ascii_lowercase().replace(' ', "_"),
    }
}

pub fn parse_output(v: &Value, now_ms: i64) -> Vec<LimitSnapshot> {
    let groups = v.pointer("/command/data/groups").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for g in &groups {
        for b in g.get("buckets").and_then(Value::as_array).into_iter().flatten() {
            let Some(window) = str_at(b, "window").and_then(window_of) else { continue };
            let Some(left) = f64_at(b, "remaining_fraction").filter(|f| f.is_finite()) else { continue };
            out.push(LimitSnapshot {
                ts_ms: now_ms,
                provider: Provider::Google,
                tool: Tool::Antigravity,
                account: None,
                limit_id: pool_of(b, g),
                window: window.into(),
                used_pct: Some(((1.0 - left.clamp(0.0, 1.0)) * 100.0 * 100.0).round() / 100.0),
                // an unused pool says 1970: no window is open
                resets_at: str_at(b, "reset_time").and_then(parse_ts_ms).filter(|&ms| ms > 0).map(|ms| ms / 1000),
                status: None,
                plan: None,
                source: SOURCE.into(),
                accuracy: Accuracy::Captured,
            });
        }
    }
    out
}

/// The JSON document in the CLI's output; log lines around it are ignored.
fn json_document(stdout: &str) -> Option<Value> {
    stdout.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok()).find(Value::is_object)
}

/// Without a Google sign-in agy prints `authentication required` to stderr.
pub const NOT_SIGNED_IN: &str = "agy_not_signed_in";
/// The signed-in Google account needs verification or is not eligible for Antigravity.
pub const NOT_ELIGIBLE: &str = "agy_not_eligible";
/// It ended with no limits and no word on why: no network, an option it no longer takes, an empty
/// answer. Nothing here says the sign-in is gone.
pub const NO_USAGE: &str = "agy_no_usage";

/// Extracts a Google account verification URL when agy includes one in its eligibility error.
fn google_verify_url(text: &str) -> Option<&str> {
    text.split_whitespace().find_map(|tok| {
        let url = tok.trim_start_matches(['(', '[', '<', '"', '\'']).trim_end_matches(['.', ',', ')', ']', '>', ';', '"', '\'']);
        url.starts_with("https://accounts.google.com/").then_some(url)
    })
}

/// Only actual account eligibility / verification failures — not transient DNS/TLS errors that
/// agy also prefixes with `Eligibility check failed:`.
fn is_not_eligible(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("not eligible for antigravity")
        || low.contains("verify your account")
        || (low.contains("eligibility check failed") && google_verify_url(text).is_some())
}

fn read_output(stdout: &str, stderr: &str, now_ms: i64) -> Result<Vec<LimitSnapshot>, String> {
    let doc = json_document(stdout);
    let failed = doc.as_ref().and_then(|d| str_at(d, "status")).filter(|s| !s.eq_ignore_ascii_case("success"));
    let snaps = doc.as_ref().filter(|_| failed.is_none()).map(|d| parse_output(d, now_ms)).unwrap_or_default();
    if !snaps.is_empty() {
        return Ok(snaps);
    }
    let told = doc.as_ref().and_then(|d| str_at(d, "error")).filter(|e| !e.is_empty());
    let texts = [Some(stderr), told];
    if texts.into_iter().flatten().any(|t| t.to_ascii_lowercase().contains("authentication required")) {
        return Err(NOT_SIGNED_IN.into());
    }
    if texts.into_iter().flatten().any(is_not_eligible) {
        return Err(match texts.into_iter().flatten().find_map(google_verify_url) {
            Some(url) => format!("{NOT_ELIGIBLE}:{url}"),
            None => NOT_ELIGIBLE.into(),
        });
    }
    Err(failed.map_or(NO_USAGE.into(), |status| format!("agy reported {}", told.unwrap_or(status))))
}

pub fn query(bin: &Path, work_dir: &Path, gemini_home: Option<&Path>, timeout: Duration, now_ms: i64) -> Result<Vec<LimitSnapshot>, String> {
    let mut cmd = Command::new(bin);
    cmd.args(["-p", "/usage", "--output-format", "json", "--print-timeout"])
        .arg(format!("{}s", timeout.as_secs().max(1)))
        .current_dir(work_dir)
        // a read must not update the user's install behind their back
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match gemini_home {
        Some(home) => {
            cmd.env("GEMINI_HOME", home);
        }
        None => {
            cmd.env_remove("GEMINI_HOME");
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
    let mut child = cmd.spawn().map_err(|e| format!("cannot start agy: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(4 << 20).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(1 << 16).read_to_end(&mut buf);
        let _ = err_tx.send(buf);
    });
    let out = match rx.recv_timeout(timeout + Duration::from_secs(5)) {
        Ok(out) => {
            super::stop_tree(&mut child, None, super::EXIT_GRACE);
            out
        }
        Err(_) => {
            super::kill_tree(&mut child);
            return Err("agy did not answer in time".to_string());
        }
    };
    let errors = err_rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    read_output(&String::from_utf8_lossy(&out), &String::from_utf8_lossy(&errors), now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({"conversation_id": "", "status": "SUCCESS", "num_turns": 0, "command": {"name": "usage", "data": {"groups": [
            {"name": "Gemini Models", "buckets": [
                {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.9950135350227356, "reset_time": "2026-10-12T08:57:30Z"},
                {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.25, "reset_time": "2026-10-08T11:09:06Z"}]},
            {"name": "Claude and GPT models", "buckets": [
                {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 1, "reset_time": "2026-10-15T06:09:44Z"},
                {"id": "3p-5h", "window": "5h", "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z"}]}]}}})
    }

    #[test]
    fn each_pool_and_window_becomes_a_reading() {
        let s = parse_output(&sample(), 7);
        let got: Vec<(&str, &str, Option<f64>, Option<i64>)> =
            s.iter().map(|x| (x.limit_id.as_str(), x.window.as_str(), x.used_pct, x.resets_at)).collect();
        assert_eq!(
            got,
            [
                ("gemini", "seven_day", Some(0.5), Some(1_791_795_450)),
                ("gemini", "five_hour", Some(75.0), Some(1_791_457_746)),
                ("3p", "seven_day", Some(0.0), Some(1_792_044_584)),
                ("3p", "five_hour", Some(0.0), None),
            ]
        );
        assert!(s.iter().all(|x| x.provider == Provider::Google && x.accuracy == Accuracy::Captured && x.ts_ms == 7));
    }

    #[test]
    fn unknown_windows_and_odd_values_are_skipped_or_clamped() {
        let v = json!({"command": {"data": {"groups": [{"name": "New Pool", "buckets": [
            {"id": "x", "window": "monthly", "remaining_fraction": 0.5},
            {"window": "5h", "remaining_fraction": -0.2},
            {"id": "p-5h", "window": "5h"}]}]}}});
        let s = parse_output(&v, 1);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].limit_id.as_str(), s[0].used_pct), ("new_pool", Some(100.0)));
        assert!(parse_output(&json!({"status": "SUCCESS"}), 1).is_empty());
    }

    #[test]
    fn only_agys_own_words_count_as_a_sign_out() {
        // what agy 2026-11 prints without a sign-in
        let out = r#"{"conversation_id":"","status":"ERROR","response":"","error":"authentication failed or timed out"}"#;
        let err = "Error: authentication required. Run 'agy' to log in, then retry.\nerror: authentication failed or timed out\n";
        assert_eq!(read_output(out, err, 1), Err(NOT_SIGNED_IN.to_owned()));
        assert_eq!(read_output(out, "error: authentication failed or timed out\n", 1), Err("agy reported authentication failed or timed out".to_owned()), "it may have timed out");
        assert_eq!(read_output("", "error: unknown flag: --output-format\n", 1), Err(NO_USAGE.to_owned()));
        assert_eq!(read_output("", "", 1), Err(NO_USAGE.to_owned()), "no network, no word on why");
        assert_eq!(read_output(r#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#, "", 1), Err(NO_USAGE.to_owned()), "signed in with no limits to show");
        assert_eq!(read_output(r#"{"status":"QUOTA"}"#, "", 1), Err("agy reported QUOTA".to_owned()));
        assert_eq!(read_output(&sample().to_string(), "Error: authentication required", 1).map(|s| s.len()), Ok(4), "limits win over a stray line");
    }

    #[test]
    fn eligibility_errors_extract_only_google_verification_links() {
        let verify = "https://accounts.google.com/v3/signin/continue?plt=tok123&authuser";
        let out = json!({
            "status": "ERROR",
            "error": format!("Eligibility check failed: Your current account is not eligible for Antigravity. Verify your account to continue.\n\nPlease verify your account in your browser to continue:\n{verify}")
        })
        .to_string();
        assert_eq!(read_output(&out, "", 1), Err(format!("{NOT_ELIGIBLE}:{verify}")));

        let no_link = json!({"status": "ERROR", "error": "Eligibility check failed: Your current account is not eligible for Antigravity."}).to_string();
        assert_eq!(read_output(&no_link, "", 1), Err(NOT_ELIGIBLE.to_owned()));

        let spoofed = json!({"status": "ERROR", "error": "Eligibility check failed: Your current account is not eligible for Antigravity. https://accounts.google.com.evil.example/signin"}).to_string();
        assert_eq!(read_output(&spoofed, "", 1), Err(NOT_ELIGIBLE.to_owned()), "non-Google hosts are never passed through");

        let quoted = json!({"status": "ERROR", "error": format!("Eligibility check failed: Verify your account at <{verify}>.")}).to_string();
        assert_eq!(read_output(&quoted, "", 1), Err(format!("{NOT_ELIGIBLE}:{verify}")), "wrapped URLs trim symmetric brackets");

        let dns = json!({"status": "ERROR", "error": "Eligibility check failed: Post \"https://daily-cloudcode-pa.googleapis.com/v1internal:loadCodeAssist\": dial tcp: lookup daily-cloudcode-pa.googleapis.com: no such host"}).to_string();
        assert!(read_output(&dns, "", 1).unwrap_err().starts_with("agy reported "), "transient network errors are not misclassified as account ineligibility");

        let tls = json!({"status": "ERROR", "error": "Eligibility check failed: failed to get profile picture: Get \"https://lh3.googleusercontent.com/a/xyz\": net/http: TLS handshake timeout"}).to_string();
        assert!(read_output(&tls, "", 1).unwrap_err().starts_with("agy reported "), "TLS timeouts are not misclassified as account ineligibility");
    }

    #[cfg(unix)]
    #[test]
    fn a_cli_that_says_so_on_stderr_is_signed_out() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("agy");
        std::fs::write(&bin, "#!/bin/sh\necho 'Error: authentication required.' >&2\necho '{\"status\":\"ERROR\"}'\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(query(&bin, dir.path(), None, Duration::from_secs(5), 0), Err(NOT_SIGNED_IN.to_owned()));
    }

    #[test]
    fn log_lines_around_the_document_are_ignored() {
        let text = format!("Fetching usage...\n{}\nbye\n", sample());
        assert_eq!(json_document(&text).unwrap()["status"], "SUCCESS");
        assert!(json_document("no json here").is_none());
    }

    #[test]
    fn install_locations_are_absolute() {
        let home = std::env::temp_dir().join("aiut-home-agy");
        let env = Env { home: Some(home.clone()), local: Some(home.join("AppData").join("Local")), ..Default::default() };
        let c = candidates(&env, None);
        assert!(c.iter().all(|p| p.is_absolute()));
        #[cfg(windows)]
        assert_eq!(c[0], home.join("AppData").join("Local").join("agy").join("bin").join("agy.exe"));
        #[cfg(not(windows))]
        assert!(c.contains(&home.join(".local").join("bin").join("agy")));
        assert_eq!(c.last(), Some(&home.join(".gemini").join("bin").join(super::super::exe("agy"))), "the app's own copy, last");
    }

    #[test]
    fn profiles_discover_and_deduplicate_default_and_managed_homes() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_owned();
        let env = Env { home: Some(home.clone()), ..Default::default() };
        // single profile: default only, no account digest added
        assert_eq!(profiles(&env), vec![Profile { gemini_home: None, account: None }]);

        // create default ~/.gemini + two K2 userdata profiles + duplicate dev profile + empty profile
        std::fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
        std::fs::write(home.join(".gemini/antigravity-cli/installation_id"), "id-default\n").unwrap();

        let p1 = home.join(".k2/userdata/providers/antigravity/inst1");
        std::fs::create_dir_all(p1.join("antigravity-acp")).unwrap();
        std::fs::write(p1.join("antigravity-acp/antigravity-oauth-token"), "tok1").unwrap();
        std::fs::write(p1.join("antigravity-acp/installation_id"), "id-one\n").unwrap();

        // duplicate installation_id in dev must be deduplicated
        let p1_dup = home.join(".k2/dev/providers/antigravity/inst1-dup");
        std::fs::create_dir_all(p1_dup.join("antigravity-acp")).unwrap();
        std::fs::write(p1_dup.join("antigravity-acp/antigravity-oauth-token"), "tok1").unwrap();
        std::fs::write(p1_dup.join("antigravity-acp/installation_id"), "id-one").unwrap();

        // second distinct profile identified by conversations dir without installation_id
        let p2 = home.join(".t3/userdata/providers/antigravity/inst2");
        std::fs::create_dir_all(p2.join("antigravity-acp/conversations")).unwrap();

        // empty profile without token or conversations is skipped
        let empty = home.join(".k2/userdata/providers/antigravity/inst-empty");
        std::fs::create_dir_all(empty.join("antigravity-acp")).unwrap();

        let got = profiles(&env);
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got[0].gemini_home, None);
        assert_eq!(got[1].gemini_home.as_deref(), Some(p1.as_path()));
        assert_eq!(got[2].gemini_home.as_deref(), Some(p2.as_path()));
        // every account is a 16-char hex digest, distinct, never leaking raw path or token
        let accounts: HashSet<&str> = got.iter().filter_map(|p| p.account.as_deref()).collect();
        assert_eq!(accounts.len(), 3);
        for acc in &accounts {
            assert!(crate::model::is_account_digest(acc), "{acc}");
            assert!(!acc.contains("inst") && !acc.contains("tok"));
        }

        // T3CODE_HOME overrides ~/.k2 and ~/.t3
        let custom = dir.path().join("custom-k2");
        let p_custom = custom.join("userdata/providers/antigravity/only");
        std::fs::create_dir_all(p_custom.join("antigravity-acp")).unwrap();
        std::fs::write(p_custom.join("antigravity-acp/antigravity-oauth-token"), "tokc").unwrap();
        let custom_env = Env { home: None, t3code_home: Some(custom.to_string_lossy().into_owned()), ..Default::default() };
        let custom_profiles = profiles(&custom_env);
        assert_eq!(custom_profiles.len(), 1);
        assert_eq!(custom_profiles[0].gemini_home.as_deref(), Some(p_custom.as_path()));
        assert!(custom_profiles[0].account.as_deref().is_some_and(crate::model::is_account_digest));
    }

    #[cfg(unix)]
    #[test]
    fn query_passes_gemini_home_and_kills_on_timeout() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let home_a = dir.path().join("home-a");
        std::fs::create_dir_all(&home_a).unwrap();
        let bin = dir.path().join("agy");
        let body = sample().to_string();
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\nif [ \"$GEMINI_HOME\" = \"{}\" ]; then printf '%s\\n' '{}'; else echo 'Error: authentication required.' >&2; fi\n",
                home_a.display(),
                body
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(query(&bin, dir.path(), Some(&home_a), Duration::from_secs(5), 9).map(|s| s.len()), Ok(4));
        assert_eq!(query(&bin, dir.path(), None, Duration::from_secs(5), 9), Err(NOT_SIGNED_IN.to_owned()));

        // timeout kills the child directly without waiting an extra EXIT_GRACE
        let hang = dir.path().join("agy-hang");
        std::fs::write(&hang, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&hang, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = std::time::Instant::now();
        assert_eq!(query(&hang, dir.path(), None, Duration::from_secs(0), 9), Err("agy did not answer in time".to_owned()));
        assert!(started.elapsed() < Duration::from_secs(7), "should kill directly on timeout without extra grace: {:?}", started.elapsed());
    }

    #[test]
    fn a_missing_binary_is_an_error_not_a_panic() {
        let missing = std::env::temp_dir().join("aiut-nope").join(super::super::exe("agy"));
        assert!(query(&missing, &std::env::temp_dir(), None, Duration::from_secs(1), 0).is_err());
    }
}
