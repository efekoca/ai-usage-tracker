//! Opt-in live capture. Everything here is off by default, changes outside this app's own
//! folder are recorded in [`claude_settings::CaptureState`] and can be reverted in one step.

pub mod antigravity_limits;
pub mod claude_settings;
pub mod claude_signin;
pub mod claude_usage;
pub mod codex_hooks;
pub mod codex_limits;
pub mod handoff;
pub mod otlp;
pub mod refresh_hook;
pub mod statusline;

use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAX_LINE: usize = 1024 * 1024;

/// Why no line came: the time ran out, or the CLI closed its output (it exited or crashed).
pub(crate) fn no_answer(e: mpsc::RecvTimeoutError, cli: &str) -> String {
    match e {
        mpsc::RecvTimeoutError::Timeout => format!("{cli} did not answer in time"),
        mpsc::RecvTimeoutError::Disconnected => format!("{cli} stopped before answering"),
    }
}

/// Lines are capped and the queue is bounded, so a misbehaving child cannot exhaust memory.
pub(crate) fn json_lines(out: impl Read + Send + 'static) -> mpsc::Receiver<Value> {
    let (tx, rx) = mpsc::sync_channel::<Value>(64);
    std::thread::spawn(move || {
        let mut reader = BufReader::new(out);
        let mut line = Vec::new();
        loop {
            line.clear();
            match (&mut reader).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if line.len() > MAX_LINE && line.last() != Some(&b'\n') {
                // an oversized line: skip the rest of it
                let mut rest = Vec::new();
                loop {
                    rest.clear();
                    match (&mut reader).take(MAX_LINE as u64).read_until(b'\n', &mut rest) {
                        Ok(0) | Err(_) => return,
                        Ok(_) if rest.last() == Some(&b'\n') => break,
                        Ok(_) => {}
                    }
                }
                continue;
            }
            if let Ok(v) = serde_json::from_slice::<Value>(&line)
                && tx.send(v).is_err()
            {
                return;
            }
        }
    });
    rx
}

/// A relative PATH entry would resolve against the current folder, which is not trusted.
/// A CLI this app reads limits through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
    Antigravity,
}

impl Cli {
    /// The maker's documented installer: (Unix script, the shell it runs in, Windows script).
    /// None of them asks anything; each puts the CLI where this app looks for it and leaves an
    /// existing install alone.
    fn installer(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Cli::Claude => ("https://claude.ai/install.sh", "bash", "https://claude.ai/install.ps1"),
            Cli::Codex => ("https://chatgpt.com/codex/install.sh", "sh", "https://chatgpt.com/codex/install.ps1"),
            Cli::Antigravity => ("https://antigravity.google/cli/install.sh", "bash", "https://antigravity.google/cli/install.ps1"),
        }
    }
}

fn installer_command(cli: Cli) -> Command {
    let (unix, shell, windows) = cli.installer();
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = (unix, shell);
        // Windows' own copy, never one in the app's folder or on PATH
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let mut c = Command::new(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
        // older Windows PowerShell may not offer TLS 1.2 on its own
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"]).arg(format!(
            "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072; irm {windows} | iex"
        ));
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(windows))]
    let mut c = {
        let _ = windows;
        let mut c = Command::new("bash");
        c.args(["-c", &format!("set -o pipefail; {{ curl -fsSL {unix} || wget -qO- {unix}; }} | {shell}")]);
        c
    };
    c.env("CODEX_NON_INTERACTIVE", "1");
    c
}

pub fn install(cli: Cli, timeout: Duration) -> Result<(), String> {
    run_installer(installer_command(cli), timeout)
}

fn run_installer(mut cmd: Command, timeout: Duration) -> Result<(), String> {
    // its own process group, so a timeout also ends the downloads and installers it started
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let deadline = Instant::now() + timeout;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("install_failed:{e}"))?;
    let mut stderr = child.stderr.take().ok_or("install_failed:no stderr")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(64 << 10).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            Ok(None) => {
                kill_tree(&mut child);
                return Err("install_failed:timed out".into());
            }
            Err(e) => {
                kill_tree(&mut child);
                return Err(format!("install_failed:{e}"));
            }
        }
    };
    if status.success() {
        return Ok(());
    }
    // something the installer left running may still hold its error output open
    let err = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let err = String::from_utf8_lossy(&err);
    let last = err.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("").chars().take(200).collect::<String>();
    Err(format!("install_failed:{}", if last.is_empty() { status.to_string() } else { last }))
}

/// Ends a child and everything it started. On Unix the child must lead its own process group
/// (`process_group(0)`).
/// How long a CLI gets to exit by itself once its input closes, so it is not cut off while it saves
/// its settings or a refreshed sign-in.
pub const EXIT_GRACE: Duration = Duration::from_secs(2);

/// Closes the child's input, waits up to `grace` for it to exit by itself, then ends what is left of
/// its tree. Returns whether it exited by itself.
pub fn stop_tree(child: &mut std::process::Child, stdin: Option<std::process::ChildStdin>, grace: Duration) -> bool {
    drop(stdin);
    let until = Instant::now() + grace;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                kill_tree(child);
                return false;
            }
        }
    }
}

/// Whether `pid` is still an unreaped child of this process (running or zombie), so its process
/// group id cannot have been reused yet.
#[cfg(unix)]
fn is_unreaped_child(pid: u32) -> bool {
    let id = libc::id_t::from(pid);
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: `WNOHANG | WNOWAIT` only inspects whether `id` is an unreaped child without
        // blocking or reaping it.
        let rc = unsafe { libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
        if rc == 0 {
            return true;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

pub fn kill_tree(child: &mut std::process::Child) {
    // a direct call: procps-ng 4.0.2's `kill -KILL -<group>` (Debian 12) exits 0 and signals nothing.
    // Signal `-group` only while `child` has not been reaped yet, so a reused pid is never hit.
    #[cfg(unix)]
    if is_unreaped_child(child.id())
        && let Ok(group) = libc::pid_t::try_from(child.id())
    {
        // SAFETY: plain syscall; the group is the child's own, created by `process_group(0)`
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    // Windows finds the tree through a running parent; an exited one's id may already be reused
    #[cfg(windows)]
    if matches!(child.try_wait(), Ok(None)) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let taskkill = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join(r"System32\taskkill.exe");
        let _ = Command::new(taskkill).args(["/T", "/F", "/PID", &child.id().to_string()]).creation_flags(CREATE_NO_WINDOW).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub(crate) fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).collect()).unwrap_or_default()
}

pub(crate) fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Apps started from Finder or at login get only the system PATH, without Homebrew or ~/.local/bin.
#[cfg(not(windows))]
pub(crate) fn unix_bin_dirs(env: &crate::discovery::Env) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = env.home.iter().map(|h| h.join(".local").join("bin")).collect();
    v.extend(path_dirs());
    v.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    v.extend(node_manager_bins(env));
    dedup_paths(v)
}

#[cfg(not(windows))]
fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::with_capacity(paths.len());
    paths.into_iter().filter(|p| seen.insert(p.clone())).collect()
}

/// Where Node version managers put `node` and globally installed CLIs, newest Node first.
#[cfg(not(windows))]
fn node_manager_bins(env: &crate::discovery::Env) -> Vec<PathBuf> {
    let Some(home) = &env.home else { return Vec::new() };
    let newest_first = |dir: PathBuf, bin: &str| {
        let mut versions: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        let key = |p: &PathBuf| -> Vec<u64> {
            p.file_name().and_then(|n| n.to_str()).unwrap_or("").trim_start_matches('v').split('.').map(|x| x.parse().unwrap_or(0)).collect()
        };
        versions.sort_by_key(|p| std::cmp::Reverse(key(p)));
        versions.into_iter().map(|p| p.join(bin)).collect::<Vec<_>>()
    };
    let mut v = vec![home.join(".volta/bin"), home.join(".bun/bin")];
    v.extend(newest_first(home.join(".nvm/versions/node"), "bin"));
    for fnm in [home.join(".local/share/fnm"), home.join("Library/Application Support/fnm")] {
        v.extend(newest_first(fnm.join("node-versions"), "installation/bin"));
    }
    v
}

/// Global npm package folders: `%APPDATA%\npm` on Windows, the Homebrew or system prefix elsewhere.
pub(crate) fn npm_roots(env: &crate::discovery::Env) -> Vec<PathBuf> {
    if cfg!(windows) {
        return env.roaming.iter().map(|r| r.join("npm/node_modules")).collect();
    }
    let mut v: Vec<PathBuf> = ["/opt/homebrew/lib/node_modules", "/usr/local/lib/node_modules"].map(PathBuf::from).into();
    v.extend(env.home.iter().map(|h| h.join(".npm-global/lib/node_modules")));
    v
}

/// The npm-installed CLIs are node scripts, which need `node` on the child's PATH; the CLI's own
/// folder comes first, so a copy under a version manager runs with that manager's `node`.
#[cfg(not(windows))]
pub(crate) fn set_child_path(cmd: &mut std::process::Command, bin: &std::path::Path) {
    if let Some(p) = child_path(bin) {
        cmd.env("PATH", p);
    }
}

/// The PATH [`set_child_path`] gives, for a program started some other way.
#[cfg(not(windows))]
pub fn child_path(bin: &std::path::Path) -> Option<std::ffi::OsString> {
    let own = bin.parent().filter(|d| d.is_absolute()).map(|d| d.to_path_buf());
    std::env::join_paths(own.into_iter().chain(unix_bin_dirs(&crate::discovery::Env::from_system()))).ok()
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn a_cli_whose_input_closes_exits_by_itself_and_one_that_does_not_is_ended() {
        use std::os::unix::process::CommandExt;
        let spawn = |program: &str, args: &[&str]| {
            let mut c = Command::new(program);
            c.args(args).stdin(Stdio::piped()).stdout(Stdio::null()).process_group(0);
            c.spawn().unwrap()
        };
        let mut cat = spawn("/bin/cat", &[]);
        let input = cat.stdin.take();
        assert!(stop_tree(&mut cat, input, EXIT_GRACE));
        let mut sleeper = spawn("/bin/sleep", &["30"]);
        let input = sleeper.stdin.take();
        let at = Instant::now();
        assert!(!stop_tree(&mut sleeper, input, Duration::from_millis(200)));
        assert!(at.elapsed() < Duration::from_secs(5));
    }

    use super::*;

    #[test]
    fn a_cli_that_exited_is_told_apart_from_a_slow_one() {
        let (tx, rx) = mpsc::channel::<Value>();
        assert_eq!(rx.recv_timeout(Duration::from_millis(1)).map_err(|e| no_answer(e, "codex")), Err("codex did not answer in time".into()));
        drop(tx);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).map_err(|e| no_answer(e, "codex")), Err("codex stopped before answering".into()));
    }

    #[cfg(not(windows))]
    #[test]
    fn a_failing_installer_reports_its_last_error_line() {
        let run = |script: &str, secs| {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            run_installer(c, Duration::from_secs(secs))
        };
        assert_eq!(run("echo fetching >&2; echo 'Error: unsupported architecture' >&2; exit 1", 5), Err("install_failed:Error: unsupported architecture".into()));
        assert_eq!(run("exit 0", 5), Ok(()));
        assert_eq!(run("sleep 30", 1), Err("install_failed:timed out".into()));
    }

    #[cfg(not(windows))]
    #[test]
    fn the_timeout_ends_an_installer_that_closed_its_output_and_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("mark");
        let mut c = Command::new("sh");
        c.args(["-c", &format!("(sleep 2; touch '{}') & exec 2>&-; sleep 30", mark.display())]);
        let started = Instant::now();
        assert_eq!(run_installer(c, Duration::from_millis(500)), Err("install_failed:timed out".into()));
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        std::thread::sleep(Duration::from_secs(3));
        assert!(!mark.exists(), "a process the installer started outlived the timeout");
    }

    #[test]
    fn each_cli_installs_with_its_makers_documented_script() {
        let script = |cli| format!("{:?}", installer_command(cli));
        for (cli, host) in [(Cli::Claude, "claude.ai/install"), (Cli::Codex, "chatgpt.com/codex/install"), (Cli::Antigravity, "antigravity.google/cli/install")] {
            let s = script(cli);
            assert!(s.contains(&format!("https://{host}.{}", if cfg!(windows) { "ps1" } else { "sh" })), "{s}");
        }
        #[cfg(not(windows))]
        assert!(script(Cli::Codex).contains("| sh") && script(Cli::Claude).contains("| bash"));
    }

    #[cfg(unix)]
    #[test]
    fn kill_tree_signals_unreaped_zombie_group_and_skips_reaped_child() {
        use std::os::unix::process::CommandExt;
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("orphan-mark");
        // child spawns a grandchild in its own process group and exits immediately (becomes zombie)
        let mut c = Command::new("/bin/sh");
        c.args(["-c", &format!("(sleep 1; touch '{}') &", mark.display())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let mut child = c.spawn().unwrap();
        // give the shell a moment to fork the grandchild and exit as a zombie
        std::thread::sleep(Duration::from_millis(150));
        assert!(is_unreaped_child(child.id()), "zombie child still owns its pid until reaped");
        kill_tree(&mut child);
        assert!(!is_unreaped_child(child.id()), "reaped child no longer owns its pid");
        std::thread::sleep(Duration::from_millis(1200));
        assert!(!mark.exists(), "grandchild of unreaped zombie must be terminated");

        // calling kill_tree again on an already-reaped child is a safe no-op
        kill_tree(&mut child);
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_bin_dirs_deduplicates_preserving_order() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(
            dedup_paths(vec![p("/a"), p("/b"), p("/a"), p("/c"), p("/b"), p("/d")]),
            vec![p("/a"), p("/b"), p("/c"), p("/d")]
        );
        let env = crate::discovery::Env { home: Some(p("/tmp/aiut-home")), ..Default::default() };
        let dirs = unix_bin_dirs(&env);
        let unique: std::collections::HashSet<&PathBuf> = dirs.iter().collect();
        assert_eq!(dirs.len(), unique.len(), "unix_bin_dirs must contain no duplicates: {dirs:?}");
    }

    #[test]
    fn oversized_lines_are_skipped_and_the_rest_is_read() {
        let mut data = vec![b'x'; MAX_LINE + 10];
        data.extend_from_slice(b"\n{\"a\":1}\nnot json\n{\"b\":2}");
        let rx = json_lines(std::io::Cursor::new(data));
        let got: Vec<Value> = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(5)).ok()).collect();
        assert_eq!(got, vec![serde_json::json!({"a": 1}), serde_json::json!({"b": 2})]);
    }
}
