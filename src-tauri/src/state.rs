use crate::capture::CaptureRuntime;
use crate::settings::Settings;
use crate::worker::Worker;
use serde::Serialize;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard};
use tracker_core::pricing::PriceBook;
use tracker_core::store::Store;

/// Key for caching [`crate::tray::usage`] results across tray ticks, panel refreshes and previews.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageCacheKey {
    pub change_token: (i64, u64),
    pub price_gen: u64,
    pub minute_bucket: i64,
    pub starts: [i64; 3],
    pub providers_mask: u8,
    pub opencode: bool,
}

/// Cached output of [`crate::tray::usage`]: overall `[today, 7d, 30d]` and optional OpenCode breakdown.
pub type CachedTrayUsage = ([crate::tray_text::Usage; 3], Option<[crate::tray_text::Usage; 3]>);

/// Short-lived caches of hot read-only SQLite queries, invalidated automatically whenever the
/// database changes (`Store::change_token`), prices change (`price_gen`), or the period rolls over.
#[derive(Default)]
pub struct ReadCache {
    pub known_accounts: Option<((i64, u64), Vec<crate::commands::KnownAccount>)>,
    pub tray_usage: Option<(UsageCacheKey, CachedTrayUsage)>,
}

thread_local! {
    /// Tracks `AppState::writers` locks already read-locked by the current thread so nested
    /// callers (e.g. `tray::update` -> `caches::title` / `refresh::annotate`) never self-deadlock
    /// on a writer-preferring `RwLock` when `wipe_all` is waiting for the exclusive lock.
    static HELD_WRITERS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

pub struct WriterReadGuard<'a> {
    _guard: Option<RwLockReadGuard<'a, ()>>,
    ptr: Option<usize>,
}

impl Drop for WriterReadGuard<'_> {
    fn drop(&mut self) {
        if let Some(ptr) = self.ptr {
            HELD_WRITERS.with(|held| {
                let mut held = held.borrow_mut();
                if let Some(pos) = held.iter().rposition(|&p| p == ptr) {
                    held.swap_remove(pos);
                }
            });
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanStatus {
    pub running: bool,
    pub done: usize,
    pub total: usize,
    pub last_scan_ms: Option<i64>,
    pub last_new_events: i64,
    pub files_seen: usize,
    pub warnings: usize,
    pub errors: usize,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    /// Connection used by UI commands (the worker has its own).
    pub store: Mutex<Store>,
    pub book: RwLock<PriceBook>,
    /// "bundled", "updated" (a newer list from the repository) or "user"
    pub pricing_origin: RwLock<String>,
    /// Bumped whenever `book` is replaced so cached cost aggregates invalidate immediately.
    pub price_gen: AtomicU64,
    pub prices: Mutex<crate::prices::PriceStatus>,
    pub read_cache: Mutex<ReadCache>,
    pub settings: RwLock<Settings>,
    pub status: Mutex<ScanStatus>,
    pub worker: Worker,
    pub capture: CaptureRuntime,
    /// Exclusive for "delete all data", so nothing read before a wipe is written after it.
    pub writers: RwLock<()>,
    pub quitting: AtomicBool,
    pub started_hidden: bool,
    pub report_ready: Mutex<Option<std::sync::mpsc::Sender<bool>>>,
    pub last_report: Mutex<Option<PathBuf>>,
    pub last_image: Mutex<Option<PathBuf>>,
    pub updates: Mutex<crate::updates::UpdateStatus>,
    pub hotkey_error: Mutex<Option<String>>,
}

impl AppState {
    pub fn user_pricing_path(&self) -> PathBuf {
        self.data_dir.join("pricing.json")
    }

    /// An open transaction rolls back on drop, so a poisoned lock still holds a consistent SQLite.
    pub fn db(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Acquires a shared writer guard for this thread, re-entering without re-locking
    /// `self.writers` when the current thread already holds it.
    pub fn writer_read(&self) -> WriterReadGuard<'_> {
        read_writers(&self.writers)
    }

    pub fn bump_price_gen(&self) {
        self.price_gen.fetch_add(1, Ordering::AcqRel);
    }

    pub fn clear_read_cache(&self) {
        let mut cache = self.read_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.known_accounts = None;
        cache.tray_usage = None;
    }

    /// Holds the store for the whole read-change-save, so concurrent updates cannot undo each other.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let store = self.db();
        let mut s = self.settings.read().unwrap().clone();
        f(&mut s);
        s.save(&store)?;
        *self.settings.write().unwrap() = s.clone();
        crate::capture::write_statusline_options(&self.data_dir, &s);
        Ok(s)
    }
}

/// The newest shared price list the app has fetched (see `prices.rs`).
pub const FETCHED_PRICING: &str = "pricing-latest.json";

/// The list the user's prices sit on: the bundled one, or a newer one fetched since.
pub fn price_base(data_dir: &std::path::Path) -> tracker_core::pricing::PricingFile {
    tracker_core::pricing::base(std::fs::read_to_string(data_dir.join(FETCHED_PRICING)).ok().as_deref())
}

pub fn load_price_book(data_dir: &std::path::Path) -> (PriceBook, String) {
    let base = price_base(data_dir);
    if let Ok(s) = std::fs::read_to_string(data_dir.join("pricing.json")) {
        match PriceBook::from_user_json(&s, &base) {
            Ok(b) => return (b.with_catalog(opencode_catalog()), "user".into()),
            Err(e) => log::warn!("user pricing.json ignored: {e}"),
        }
    }
    let origin = if base.updated_at == tracker_core::pricing::bundled().updated_at { "bundled" } else { "updated" };
    (PriceBook::from_file(base).expect("checked price list").with_catalog(opencode_catalog()), origin.into())
}

/// OpenCode keeps its model catalog in `$XDG_CACHE_HOME/opencode`, else `~/.cache/opencode`, on
/// every system; an app started from the Dock may not see the shell's variable.
pub fn opencode_catalog() -> std::collections::HashMap<String, tracker_core::pricing::ModelPrice> {
    let mut dirs = Vec::new();
    if let Some(x) = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        dirs.push(x);
    }
    if let Some(h) = tracker_core::discovery::Env::from_system().home {
        dirs.push(h.join(".cache"));
    }
    dirs.iter()
        .find_map(|d| std::fs::read_to_string(d.join("opencode").join("models.json")).ok())
        .map(|s| tracker_core::pricing::catalog_prices(&s))
        .unwrap_or_default()
}

pub(crate) fn read_writers(lock: &RwLock<()>) -> WriterReadGuard<'_> {
    let ptr = std::ptr::from_ref(lock) as usize;
    if HELD_WRITERS.with(|held| held.borrow().contains(&ptr)) {
        return WriterReadGuard { _guard: None, ptr: None };
    }
    let guard = lock.read().unwrap_or_else(|e| e.into_inner());
    HELD_WRITERS.with(|held| held.borrow_mut().push(ptr));
    WriterReadGuard { _guard: Some(guard), ptr: Some(ptr) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[test]
    fn nested_writer_read_does_not_deadlock_while_a_writer_waits() {
        let lock = Arc::new(RwLock::new(()));
        let outer = read_writers(&lock);
        let writer_started = Arc::new(AtomicBool::new(false));
        let writer_acquired = Arc::new(AtomicBool::new(false));
        let (l, s, a) = (lock.clone(), writer_started.clone(), writer_acquired.clone());
        let handle = std::thread::spawn(move || {
            s.store(true, Ordering::SeqCst);
            let _w = l.write().unwrap_or_else(|e| e.into_inner());
            a.store(true, Ordering::SeqCst);
        });
        while !writer_started.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(20));
        assert!(!writer_acquired.load(Ordering::SeqCst), "writer waits for outer reader");
        // nested read on the same thread must not block behind the waiting writer
        let inner = read_writers(&lock);
        drop(inner);
        assert!(!writer_acquired.load(Ordering::SeqCst), "dropping inner keeps outer held");
        drop(outer);
        handle.join().unwrap();
        assert!(writer_acquired.load(Ordering::SeqCst));
    }
}
