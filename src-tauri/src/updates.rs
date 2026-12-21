//! The release location is fixed at build time in `config/updates.json`; without one nothing is
//! ever requested. A check downloads only `latest.json` and sends nothing about the user. An
//! installer runs only when the user asks and its signature matches the key in `tauri.conf.json`.

use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

pub const UPDATES_JSON: &str = include_str!("../../config/updates.json");

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct UpdatesFile {
    github_repo: String,
    endpoint: String,
    check_every_hours: u64,
}

fn file() -> UpdatesFile {
    serde_json::from_str(UPDATES_JSON).unwrap_or_default()
}

fn valid_repo(r: &str) -> bool {
    let mut parts = r.split('/');
    let ok = |s: Option<&str>| {
        s.is_some_and(|s| !s.chars().all(|c| c == '.') && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

pub fn endpoint() -> Option<String> {
    let f = file();
    let e = f.endpoint.trim();
    if e.starts_with("https://") {
        return Some(e.to_owned());
    }
    let repo = f.github_repo.trim();
    valid_repo(repo).then(|| format!("https://github.com/{repo}/releases/latest/download/latest.json"))
}

/// The price list on the repository's main branch, which installed apps follow between releases.
pub fn prices_url() -> Option<String> {
    let repo = file().github_repo;
    let repo = repo.trim();
    valid_repo(repo).then(|| format!("https://raw.githubusercontent.com/{repo}/main/config/pricing.json"))
}

fn interval() -> Duration {
    Duration::from_secs(3600 * file().check_every_hours.clamp(1, 168))
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Available {
    pub version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct UpdateStatus {
    pub current: String,
    /// This build names a release location.
    pub configured: bool,
    pub checking: bool,
    pub last_check_ms: Option<i64>,
    pub last_error: Option<String>,
    pub available: Option<Available>,
    pub installing: bool,
    pub downloaded: u64,
    pub total: Option<u64>,
}

pub fn status(app: &AppHandle) -> UpdateStatus {
    let mut s = app.state::<AppState>().updates.lock().unwrap_or_else(|e| e.into_inner()).clone();
    s.current = app.package_info().version.to_string();
    s.configured = endpoint().is_some();
    s
}

fn set(app: &AppHandle, f: impl FnOnce(&mut UpdateStatus)) {
    {
        let state = app.state::<AppState>();
        let mut s = state.updates.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut s);
    }
    let _ = app.emit("update-status", status(app));
    crate::tray::refresh_soon();
}

fn updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    let url = endpoint().ok_or("updates_not_configured")?;
    let url = url.parse().map_err(|e| format!("{e}"))?;
    app.updater_builder().endpoints(vec![url]).map_err(|e| e.to_string())?.timeout(Duration::from_secs(30)).build().map_err(|e| e.to_string())
}

pub async fn check(app: &AppHandle) -> Result<UpdateStatus, String> {
    let u = updater(app)?;
    set(app, |s| {
        s.checking = true;
        s.last_error = None;
    });
    let result = match u.check().await {
        // releases without a build for this platform (e.g. macOS for now) mean no update, not a failure
        Err(tauri_plugin_updater::Error::TargetNotFound(_) | tauri_plugin_updater::Error::TargetsNotFound(_)) => Ok(None),
        r => r,
    };
    let now = chrono::Utc::now().timestamp_millis();
    match result {
        Ok(found) => {
            let available = found.map(|u| Available { version: u.version.clone(), notes: u.body.clone(), date: u.date.map(|d| d.to_string()) });
            if let Some(a) = &available {
                log::info!("update available: v{}", a.version);
            }
            set(app, |s| {
                s.checking = false;
                s.last_check_ms = Some(now);
                s.available = available;
            });
            Ok(status(app))
        }
        Err(e) => {
            let msg = e.to_string();
            log::warn!("update check failed: {msg}");
            set(app, |s| {
                s.checking = false;
                s.last_check_ms = Some(now);
                s.last_error = Some(msg.clone());
            });
            Err(msg)
        }
    }
}

pub async fn install(app: &AppHandle) -> Result<(), String> {
    // one install at a time: the check below can take seconds while every update button still works
    let mut busy = false;
    set(app, |s| {
        busy = std::mem::replace(&mut s.installing, true);
        if !busy {
            s.downloaded = 0;
            s.total = None;
        }
    });
    if busy {
        return Ok(());
    }
    let r = install_claimed(app).await;
    if r.is_err() {
        set(app, |s| s.installing = false);
    }
    r
}

async fn install_claimed(app: &AppHandle) -> Result<(), String> {
    // where the app may not be replaced directly, the updater moves it with an AppleScript that
    // breaks on these characters in its path
    #[cfg(target_os = "macos")]
    if std::env::current_exe().is_ok_and(|e| e.to_string_lossy().contains(['\'', '"', '\\'])) {
        return Err("update_install_manual".into());
    }
    let u = updater(app)?;
    let update = u.check().await.map_err(|e| e.to_string())?.ok_or("no_update")?;
    set(app, |s| {
        s.installing = true;
        s.downloaded = 0;
        s.total = None;
        s.last_error = None;
    });
    let handle = app.clone();
    let mut last_emit = std::time::Instant::now();
    let data_dir = app.state::<AppState>().data_dir.clone();
    let result = update
        .download(
            move |chunk, total| {
                let state = handle.state::<AppState>();
                let mut s = state.updates.lock().unwrap_or_else(|e| e.into_inner());
                s.downloaded += chunk as u64;
                s.total = total;
                drop(s);
                if last_emit.elapsed() > Duration::from_millis(200) {
                    last_emit = std::time::Instant::now();
                    let _ = handle.emit("update-status", status(&handle));
                }
            },
            || log::info!("update downloaded and verified; starting the installer"),
        )
        .await
        .map_err(|e| e.to_string());
    // installing runs disk I/O and platform installers (AppleScript, MSI/NSIS, pkexec): off the async workers
    let result = match result {
        Ok(bytes) => {
            let update = update.clone();
            tauri::async_runtime::spawn_blocking(move || install_package(&update, &bytes, &data_dir))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r)
        }
        Err(e) => Err(e),
    };
    // on Windows a successful install exits the process before this point
    if let Err(msg) = result {
        log::warn!("update install failed: {msg}");
        set(app, |s| {
            s.installing = false;
            s.last_error = Some(msg.clone());
        });
        return Err(msg);
    }
    // macOS and Linux replace the app on disk but keep the old version running
    log::info!("update installed; restarting");
    let state = app.state::<AppState>();
    state.quitting.store(true, Ordering::SeqCst);
    state.worker.send(crate::worker::Msg::Shutdown);
    app.request_restart();
    Ok(())
}

/// Linux packages go through the distribution's own package tool, which also brings in new
/// dependencies. Without a working pkexec nothing else is tried: the updater plugin would ask
/// for the password in a plain dialog of its own.
#[cfg(target_os = "linux")]
fn install_package(update: &tauri_plugin_updater::Update, bytes: &[u8], data_dir: &std::path::Path) -> Result<(), String> {
    use tauri::utils::config::BundleType;
    let ext = match tauri::utils::platform::bundle_type() {
        Some(BundleType::Deb) => "deb",
        Some(BundleType::Rpm) => "rpm",
        _ => return update.install(bytes).map_err(|e| e.to_string()),
    };
    let dir = data_dir.join("update");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("ai-usage-tracker.{ext}"));
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let has = |tool: &str| ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].iter().any(|d| std::path::Path::new(d).join(tool).is_file());
    let sha: String = sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(bytes)).iter().map(|b| format!("{b:02x}")).collect();
    let args = root_install(ext, &file, &sha, &package_command(ext, has));
    log::info!("installing the update with pkexec {}", args.join(" "));
    let status = std::process::Command::new("pkexec").args(&args).status();
    let _ = std::fs::remove_dir_all(&dir);
    match status {
        Ok(s) if s.success() => Ok(()),
        // 126: the user dismissed the prompt; 127: not authorized or no polkit agent
        Ok(s) => {
            log::warn!("package install ended with {s}");
            Err("update_install_manual".into())
        }
        Err(e) => {
            log::warn!("pkexec could not start: {e}");
            Err("update_install_manual".into())
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn install_package(update: &tauri_plugin_updater::Update, bytes: &[u8], _data_dir: &std::path::Path) -> Result<(), String> {
    update.install(bytes).map_err(|e| e.to_string())
}

/// The package tool and its options; the package path is added last.
#[cfg(any(target_os = "linux", test))]
fn package_command(ext: &str, has: impl Fn(&str) -> bool) -> Vec<String> {
    let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
    match ext {
        "deb" if has("apt-get") => v(&["apt-get", "install", "-y", "--allow-downgrades"]),
        "deb" => v(&["dpkg", "-i"]),
        _ if has("dnf") => v(&["dnf", "install", "-y"]),
        // the packages are not GPG-signed; the updater already checked their own signature
        _ if has("zypper") => v(&["zypper", "--non-interactive", "install", "--allow-unsigned-rpm"]),
        _ => v(&["rpm", "-U"]),
    }
}

#[cfg(any(target_os = "linux", test))]
/// Run as root: copies the package into a root-owned folder and installs that copy only if it
/// still matches the bytes whose signature the updater checked. The downloaded file sits in a
/// folder the user's own programs can write to while the password prompt is open.
const ROOT_INSTALL: &str = r#"set -eu
src=$1; sum=$2; ext=$3; shift 3
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
pkg="$dir/ai-usage-tracker.$ext"
cp -- "$src" "$pkg"
if [ "$(sha256sum "$pkg" | cut -d ' ' -f 1)" != "$sum" ]; then
  echo "the update package changed after its signature check" >&2
  exit 3
fi
# opened only once verified: until then the copy may hold whatever the path pointed to
chmod 755 "$dir"
chmod 644 "$pkg"
"$@" "$pkg""#;

#[cfg(any(target_os = "linux", test))]
fn root_install(ext: &str, file: &std::path::Path, sha: &str, tool: &[String]) -> Vec<String> {
    ["/bin/sh", "-c", ROOT_INSTALL, "sh"].iter().map(|s| s.to_string()).chain([file.to_string_lossy().into_owned(), sha.to_owned(), ext.to_owned()]).chain(tool.iter().cloned()).collect()
}

/// How often a check waiting for the first setup looks again, so it runs soon after.
pub(crate) const UNTIL_ONBOARDED: Duration = Duration::from_secs(30);

/// Short retries after a failed background check (for instance when the network is not yet ready
/// at login), before falling back to the normal interval.
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(120), Duration::from_secs(600), Duration::from_secs(1800)];

pub(crate) fn next_delay(normal: Duration, failures: usize) -> Duration {
    if failures == 0 {
        normal
    } else {
        RETRY_DELAYS.get(failures - 1).copied().unwrap_or(normal).min(normal)
    }
}

pub fn start(app: AppHandle) {
    if endpoint().is_none() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let mut failures = 0usize;
        loop {
            let state = app.state::<AppState>();
            if state.quitting.load(Ordering::SeqCst) {
                return;
            }
            let (onboarded, on) = {
                let s = state.settings.read().unwrap();
                (s.onboarded, s.update_check)
            };
            // nothing goes out before the user finished the first setup, which says so
            if !onboarded {
                failures = 0;
                tokio::time::sleep(UNTIL_ONBOARDED).await;
                continue;
            }
            let busy = state.updates.lock().unwrap_or_else(|e| e.into_inner()).installing;
            if on && !busy {
                match check(&app).await {
                    Ok(_) => failures = 0,
                    Err(_) => failures = failures.saturating_add(1),
                }
            } else {
                failures = 0;
            }
            tokio::time::sleep(next_delay(interval(), failures)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn packages_are_installed_with_the_distributions_tool() {
        let only = |tools: &'static [&'static str]| move |t: &str| tools.contains(&t);
        assert_eq!(package_command("deb", only(&["apt-get", "dpkg"])), ["apt-get", "install", "-y", "--allow-downgrades"]);
        assert_eq!(package_command("deb", only(&["dpkg"])), ["dpkg", "-i"]);
        assert_eq!(package_command("rpm", only(&["dnf", "rpm"])), ["dnf", "install", "-y"]);
        assert!(package_command("rpm", only(&["zypper", "rpm"])).contains(&"--allow-unsigned-rpm".to_string()));
        assert_eq!(package_command("rpm", only(&["rpm"])), ["rpm", "-U"]);
        let f = Path::new("/home/u/.local/share/AIUsageTracker/update/ai-usage-tracker.deb");
        let args = root_install("deb", f, "ab12", &package_command("deb", only(&["dpkg"])));
        assert_eq!(args[..2], ["/bin/sh", "-c"]);
        assert_eq!(args[3..], ["sh", f.to_str().unwrap(), "ab12", "deb", "dpkg", "-i"]);
    }

    /// The root step installs a copy only when it still matches the signed bytes.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_package_changed_after_its_signature_check_is_not_installed() {
        use sha2::Digest;
        let dir = std::env::temp_dir().join(format!("aiut-root-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ai-usage-tracker.deb");
        let out = dir.join("installed");
        let signed = b"signed package";
        let sha: String = sha2::Sha256::digest(signed).iter().map(|b| format!("{b:02x}")).collect();
        // stands in for the package tool: records what it was given
        let tool: Vec<String> = ["sh", "-c", r#"cat "$1" > "$0""#].iter().map(|s| s.to_string()).chain([out.to_string_lossy().into_owned()]).collect();
        let run = |content: &[u8]| {
            std::fs::write(&file, content).unwrap();
            let _ = std::fs::remove_file(&out);
            let args = root_install("deb", &file, &sha, &tool);
            std::process::Command::new(&args[0]).args(&args[1..]).status().unwrap()
        };
        assert!(run(signed).success());
        assert_eq!(std::fs::read(&out).unwrap(), signed);
        let swapped = run(b"another package");
        assert_eq!(swapped.code(), Some(3));
        assert!(!out.exists(), "a swapped package must not reach the package tool");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Until the hash matches, the root copy may hold a file the path was pointed at, so nobody
    /// else may read it.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_root_copy_stays_private_until_it_is_verified() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("aiut-root-private-{}", std::process::id()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let file = dir.join("ai-usage-tracker.deb");
        std::fs::write(&file, b"package").unwrap();
        let seen = dir.join("seen");
        // runs in place of sha256sum and records the copy's folder mode at that moment
        let stub = bin.join("sha256sum");
        std::fs::write(&stub, format!("#!/bin/sh\nstat -c %a \"$(dirname \"$1\")\" > '{}'\n/usr/bin/sha256sum \"$@\"\n", seen.display())).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tool: Vec<String> = ["true".to_string()].into();
        let args = root_install("deb", &file, "0", &tool);
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let status = std::process::Command::new(&args[0]).args(&args[1..]).env("PATH", path).status().unwrap();
        assert_eq!(status.code(), Some(3));
        assert_eq!(std::fs::read_to_string(&seen).unwrap().trim(), "700");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_plain_owner_and_name_make_a_github_location() {
        assert!(valid_repo("someone/ai-usage-tracker"));
        assert!(valid_repo("a.b/c_d"));
        assert!(!valid_repo("someone"));
        assert!(!valid_repo("someone/x/y"));
        assert!(!valid_repo("some one/x"));
        assert!(!valid_repo("../x"));
        assert!(!valid_repo(""));
    }

    #[test]
    fn the_shipped_file_parses() {
        let f: UpdatesFile = serde_json::from_str(UPDATES_JSON).unwrap();
        assert!(f.check_every_hours >= 1);
    }

    #[test]
    fn failed_background_checks_retry_with_short_backoff_before_the_normal_interval() {
        let normal = Duration::from_secs(6 * 3600);
        assert_eq!(next_delay(normal, 0), normal);
        assert_eq!(next_delay(normal, 1), Duration::from_secs(120));
        assert_eq!(next_delay(normal, 2), Duration::from_secs(600));
        assert_eq!(next_delay(normal, 3), Duration::from_secs(1800));
        assert_eq!(next_delay(normal, 4), normal);
        assert_eq!(next_delay(Duration::from_secs(60), 1), Duration::from_secs(60));
    }
}
