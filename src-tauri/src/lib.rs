mod alerts;
mod caches;
mod cli;
#[cfg(target_os = "macos")]
pub mod macos_alloc;
mod opener;
mod refresh;
mod resume;
mod handoff;
mod capture;
mod commands;
mod fonts;
mod hotkey;
#[cfg(target_os = "linux")]
mod gnome_shortcut;
#[cfg(target_os = "linux")]
mod kde_shortcut;
#[cfg(target_os = "linux")]
mod portal_shortcut;
mod panel;
mod pdf;
mod settings;
mod state;
mod tray;
mod tray_text;
mod prices;
mod updates;
mod windows;
mod worker;

use settings::Settings;
use state::{load_price_book, AppState, ReadCache, ScanStatus};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use tauri::{Manager, RunEvent};
use tauri_plugin_log::{RotationStrategy, Target, TargetKind};
use tracker_core::store::Store;

/// Shows or hides the widget of the running app; the desktop shortcut on GNOME runs this.
pub(crate) const TOGGLE_WIDGET: &str = "--toggle-widget";

/// The file the app was started from, for commands that other programs run later.
pub(crate) fn app_path() -> Result<std::path::PathBuf, String> {
    // an AppImage runs from a temporary mount; the file it was started from stays put
    #[cfg(target_os = "linux")]
    if let Some(p) = appimage() {
        return Ok(p);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    if temporary_location(&exe) {
        return Err("app_not_installed".into());
    }
    Ok(exe)
}

/// The AppImage this copy runs from. A program started from another AppImage (an IDE's terminal)
/// inherits its `APPIMAGE` and `APPDIR`, so they count only while this program runs inside `APPDIR`.
#[cfg(target_os = "linux")]
pub(crate) fn appimage() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // the mount sits in TMPDIR, which may be reached through a link; the exe's path never is
    let appdir = std::env::var_os("APPDIR").map(std::path::PathBuf::from).map(|d| std::fs::canonicalize(&d).unwrap_or(d));
    own_appimage(&exe, std::env::var_os("APPIMAGE").map(std::path::PathBuf::from), appdir).filter(|p| p.is_file())
}

#[cfg(any(target_os = "linux", test))]
fn own_appimage(exe: &std::path::Path, appimage: Option<std::path::PathBuf>, appdir: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    let appdir = appdir.filter(|d| d.has_root() && d.parent().is_some())?;
    appimage.filter(|p| p.has_root() && exe.starts_with(&appdir))
}

/// A copy opened from the disk image or moved aside by App Translocation disappears later.
#[cfg(target_os = "macos")]
pub(crate) fn temporary_location(exe: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    if exe.to_string_lossy().contains("/AppTranslocation/") {
        return true;
    }
    let Ok(path) = std::ffi::CString::new(exe.as_os_str().as_bytes()) else { return false };
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is NUL-terminated and `fs` is a valid out-parameter
    unsafe { libc::statfs(path.as_ptr(), &mut fs) == 0 && fs.f_flags & libc::MNT_RDONLY as u32 != 0 }
}

/// Start at login, the status line and updates need the app where it stays.
#[cfg(target_os = "macos")]
fn warn_if_temporary(app: &tauri::AppHandle, s: &Settings) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    if !std::env::current_exe().is_ok_and(|e| temporary_location(&e)) {
        return;
    }
    let (title, text) = if tray::turkish(s) {
        ("Uygulamayı taşıyın", "AI Usage Tracker şu an disk görüntüsünden ya da geçici bir konumdan çalışıyor. Girişte başlatma, Claude Code durum satırı ve güncellemeler için uygulamayı Uygulamalar klasörüne taşıyıp oradan açın.")
    } else {
        ("Move the app", "AI Usage Tracker is running from the disk image or a temporary location. Move it to the Applications folder and open it from there so start at login, the Claude Code status line and updates work.")
    };
    let app = app.clone();
    std::thread::spawn(move || {
        // once the window is up: an alert without one opens off screen
        std::thread::sleep(std::time::Duration::from_secs(2));
        let Some(w) = app.get_webview_window(windows::MAIN) else { return };
        app.dialog().message(text).title(title).kind(MessageDialogKind::Warning).parent(&w).show(|_| {});
    });
}

/// Runs before the GUI so these modes never start it or hit the single-instance check.
pub fn cli_mode() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if cli::wants_cli(&args) {
        return Some(cli::cli_main());
    }
    if args.iter().any(|a| a == "--statusline") {
        return Some(capture::statusline_main());
    }
    if args.iter().any(|a| a == "--cache-hook") {
        return Some(capture::cache_hook_main());
    }
    if args.iter().any(|a| a == "--limit-hook") {
        return Some(capture::limit_hook_main());
    }
    if args.iter().any(|a| a == "--handoff-hook") {
        return Some(capture::handoff_hook_main());
    }
    if args.iter().any(|a| a == "--codex-handoff-hook") {
        return Some(capture::codex_handoff_hook_main());
    }
    if args.iter().any(|a| a == "--revert-capture") {
        return Some(capture::revert_all_main());
    }
    if relaunched_outside_package() {
        return Some(0);
    }
    None
}

/// A start from inside an MSIX app (e.g. the Claude desktop app) can inherit its file-system
/// virtualization, so %LOCALAPPDATA% writes land in a private copy. Relaunch via Explorer instead.
#[cfg(windows)]
fn relaunched_outside_package() -> bool {
    let Some(data_dir) = tracker_core::store::default_data_dir() else { return false };
    if !writes_are_redirected(&data_dir) {
        return false;
    }
    // never loop: a relaunch that is still redirected carries on where it is
    let marker = data_dir.join(".relaunched");
    let recent = std::fs::metadata(&marker)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < std::time::Duration::from_secs(30));
    if recent {
        log_early("still redirected after a relaunch; continuing in place");
        return false;
    }
    let _ = std::fs::write(&marker, b"");
    // Explorer starts the exe without arguments, so the flags wait in a file for the new copy
    let flags: Vec<String> = std::env::args().filter(|a| a == "--autostart" || a == TOGGLE_WIDGET).collect();
    let _ = std::fs::write(data_dir.join(RELAUNCH_FLAGS), flags.join("\n"));
    let Ok(exe) = std::env::current_exe() else { return false };
    std::process::Command::new(system_exe("explorer.exe")).arg(exe).spawn().is_ok()
}

#[cfg(any(windows, test))]
const RELAUNCH_FLAGS: &str = ".relaunch-flags";

#[cfg(any(windows, test))]
fn read_relaunch_flags(dirs: &[std::path::PathBuf], max_age: std::time::Duration) -> Vec<String> {
    let mut best: Option<(std::time::Duration, String)> = None;
    for dir in dirs {
        let file = dir.join(RELAUNCH_FLAGS);
        let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let text = std::fs::read_to_string(&file).ok();
        let _ = std::fs::remove_file(&file);
        if let (Some(age), Some(text)) = (age, text)
            && age < max_age
            && best.as_ref().is_none_or(|(cur, _)| age < *cur)
        {
            best = Some((age, text));
        }
    }
    best.map(|(_, text)| text.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()).unwrap_or_default()
}

/// The flags of a start that relaunched itself through Explorer moments ago; read once.
#[cfg(windows)]
fn relaunch_flags(data_dir: &std::path::Path) -> Vec<String> {
    let dirs: Vec<std::path::PathBuf> = std::iter::once(data_dir.to_owned()).chain(crate::capture::package_data_dirs(data_dir)).collect();
    read_relaunch_flags(&dirs, std::time::Duration::from_secs(30))
}

#[cfg(not(windows))]
fn relaunch_flags(_data_dir: &std::path::Path) -> Vec<String> {
    Vec::new()
}

/// Shows a folder, or opens a file in its default app.
pub(crate) fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    // Explorer reads commas in its argument as switches, so a file goes to its app directly
    #[cfg(windows)]
    if path.is_file() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
        let (verb, file) = (wide("open".as_ref()), wide(path.as_os_str()));
        // SAFETY: both strings are NUL-terminated and outlive the call
        let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
        // values above 32 mean success
        return if r as usize > 32 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
    }
    #[cfg(windows)]
    let mut c = std::process::Command::new(system_exe("explorer.exe"));
    #[cfg(target_os = "macos")]
    let mut c = std::process::Command::new("/usr/bin/open");
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut c = std::process::Command::new("xdg-open");
    #[cfg(target_os = "linux")]
    desktop_env(&mut c);
    spawn_reaped(c.arg(path)).map(|_| ())
}

pub(crate) fn open_link(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut c = {
        let mut c = std::process::Command::new(system_exe(r"System32\rundll32.exe"));
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(target_os = "macos")]
    let mut c = std::process::Command::new("/usr/bin/open");
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut c = std::process::Command::new("xdg-open");
    #[cfg(target_os = "linux")]
    desktop_env(&mut c);
    spawn_reaped(c.arg(url)).map(|_| ())
}

/// Starts a program the app does not wait for, and collects its exit in the background so a
/// finished one leaves no zombie process behind on macOS and Linux.
pub(crate) fn spawn_reaped(c: &mut std::process::Command) -> std::io::Result<u32> {
    let mut child = c.spawn()?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}

/// By full path, so PATH and the current folder play no part in which file runs.
pub(crate) fn system_exe(relative: &str) -> std::path::PathBuf {
    std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join(relative)
}

#[cfg(windows)]
fn writes_are_redirected(data_dir: &std::path::Path) -> bool {
    let (Some(folder), Some(local)) = (data_dir.file_name(), data_dir.parent()) else { return false };
    if std::fs::create_dir_all(data_dir).is_err() {
        return false;
    }
    let name = format!(".where-{}", std::process::id());
    let probe = data_dir.join(&name);
    if std::fs::write(&probe, b"").is_err() {
        return false;
    }
    let found = std::fs::read_dir(local.join("Packages"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().join("LocalCache").join("Local").join(folder).join(&name).exists());
    let _ = std::fs::remove_file(&probe);
    found
}

#[cfg(windows)]
fn log_early(msg: &str) {
    eprintln!("ai-usage-tracker: {msg}");
}

#[cfg(not(windows))]
fn relaunched_outside_package() -> bool {
    false
}

/// Wayland lets no app place its windows, keep one on top or grab a key for itself, so under a
/// Wayland session the app runs through XWayland, which allows all three. GTK falls back to
/// Wayland when XWayland cannot be reached, and `GDK_BACKEND` overrides the choice.
#[cfg(target_os = "linux")]
fn prefer_xwayland() {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if set("WAYLAND_DISPLAY") && set("DISPLAY") && !set("GDK_BACKEND") {
        // SAFETY: runs first in `run`, before any other thread exists
        unsafe { std::env::set_var("GDK_BACKEND", "x11,wayland") };
        CHOSE_GDK_BACKEND.store(true, Ordering::Relaxed);
    }
}

#[cfg(target_os = "linux")]
static CHOSE_GDK_BACKEND: AtomicBool = AtomicBool::new(false);

/// Programs started for the user (file manager, browser, PDF viewer, gsettings) get the desktop's
/// own setup back: not the app's XWayland choice, nor the GTK modules an AppImage brings along.
#[cfg(target_os = "linux")]
pub(crate) fn desktop_env(c: &mut std::process::Command) -> &mut std::process::Command {
    if CHOSE_GDK_BACKEND.load(Ordering::Relaxed) {
        c.env_remove("GDK_BACKEND");
    }
    let Some(appdir) = std::env::var_os("APPDIR").filter(|d| !d.is_empty() && std::env::var_os("APPIMAGE").is_some()) else { return c };
    let inside = |v: &std::ffi::OsStr| std::env::split_paths(v).any(|p| p.starts_with(&appdir));
    for k in ["GTK_PATH", "GTK_DATA_PREFIX", "GTK_EXE_PREFIX", "GTK_IM_MODULE_FILE", "GIO_MODULE_DIR", "GDK_PIXBUF_MODULE_FILE", "GSETTINGS_SCHEMA_DIR"] {
        if std::env::var_os(k).is_some_and(|v| inside(&v)) {
            c.env_remove(k);
        }
    }
    if let Some(dirs) = std::env::var_os("XDG_DATA_DIRS") {
        let kept: Vec<_> = std::env::split_paths(&dirs).filter(|p| !p.starts_with(&appdir)).collect();
        match std::env::join_paths(kept) {
            Ok(v) if !v.is_empty() => c.env("XDG_DATA_DIRS", v),
            _ => c.env_remove("XDG_DATA_DIRS"),
        };
    }
    c
}

/// The single-instance plugin panics on a session bus address it cannot parse; without one it
/// starts anyway and the instance lock below keeps a second copy out.
#[cfg(target_os = "linux")]
fn drop_unusable_session_bus() {
    use std::str::FromStr;
    const KEY: &str = "DBUS_SESSION_BUS_ADDRESS";
    if std::env::var(KEY).is_ok_and(|a| zbus::Address::from_str(&a).is_err()) || std::env::var_os(KEY).is_some_and(|a| a.to_str().is_none()) {
        // SAFETY: runs first in `run`, before any other thread exists
        unsafe { std::env::remove_var(KEY) };
    }
}

/// Kept for the life of the process. A restart after an update starts the new copy just before
/// the old one exits, so it waits a moment for the lock.
#[cfg(target_os = "linux")]
fn instance_lock(data_dir: &std::path::Path) -> bool {
    let Ok(file) = std::fs::File::options().create(true).truncate(false).write(true).open(data_dir.join("instance.lock")) else { return true };
    for _ in 0..20 {
        match file.try_lock() {
            Ok(()) => {
                std::mem::forget(file);
                return true;
            }
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(250)),
            Err(_) => return true,
        }
    }
    false
}

/// A damaged database, a full disk or a lock held past the busy timeout would otherwise end the
/// app without a word. It quits once the message is closed and leaves the file as it is.
fn database_failed(app: &tauri::AppHandle, data_dir: &std::path::Path, error: &tracker_core::rusqlite::Error) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    log::error!("cannot open the database: {error}");
    let folder = data_dir.display();
    let tr = windows::system_is_turkish();
    // moving the file away would start an empty archive, and only a newer build can read this one
    let (title, text) = if tracker_core::store::is_newer_archive(error) {
        if tr {
            ("Daha yeni bir sürüm gerekiyor", format!("Verileriniz AI Usage Tracker'ın daha yeni bir sürümüyle kaydedilmiş. Bu sürüm onları açamaz.\n\nEn son sürümü github.com/efekoca/ai-usage-tracker/releases adresinden yükleyin. Verileriniz bu klasörde olduğu gibi duruyor:\n{folder}"))
        } else {
            ("A newer version is needed", format!("Your data was saved by a newer version of AI Usage Tracker, and this version cannot open it.\n\nInstall the latest version from github.com/efekoca/ai-usage-tracker/releases. Your data is kept as it is in this folder:\n{folder}"))
        }
    } else if tr {
        (
            "Veritabanı açılamadı",
            format!("AI Usage Tracker veritabanını açamadı:\n\n{error}\n\nVeritabanı bu klasördeki tracker.db dosyası:\n{folder}\n\nDiskte yer açın ya da dosyayı kullanan başka bir programı kapatın, sonra uygulamayı yeniden başlatın. Dosya bozulduysa klasörün dışına taşıyın: uygulama boş bir arşivle başlar, taşıdığınız dosya olduğu gibi kalır."),
        )
    } else {
        (
            "Cannot open the database",
            format!("AI Usage Tracker could not open its database:\n\n{error}\n\nThe database is tracker.db in this folder:\n{folder}\n\nFree up disk space or close any other program using the file, then start the app again. If the file is damaged, move it out of the folder: the app starts with an empty archive and the file you moved stays as it is."),
        )
    };
    let handle = app.clone();
    app.dialog().message(text).title(title).kind(MessageDialogKind::Error).show(move |_| handle.exit(1));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "linux")]
    prefer_xwayland();
    #[cfg(target_os = "linux")]
    drop_unusable_session_bus();
    // a desktop shortcut that starts the app with --toggle-widget brings up just the widget
    let data_dir = tracker_core::store::default_data_dir().unwrap_or_else(|| std::env::temp_dir().join("AIUsageTracker"));
    // read once: the relaunch flags are taken out of their file as they are read
    let flags: Vec<String> = std::env::args().chain(relaunch_flags(&data_dir)).collect();
    let started_hidden = flags.iter().any(|a| a == "--autostart" || a == TOGGLE_WIDGET);
    let toggled = flags.iter().any(|a| a == TOGGLE_WIDGET);
    let _ = std::fs::create_dir_all(&data_dir);
    // the database and the settings backups are the user's alone
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&data_dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));

    let app = tauri::Builder::default()
        // must be registered first: a second launch just focuses the running instance
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // the database could not be opened, and only its error shows
            if app.try_state::<AppState>().is_none() {
                return;
            }
            if args.iter().any(|a| a == TOGGLE_WIDGET) {
                windows::handle_menu(app, "tray:widget");
            } else {
                windows::show_main(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_log::Builder::new()
                .clear_targets()
                .target(Target::new(TargetKind::Folder { path: data_dir.join("logs"), file_name: Some("tracker".into()) }))
                .target(Target::new(TargetKind::Stdout))
                .max_file_size(1_000_000)
                .rotation_strategy(RotationStrategy::KeepOne)
                .level(log::LevelFilter::Info)
                .build(),
        )
        .setup(move |app| {
            // the plugin above cannot tell a second copy apart without a session bus
            #[cfg(target_os = "linux")]
            if !instance_lock(&data_dir) {
                log::info!("already running; exiting");
                app.handle().cleanup_before_exit();
                std::process::exit(0);
            }
            let db_path = data_dir.join("tracker.db");
            let store = match Store::open(&db_path) {
                Ok(store) => store,
                Err(e) => {
                    database_failed(app.handle(), &data_dir, &e);
                    return Ok(());
                }
            };
            let settings = Settings::load(&store);
            let (book, origin) = load_price_book(&data_dir);
            let (worker, rx) = worker::channel_pair();
            app.manage(AppState {
                data_dir: data_dir.clone(),
                db_path: db_path.clone(),
                store: Mutex::new(store),
                book: RwLock::new(book),
                pricing_origin: RwLock::new(origin),
                price_gen: AtomicU64::new(0),
                prices: Mutex::new(prices::PriceStatus::default()),
                read_cache: Mutex::new(ReadCache::default()),
                settings: RwLock::new(settings.clone()),
                status: Mutex::new(ScanStatus::default()),
                worker,
                capture: capture::CaptureRuntime::new(),
                quitting: AtomicBool::new(false),
                writers: RwLock::new(()),
                started_hidden,
                report_ready: Mutex::new(None),
                last_report: Mutex::new(None),
                last_image: Mutex::new(None),
                updates: Mutex::new(updates::UpdateStatus::default()),
                hotkey_error: Mutex::new(None),
            });
            worker::start(app.handle().clone(), db_path, rx);
            tray::build(app.handle())?;
            tray::start(app.handle().clone());
            #[cfg(any(target_os = "macos", windows))]
            alerts::init(app.handle());
            // a combination another program owns is reported in settings, not fatal
            #[cfg(not(target_os = "linux"))]
            let _ = hotkey::apply(app.handle(), &settings.widget.hotkey, false);
            // the desktop's shortcut services answer over D-Bus, which must not hold up the start
            #[cfg(target_os = "linux")]
            {
                let (app, keys) = (app.handle().clone(), settings.widget.hotkey.clone());
                std::thread::spawn(move || {
                    let _ = hotkey::apply(&app, &keys, false);
                });
            }
            if !started_hidden || !settings.onboarded {
                windows::show_main(app.handle());
            }
            // after the main window is asked for, so its icon is not taken away and put back
            #[cfg(target_os = "macos")]
            windows::sync_dock(app.handle());
            windows::apply_widget_settings(app.handle(), &settings);
            // the press that started the app finds the widget off: like a press while it runs, it turns it on
            if toggled && settings.onboarded && !settings.widget.visible {
                windows::handle_menu(app.handle(), "tray:widget");
            }
            if settings.autostart {
                // rewrites an entry made by an older version (unquoted path) and follows a moved exe
                let _ = windows::apply_autostart(true, false);
            }
            windows::start_fullscreen_watch(app.handle().clone());
            capture::start(app.handle());
            pdf::start_weekly(app.handle().clone());
            updates::start(app.handle().clone());
            prices::start(app.handle().clone());
            #[cfg(target_os = "macos")]
            warn_if_temporary(app.handle(), &settings);
            log::info!("started v{}", app.package_info().version);
            Ok(())
        })
        .on_menu_event(|app, e| windows::handle_menu(app, e.id().as_ref()))
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::get_settings,
            commands::save_settings,
            commands::detect_sources,
            commands::scan_status,
            commands::rescan,
            commands::parser_warnings,
            commands::get_report,
            commands::get_limits,
            commands::account_routes,
            commands::get_widget_data,
            caches::live_caches,
            caches::drop_cache,
            caches::dropped_caches,
            caches::restore_cache,
            caches::cache_project_choices,
            refresh::refresh_cache,
            refresh::set_cache_auto,
            refresh::cache_refresh_info,
            refresh::set_cache_refresh,
            resume::limit_resume_info,
            resume::set_limit_resume,
            resume::cancel_limit_resume,
            handoff::handoff_info,
            handoff::set_limit_handoff,
            handoff::set_codex_handoff,
            handoff::open_handoff_note,
            handoff::continue_handoff,
            opener::window_opener_info,
            opener::open_window_now,
            windows::pending_view,
            commands::list_projects,
            commands::list_projects_for_settings,
            commands::set_project_hidden,
            commands::list_models,
            commands::get_pricing,
            commands::catalog_prices,
            commands::save_pricing,
            commands::reset_pricing,
            commands::check_prices,
            commands::get_plans,
            commands::export_data,
            commands::backup_database,
            commands::import_database,
            commands::wipe_all_data,
            commands::open_data_folder,
            commands::cli_command,
            commands::open_url,
            commands::open_main,
            commands::set_widget_visible,
            commands::widget_menu,
            commands::tray_preview,
            panel::panel_data,
            panel::panel_action,
            commands::place_widget,
            commands::list_fonts,
            commands::get_sessions,
            commands::compare_models,
            commands::context_stats,
            commands::get_time_series,
            commands::starting_loads,
            commands::turn_costs,
            commands::experiments,
            commands::plan_value,
            commands::save_image,
            commands::save_images,
            commands::copy_image,
            commands::earlier_totals,
            commands::open_last_image,
            commands::export_report,
            commands::report_ready,
            commands::open_last_report,
            commands::quit_app,
            commands::capture_status,
            commands::set_capture,
            commands::set_read_interval,
            commands::install_cli,
            commands::get_branches,
            commands::get_agents_tools,
            commands::get_subagent_cache,
            commands::get_cache_misses,
            commands::get_tips,
            commands::get_limit_history,
            commands::early_restart,
            commands::get_accounts,
            commands::get_day_detail,
            commands::hotkey_status,
            commands::set_hotkey,
            commands::update_status,
            commands::check_update,
            commands::test_notification,
            commands::get_month_spend,
            commands::get_project_details,
            commands::get_session_timeline,
            commands::install_update,
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            log::error!("cannot start: {e}");
            eprintln!("ai-usage-tracker: cannot start: {e}");
            std::process::exit(1);
        }
    };

    app.run(|app, event| match event {
        RunEvent::ExitRequested { api, code, .. } => {
            // closing the last window keeps the app in the tray; only an explicit quit exits
            let quitting = app.try_state::<AppState>().is_some_and(|s| s.quitting.load(Ordering::SeqCst));
            if code.is_none() && !quitting {
                api.prevent_exit();
            }
        }
        // opening the app again (Dock, Finder, Spotlight) brings back the main window, also while only the widget is open
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } if app.try_state::<AppState>().is_some() => windows::show_main(app),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    #[test]
    fn only_the_appimage_this_copy_runs_from_counts() {
        let own = |exe: &str, appimage: Option<&str>, appdir: Option<&str>| super::own_appimage(Path::new(exe), appimage.map(PathBuf::from), appdir.map(PathBuf::from));
        let mounted = "/tmp/.mount_AIUsagXy12/usr/bin/ai-usage-tracker";
        assert_eq!(own(mounted, Some("/home/u/Apps/AI Usage Tracker.AppImage"), Some("/tmp/.mount_AIUsagXy12")), Some(PathBuf::from("/home/u/Apps/AI Usage Tracker.AppImage")));
        // a package started from an AppImage IDE's terminal
        assert_eq!(own("/usr/bin/ai-usage-tracker", Some("/home/u/Apps/Cursor.AppImage"), Some("/tmp/.mount_CursorAb34")), None);
        // a mount whose name merely starts the same
        assert_eq!(own("/tmp/.mount_AIUsagXy12x/usr/bin/ai-usage-tracker", Some("/home/u/a.AppImage"), Some("/tmp/.mount_AIUsagXy12")), None);
        assert_eq!(own(mounted, Some("/home/u/a.AppImage"), None), None);
        assert_eq!(own(mounted, None, Some("/tmp/.mount_AIUsagXy12")), None);
        assert_eq!(own(mounted, Some("/home/u/a.AppImage"), Some("/")), None);
        assert_eq!(own(mounted, Some("a.AppImage"), Some("/tmp/.mount_AIUsagXy12")), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn disk_images_and_translocated_copies_are_temporary() {
        use super::temporary_location;
        assert!(temporary_location(Path::new("/private/var/folders/x/T/AppTranslocation/ABC/d/AI Usage Tracker.app/Contents/MacOS/ai-usage-tracker")));
        // the sealed system volume is mounted read-only, like a disk image
        assert!(temporary_location(Path::new("/System/Applications/Calculator.app/Contents/MacOS/Calculator")));
        assert!(!temporary_location(&std::env::temp_dir()));
    }

    #[test]
    fn relaunch_flags_reads_from_package_dirs_and_clears_all_copies() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let pkg = dir.path().join("pkg");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join(super::RELAUNCH_FLAGS), "--autostart\n--toggle-widget\n").unwrap();
        let got = super::read_relaunch_flags(&[real.clone(), pkg.clone()], std::time::Duration::from_secs(30));
        assert_eq!(got, vec!["--autostart", "--toggle-widget"]);
        assert!(!pkg.join(super::RELAUNCH_FLAGS).exists(), "consumed once");
        assert!(super::read_relaunch_flags(&[real, pkg], std::time::Duration::from_secs(30)).is_empty());
    }
}
