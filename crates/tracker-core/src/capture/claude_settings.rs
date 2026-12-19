//! Opt-in, reversible edits to the user's Claude Code `settings.json`:
//! * `statusLine` → our bridge command (the previous value is kept and chained),
//! * `env` → OpenTelemetry *log* export to our loopback receiver,
//! * `hooks.Stop`, `hooks.UserPromptSubmit`, `hooks.SessionEnd` → our cache refresh hook, next to
//!   any hooks of the user's own,
//! * `hooks.StopFailure`, `hooks.UserPromptSubmit`, `hooks.SessionEnd` → our hook that continues a
//!   conversation the usage limit stopped, likewise.
//!
//! Rules: a backup is written before every change, unrelated keys and their order are kept,
//! nothing is installed over an existing telemetry setup or a file that changed meanwhile, and
//! a revert only touches values that are still exactly what we wrote.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("settings file is not valid JSON; it was not changed ({0})")]
    Unparseable(String),
    #[error("an existing telemetry configuration was found ({0}); it was not changed")]
    TelemetryConflict(String),
    #[error("the settings file changed while it was being edited; it was not changed")]
    Changed,
    #[error("the record of earlier changes is unreadable ({0}); nothing was changed")]
    StateUnreadable(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatuslineChange {
    pub settings_file: PathBuf,
    /// The user's own `statusLine` before we installed ours (chained by the bridge).
    pub previous: Option<Value>,
    pub installed: Value,
    pub backup: PathBuf,
    pub installed_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OtelChange {
    pub settings_file: PathBuf,
    pub port: u16,
    /// Exactly the env entries we added.
    pub added: BTreeMap<String, String>,
    pub backup: PathBuf,
    pub installed_at_ms: i64,
}

/// Logs only: a header for every signal would also reach a collector of the user's own, and one
/// of theirs would override ours.
pub const HEADERS_KEY: &str = "OTEL_EXPORTER_OTLP_LOGS_HEADERS";
/// Where installs before 1.4 put it.
const OLD_HEADERS_KEY: &str = "OTEL_EXPORTER_OTLP_HEADERS";

impl OtelChange {
    /// `None` for installs made before tokens existed.
    pub fn token(&self) -> Option<&str> {
        self.added.get(HEADERS_KEY).or_else(|| self.added.get(OLD_HEADERS_KEY))?.strip_prefix(super::otlp::AUTH_HEADER)?.strip_prefix('=')
    }
}

/// One of our hooks: the cache refresh, the one that waits for a limit's reset, or the one that asks
/// for a handoff note before the limit is reached.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RefreshHookChange {
    pub settings_file: PathBuf,
    /// The event `installed` was added to; records made before the second hook lack it.
    #[serde(default = "stop_event")]
    pub event: String,
    /// Exactly the group we added to that event.
    pub installed: Value,
    /// The groups we added to the other events, by event; empty for installs made before them.
    #[serde(default)]
    pub also: BTreeMap<String, Value>,
    /// The permission rules we added to `permissions.allow`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
    pub backup: PathBuf,
    pub installed_at_ms: i64,
}

impl RefreshHookChange {
    fn groups(&self) -> Vec<(&str, &Value)> {
        std::iter::once((self.event.as_str(), &self.installed)).chain(self.also.iter().map(|(e, g)| (e.as_str(), g))).collect()
    }
}

fn stop_event() -> String {
    STOP.to_owned()
}

/// A recorded change and the backup made before it.
trait Change: Clone {
    fn backup(&self) -> &Path;
}

impl Change for StatuslineChange {
    fn backup(&self) -> &Path {
        &self.backup
    }
}

impl Change for OtelChange {
    fn backup(&self) -> &Path {
        &self.backup
    }
}

impl Change for RefreshHookChange {
    fn backup(&self) -> &Path {
        &self.backup
    }
}

/// What this app has changed outside its own folder. Persisted as `capture/state.json` so the
/// status-line bridge and the uninstaller can read it without the database.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CaptureState {
    #[serde(default)]
    pub statusline: Option<StatuslineChange>,
    #[serde(default)]
    pub otel: Option<OtelChange>,
    #[serde(default)]
    pub refresh: Option<RefreshHookChange>,
    #[serde(default)]
    pub resume: Option<RefreshHookChange>,
    #[serde(default)]
    pub handoff: Option<RefreshHookChange>,
    /// Our hook in Codex's `hooks.json`.
    #[serde(default)]
    pub codex_handoff: Option<super::codex_hooks::CodexHookChange>,
    /// Additional Codex `hooks.json` files when multiple distinct Codex homes are present.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codex_handoff_extra: Vec<super::codex_hooks::CodexHookChange>,
}

impl CaptureState {
    /// Every recorded Codex handoff hook change (primary plus any additional distinct homes).
    pub fn all_codex_handoff(&self) -> Vec<&super::codex_hooks::CodexHookChange> {
        self.codex_handoff.iter().chain(self.codex_handoff_extra.iter()).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RevertOutcome {
    Restored,
    /// The user edited the value after we installed it, so it was left as is.
    LeftUserValue,
    NothingToDo,
}

pub fn state_file(data_dir: &Path) -> PathBuf {
    data_dir.join("capture").join("state.json")
}

pub fn load_state(data_dir: &Path) -> CaptureState {
    read_state(data_dir).unwrap_or_default()
}

/// An unreadable record is an error, so the undo information in it is never silently replaced.
pub fn read_state(data_dir: &Path) -> Result<CaptureState, SettingsError> {
    match fs::read_to_string(state_file(data_dir)) {
        Ok(s) => serde_json::from_str(&s).map_err(|e| SettingsError::StateUnreadable(e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(CaptureState::default()),
        Err(e) => Err(SettingsError::StateUnreadable(e.to_string())),
    }
}

pub fn save_state(data_dir: &Path, st: &CaptureState) -> std::io::Result<()> {
    let p = state_file(data_dir);
    fs::create_dir_all(p.parent().unwrap())?;
    write_atomic(&p, &serde_json::to_string_pretty(st).unwrap_or_default())
}

pub fn settings_path(config_root: &Path) -> PathBuf {
    config_root.join("settings.json")
}

fn read_doc(path: &Path) -> Result<(Map<String, Value>, Option<String>), SettingsError> {
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Map::new(), None)),
        Err(e) => return Err(e.into()),
    };
    let s = raw.trim_start_matches('\u{feff}');
    if s.trim().is_empty() {
        return Ok((Map::new(), Some(raw)));
    }
    match serde_json::from_str::<Value>(s) {
        Ok(Value::Object(m)) => Ok((m, Some(raw))),
        Ok(_) => Err(SettingsError::Unparseable("top level is not an object".into())),
        Err(e) => Err(SettingsError::Unparseable(e.to_string())),
    }
}

/// Refuses when the file no longer holds `original`, so an edit made meanwhile is not lost.
fn write_doc(path: &Path, doc: &Map<String, Value>, original: &Option<String>) -> Result<(), SettingsError> {
    let current = match fs::read_to_string(path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if &current != original {
        return Err(SettingsError::Changed);
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let target = match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => fs::canonicalize(path)?,
        _ => path.to_owned(),
    };
    write_atomic(&target, &(serde_json::to_string_pretty(&Value::Object(doc.clone())).unwrap_or_default() + "\n"))?;
    Ok(())
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Settings can hold API keys, so new files are readable by the owner only.
fn create_private(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(path)?;
    f.write_all(content)?;
    // on disk before the rename, so a power cut cannot leave the user's settings empty
    f.sync_all()
}

/// The replaced file keeps whatever permissions the user gave it.
#[cfg(unix)]
fn keep_mode(path: &Path, tmp: &Path) -> std::io::Result<()> {
    match fs::metadata(path) {
        Ok(m) => fs::set_permissions(tmp, m.permissions()),
        Err(_) => Ok(()),
    }
}

#[cfg(not(unix))]
fn keep_mode(_path: &Path, _tmp: &Path) -> std::io::Result<()> {
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!("{name}.{}-{}.aiut-tmp", std::process::id(), TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    let r = create_private(&tmp, content.as_bytes()).and_then(|_| keep_mode(path, &tmp)).and_then(|_| fs::rename(&tmp, path));
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

fn backup(path: &Path, data_dir: &Path, now_ms: i64) -> std::io::Result<PathBuf> {
    let dir = data_dir.join("backups");
    fs::create_dir_all(&dir)?;
    // two installs in the same millisecond must not share one backup
    let dest = dir.join(format!("claude-settings-{now_ms}-{}.json", TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    // read + write rather than copy, so the backup never inherits a read-only attribute
    match fs::read(path) {
        Ok(bytes) => create_private(&dest, &bytes)?,
        // nothing to back up: record that the file did not exist
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => create_private(&dest, b"")?,
        Err(e) => return Err(e),
    }
    Ok(dest)
}

/// The record is rolled back if the write fails, so neither exists without the other.
fn record_then_write<T: Change>(
    st: &mut CaptureState,
    data_dir: &Path,
    slot: fn(&mut CaptureState) -> &mut Option<T>,
    change: T,
    backup: &Path,
    write: impl FnOnce() -> Result<(), SettingsError>,
) -> Result<T, SettingsError> {
    let before = slot(st).replace(change.clone());
    let result = save_state(data_dir, st).map_err(SettingsError::from).and_then(|_| write());
    if let Err(e) = result {
        *slot(st) = before;
        let _ = save_state(data_dir, st);
        let _ = fs::remove_file(backup);
        return Err(e);
    }
    // a change made again replaces the record, and with it the older backup
    if let Some(old) = before.filter(|o| o.backup() != backup) {
        let _ = fs::remove_file(old.backup());
    }
    Ok(change)
}

pub fn statusline_value(command: &str) -> Value {
    serde_json::json!({ "type": "command", "command": command, "padding": 0 })
}

/// Ours while it runs our command, as with hooks: a padding or key the user changed keeps it ours.
fn same_statusline(v: &Value, ours: &Value) -> bool {
    v.get("command").and_then(Value::as_str).is_some_and(|c| !c.is_empty() && Some(c) == ours.get("command").and_then(Value::as_str))
}

pub fn install_statusline(st: &mut CaptureState, data_dir: &Path, settings_file: &Path, command: &str, now_ms: i64) -> Result<StatuslineChange, SettingsError> {
    let (mut doc, original) = read_doc(settings_file)?;
    let installed = statusline_value(command);
    // our own line is never the user's previous one: the record's previous stays
    let ours = |v: &Value| same_statusline(v, &installed) || st.statusline.as_ref().is_some_and(|c| same_statusline(v, &c.installed));
    let previous = match doc.get("statusLine") {
        Some(v) if ours(v) => st.statusline.as_ref().and_then(|c| c.previous.clone()),
        v => v.cloned(),
    };
    let backup = backup(settings_file, data_dir, now_ms)?;
    doc.insert("statusLine".into(), installed.clone());
    let change = StatuslineChange { settings_file: settings_file.to_owned(), previous, installed, backup: backup.clone(), installed_at_ms: now_ms };
    record_then_write(st, data_dir, |s| &mut s.statusline, change, &backup, || write_doc(settings_file, &doc, &original))
}

/// Whether Claude Code's settings still run our status line (the user or `/statusline` may have
/// replaced it since).
pub fn statusline_in_place(change: &StatuslineChange) -> bool {
    read_doc(&change.settings_file).is_ok_and(|(doc, _)| doc.get("statusLine").is_some_and(|v| same_statusline(v, &change.installed)))
}

pub fn revert_statusline(change: &StatuslineChange) -> Result<RevertOutcome, SettingsError> {
    let (mut doc, original) = read_doc(&change.settings_file)?;
    match doc.get("statusLine") {
        Some(v) if same_statusline(v, &change.installed) => {}
        Some(_) => return Ok(RevertOutcome::LeftUserValue),
        None => return Ok(RevertOutcome::NothingToDo),
    }
    match &change.previous {
        Some(prev) => {
            doc.insert("statusLine".into(), prev.clone());
        }
        None => {
            doc.shift_remove("statusLine");
        }
    }
    write_doc(&change.settings_file, &doc, &original)?;
    Ok(RevertOutcome::Restored)
}

/// Points our status line at `command` when it changed (the app moved), keeping the user's previous
/// one and the backup. A value the user edited meanwhile is left as is. Returns whether it rewrote.
pub fn refresh_statusline(st: &mut CaptureState, data_dir: &Path, command: &str) -> Result<bool, SettingsError> {
    let Some(old) = st.statusline.clone() else { return Ok(false) };
    if old.installed.get("command").and_then(Value::as_str) == Some(command) {
        return Ok(false);
    }
    let (mut doc, original) = read_doc(&old.settings_file)?;
    let Some(mut wanted) = doc.get("statusLine").filter(|v| same_statusline(v, &old.installed)).cloned() else { return Ok(false) };
    wanted["command"] = Value::from(command);
    doc.insert("statusLine".into(), wanted.clone());
    st.statusline = Some(StatuslineChange { installed: wanted, ..old.clone() });
    // the record goes first, so a revert never meets a value it does not know
    let result = save_state(data_dir, st).map_err(SettingsError::from).and_then(|_| write_doc(&old.settings_file, &doc, &original));
    if let Err(e) = result {
        st.statusline = Some(old);
        let _ = save_state(data_dir, st);
        return Err(e);
    }
    Ok(true)
}

/// The record is dropped only once the revert worked, so a failed undo can be retried.
pub fn uninstall_statusline(st: &mut CaptureState, data_dir: &Path) -> Result<RevertOutcome, SettingsError> {
    let Some(ch) = st.statusline.clone() else { return Ok(RevertOutcome::NothingToDo) };
    let out = revert_statusline(&ch)?;
    st.statusline = None;
    save_state(data_dir, st)?;
    let _ = fs::remove_file(&ch.backup);
    Ok(out)
}

/// Longer than an hour's cache, so a waiting conversation can still be woken shortly before it runs out.
pub const REFRESH_HOOK_TIMEOUT_SECS: u64 = 3900;

/// A weekly limit starts again within seven days, and the hook waits until then.
pub const RESUME_HOOK_TIMEOUT_SECS: u64 = 8 * 86_400;

const STOP: &str = "Stop";
const STOP_FAILURE: &str = "StopFailure";
const POST_TOOL_USE: &str = "PostToolUse";

/// Which of our hooks. Each runs a command of its own, so one is told from the other in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    /// Wakes a waiting conversation for one short turn that reads its prompt cache.
    Refresh,
    /// Continues a conversation the usage limit stopped, once the limit starts again.
    Resume,
    /// Asks a conversation for a handoff note when its usage limit is nearly full.
    Handoff,
}

impl Hook {
    fn slot(self) -> fn(&mut CaptureState) -> &mut Option<RefreshHookChange> {
        match self {
            Hook::Refresh => |s| &mut s.refresh,
            Hook::Resume => |s| &mut s.resume,
            Hook::Handoff => |s| &mut s.handoff,
        }
    }

    fn event(self) -> &'static str {
        match self {
            Hook::Refresh => STOP,
            Hook::Resume => STOP_FAILURE,
            Hook::Handoff => POST_TOOL_USE,
        }
    }

    /// The main group: one that waits in the background and wakes the conversation when the app
    /// asks, or the handoff check after every tool call.
    fn value(self, command: &str) -> Value {
        match self {
            Hook::Refresh => refresh_hook_value(command),
            Hook::Resume => resume_hook_value(command),
            Hook::Handoff => quick_group(command),
        }
    }

    fn others(self, command: &str) -> BTreeMap<String, Value> {
        match self {
            Hook::Refresh | Hook::Resume => hook_others(command),
            // the start tells the conversation about the note; a prompt sent near the limit is checked too
            Hook::Handoff => ["SessionStart", "UserPromptSubmit"].into_iter().map(|e| (e.to_owned(), quick_group(command))).collect(),
        }
    }

    /// The handoff note is written outside the project, which Claude Code would otherwise ask about.
    fn allow(self, data_dir: &Path) -> Vec<String> {
        match self {
            Hook::Handoff => super::handoff::permission_rules(&super::handoff::dir(data_dir)),
            _ => Vec::new(),
        }
    }

    fn change(self, data_dir: &Path, settings_file: &Path, command: &str, backup: PathBuf, now_ms: i64) -> RefreshHookChange {
        RefreshHookChange {
            settings_file: settings_file.to_owned(),
            event: self.event().to_owned(),
            installed: self.value(command),
            also: self.others(command),
            allow: self.allow(data_dir),
            backup,
            installed_at_ms: now_ms,
        }
    }
}

fn quick_group(command: &str) -> Value {
    serde_json::json!({ "hooks": [{ "type": "command", "command": command, "timeout": 10 }] })
}

/// After each turn the hook waits in the background; when the app asks, it wakes the conversation
/// for one short turn, which reads the cache and starts its lifetime again.
pub fn refresh_hook_value(command: &str) -> Value {
    serde_json::json!({ "hooks": [{ "type": "command", "command": command, "asyncRewake": true, "timeout": REFRESH_HOOK_TIMEOUT_SECS }] })
}

/// Claude Code runs `StopFailure` hooks in place of `Stop` ones when an API error ends a turn; only
/// the usage limit's is waited on, until the limit starts again.
pub fn resume_hook_value(command: &str) -> Value {
    serde_json::json!({ "matcher": "rate_limit", "hooks": [{ "type": "command", "command": command, "asyncRewake": true, "timeout": RESUME_HOOK_TIMEOUT_SECS }] })
}

/// A new prompt and the end of a conversation (`/clear`, `/resume`, exit) send the waiting hook away
/// at once; the prompt's time also tells the user's own turns from the refreshes.
fn hook_others(command: &str) -> BTreeMap<String, Value> {
    ["UserPromptSubmit", "SessionEnd"].into_iter().map(|e| (e.to_owned(), quick_group(command))).collect()
}

/// `permissions.allow`, made where missing; an unexpected shape is refused rather than replaced.
fn allow_rules(doc: &mut Map<String, Value>) -> Result<&mut Vec<Value>, SettingsError> {
    let perms = doc.entry("permissions").or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(perms) = perms else { return Err(SettingsError::Unparseable("permissions is not an object".into())) };
    match perms.entry("allow").or_insert_with(|| Value::Array(Vec::new())) {
        Value::Array(rules) => Ok(rules),
        _ => Err(SettingsError::Unparseable("permissions.allow is not a list".into())),
    }
}

fn has_rule(doc: &Map<String, Value>, rule: &str) -> bool {
    doc.get("permissions").and_then(|p| p.get("allow")).and_then(Value::as_array).is_some_and(|a| a.iter().any(|r| r.as_str() == Some(rule)))
}

/// Takes out our rules only, then the lists they leave empty.
fn drop_rules(doc: &mut Map<String, Value>, rules: &[String]) {
    let Some(Value::Object(perms)) = doc.get_mut("permissions") else { return };
    if let Some(Value::Array(allow)) = perms.get_mut("allow") {
        allow.retain(|r| !r.as_str().is_some_and(|r| rules.iter().any(|x| x == r)));
        if allow.is_empty() {
            perms.shift_remove("allow");
        }
    }
    if perms.is_empty() {
        doc.shift_remove("permissions");
    }
}

/// `hooks.<event>`, made where missing; an unexpected shape is refused rather than replaced.
fn event_groups<'a>(doc: &'a mut Map<String, Value>, event: &str) -> Result<&'a mut Vec<Value>, SettingsError> {
    let hooks = doc.entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(hooks) = hooks else { return Err(SettingsError::Unparseable("hooks is not an object".into())) };
    match hooks.entry(event).or_insert_with(|| Value::Array(Vec::new())) {
        Value::Array(groups) => Ok(groups),
        _ => Err(SettingsError::Unparseable(format!("hooks.{event} is not a list"))),
    }
}

/// Ours when every hook in it runs our command: a timeout or matcher the user changed since keeps
/// it ours, a hook of their own added to it does not.
fn same_group(group: &Value, ours: &Value) -> bool {
    let commands = |g: &Value| g.get("hooks").and_then(Value::as_array).map(|h| h.iter().map(|x| x.get("command").and_then(Value::as_str).map(str::to_owned)).collect::<Vec<_>>());
    match (commands(group), commands(ours)) {
        (Some(a), Some(b)) => !a.is_empty() && a.iter().all(|c| c.is_some() && b.contains(c)),
        _ => false,
    }
}

fn has_group(doc: &Map<String, Value>, event: &str, group: &Value) -> bool {
    doc.get("hooks").and_then(|h| h.get(event)).and_then(Value::as_array).is_some_and(|a| a.iter().any(|g| same_group(g, group)))
}

/// Drops our events' lists and then `hooks` once nothing is left in them.
fn tidy_hooks(doc: &mut Map<String, Value>, events: &[&str]) {
    let Some(Value::Object(hooks)) = doc.get_mut("hooks") else { return };
    for e in events {
        if hooks.get(*e).and_then(Value::as_array).is_some_and(Vec::is_empty) {
            hooks.shift_remove(*e);
        }
    }
    if hooks.is_empty() {
        doc.shift_remove("hooks");
    }
}

pub fn install_refresh_hook(st: &mut CaptureState, data_dir: &Path, settings_file: &Path, command: &str, now_ms: i64) -> Result<RefreshHookChange, SettingsError> {
    install_hook(st, Hook::Refresh, data_dir, settings_file, command, now_ms)
}

pub fn install_hook(st: &mut CaptureState, hook: Hook, data_dir: &Path, settings_file: &Path, command: &str, now_ms: i64) -> Result<RefreshHookChange, SettingsError> {
    let (mut doc, original) = read_doc(settings_file)?;
    let mut change = hook.change(data_dir, settings_file, command, PathBuf::new(), now_ms);
    for (event, group) in change.groups() {
        let groups = event_groups(&mut doc, event)?;
        if !groups.iter().any(|g| same_group(g, group)) {
            groups.push(group.clone());
        }
    }
    // a rule the user already had stays theirs, so a revert leaves it
    change.allow.retain(|r| !has_rule(&doc, r));
    for rule in &change.allow {
        allow_rules(&mut doc)?.push(Value::String(rule.clone()));
    }
    let backup = backup(settings_file, data_dir, now_ms)?;
    change.backup = backup.clone();
    record_then_write(st, data_dir, hook.slot(), change, &backup, || write_doc(settings_file, &doc, &original))
}

/// Whether Claude Code's settings still hold every part of our hook (the user may have removed
/// some since). Without the prompt and end parts a refresh could wake a conversation that went on.
pub fn refresh_hook_in_place(change: &RefreshHookChange) -> bool {
    read_doc(&change.settings_file).is_ok_and(|(doc, _)| change.groups().into_iter().all(|(e, g)| has_group(&doc, e, g)) && change.allow.iter().all(|r| has_rule(&doc, r)))
}

/// Removes our groups only; the user's own hooks stay as they are.
pub fn revert_refresh_hook(change: &RefreshHookChange) -> Result<RevertOutcome, SettingsError> {
    let (mut doc, original) = read_doc(&change.settings_file)?;
    let ours: Vec<(&str, &Value)> = change.groups().into_iter().filter(|(e, g)| has_group(&doc, e, g)).collect();
    if ours.is_empty() && !change.allow.iter().any(|r| has_rule(&doc, r)) {
        return Ok(RevertOutcome::NothingToDo);
    }
    for (event, group) in &ours {
        event_groups(&mut doc, event)?.retain(|g| !same_group(g, group));
    }
    tidy_hooks(&mut doc, &ours.iter().map(|(e, _)| *e).collect::<Vec<_>>());
    drop_rules(&mut doc, &change.allow);
    write_doc(&change.settings_file, &doc, &original)?;
    Ok(RevertOutcome::Restored)
}

/// Points our hook at `command` when it changed (the app moved), adds the groups an older install
/// lacks and takes out the rules it added that are no longer ours. A hook the user removed
/// meanwhile is not put back. Returns whether it rewrote.
pub fn refresh_refresh_hook(st: &mut CaptureState, data_dir: &Path, command: &str) -> Result<bool, SettingsError> {
    refresh_hook(st, Hook::Refresh, data_dir, command)
}

pub fn refresh_hook(st: &mut CaptureState, hook: Hook, data_dir: &Path, command: &str) -> Result<bool, SettingsError> {
    let Some(old) = hook.slot()(st).clone() else { return Ok(false) };
    // a rule an older version added and this one no longer does goes (the handoff's Write rule)
    let current = hook.allow(data_dir);
    let (allow, stale): (Vec<String>, Vec<String>) = old.allow.iter().cloned().partition(|r| current.contains(r));
    let wanted = RefreshHookChange { installed: hook.value(command), also: hook.others(command), allow, ..old.clone() };
    if old == wanted {
        return Ok(false);
    }
    let (mut doc, original) = read_doc(&old.settings_file)?;
    if !old.groups().into_iter().all(|(e, g)| has_group(&doc, e, g)) {
        return Ok(false);
    }
    let before: BTreeMap<&str, &Value> = old.groups().into_iter().collect();
    for (event, group) in wanted.groups() {
        let groups = event_groups(&mut doc, event)?;
        let mut found = false;
        for g in groups.iter_mut().filter(|g| before.get(event).is_some_and(|b| same_group(g, b))) {
            *g = merge_ours(g, before[event], group);
            found = true;
        }
        if !found && !groups.iter().any(|g| same_group(g, group)) {
            groups.push(group.clone());
        }
    }
    drop_rules(&mut doc, &stale);
    *hook.slot()(st) = Some(wanted);
    // the record goes first, so a revert never meets a value it does not know
    let result = save_state(data_dir, st).map_err(SettingsError::from).and_then(|_| write_doc(&old.settings_file, &doc, &original));
    if let Err(e) = result {
        *hook.slot()(st) = Some(old);
        let _ = save_state(data_dir, st);
        return Err(e);
    }
    Ok(true)
}

/// Our group `new` in place of `old`, keeping what the user changed in `current` since (a raised
/// timeout, a matcher, a key of their own): only what is still as we wrote it takes the new value,
/// and the command always does.
fn merge_ours(current: &Value, old: &Value, new: &Value) -> Value {
    match (current, old, new) {
        (Value::Object(c), Value::Object(o), Value::Object(n)) => {
            let mut out = Map::new();
            for (k, nv) in n {
                let v = match (c.get(k), o.get(k)) {
                    _ if k == "command" => nv.clone(),
                    (Some(cv), Some(ov)) => merge_ours(cv, ov, nv),
                    (Some(cv), None) => cv.clone(),
                    // taken out by the user
                    (None, Some(_)) => continue,
                    (None, None) => nv.clone(),
                };
                out.insert(k.clone(), v);
            }
            for (k, cv) in c.iter().filter(|(k, cv)| !n.contains_key(*k) && o.get(*k) != Some(*cv)) {
                out.insert(k.clone(), cv.clone());
            }
            Value::Object(out)
        }
        (Value::Array(c), Value::Array(o), Value::Array(n)) if c.len() == o.len() && o.len() == n.len() => {
            Value::Array(c.iter().zip(o).zip(n).map(|((c, o), n)| merge_ours(c, o, n)).collect())
        }
        // reshaped (an entry of ours added twice): ours whole again, so no old command stays behind
        (Value::Array(_), _, n) | (Value::Object(_), _, n) => n.clone(),
        (c, o, n) => if c == o { n } else { c }.clone(),
    }
}

/// The record is dropped only once the revert worked, so a failed undo can be retried.
pub fn uninstall_refresh_hook(st: &mut CaptureState, data_dir: &Path) -> Result<RevertOutcome, SettingsError> {
    uninstall_hook(st, Hook::Refresh, data_dir)
}

pub fn uninstall_hook(st: &mut CaptureState, hook: Hook, data_dir: &Path) -> Result<RevertOutcome, SettingsError> {
    let Some(ch) = hook.slot()(st).clone() else { return Ok(RevertOutcome::NothingToDo) };
    let out = revert_refresh_hook(&ch)?;
    *hook.slot()(st) = None;
    save_state(data_dir, st)?;
    let _ = fs::remove_file(&ch.backup);
    Ok(out)
}

/// Log export only, with no content options; `token` tells Claude Code from other local programs.
pub fn otel_env(port: u16, token: &str) -> BTreeMap<String, String> {
    [
        ("CLAUDE_CODE_ENABLE_TELEMETRY", "1".to_string()),
        ("OTEL_LOGS_EXPORTER", "otlp".to_string()),
        ("OTEL_EXPORTER_OTLP_LOGS_PROTOCOL", "http/json".to_string()),
        ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", format!("http://127.0.0.1:{port}/v1/logs")),
        (HEADERS_KEY, format!("{}={token}", super::otlp::AUTH_HEADER)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// std's `RandomState` is keyed from the OS random generator: enough for a loopback secret.
/// 128 random bits from SQLite's generator, which the operating system's random source seeds.
pub fn new_token() -> String {
    rusqlite::Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0)))
        .expect("an in-memory SQLite database always opens")
}

fn is_telemetry_key(k: &str) -> bool {
    k == "CLAUDE_CODE_ENABLE_TELEMETRY" || k.starts_with("OTEL_")
}

/// Telemetry variables already present in the process environment (set by the user's shell or
/// system) — these would compete with ours, so installation is refused.
pub fn conflicting_process_env() -> Vec<String> {
    std::env::vars().map(|(k, _)| k).filter(|k| is_telemetry_key(k)).collect()
}

/// A headers helper counts too: Claude Code would send its output to our receiver.
fn telemetry_settings(doc: &Map<String, Value>) -> Vec<String> {
    let mut v: Vec<String> = doc.get("env").and_then(Value::as_object).map(|e| e.keys().filter(|k| is_telemetry_key(k)).cloned().collect()).unwrap_or_default();
    if doc.contains_key("otelHeadersHelper") {
        v.push("otelHeadersHelper".into());
    }
    v
}

/// Managed (organisation) settings take precedence over the user's file.
pub fn managed_conflicts(docs: &[Value]) -> Vec<String> {
    let mut v: Vec<String> = docs.iter().filter_map(Value::as_object).flat_map(telemetry_settings).collect();
    v.sort();
    v.dedup();
    v
}

/// The setting that keeps Claude Code from running the hooks in the user's settings file, if one
/// does: `disableAllHooks` (managed settings decide it when they set it, as they come first), or
/// a managed `allowManagedHooksOnly`. `managed` is in Claude Code's rank, with the files already
/// merged into one: only the first source that holds a setting counts, unless one asks for
/// `managedSourcesBehavior: "merge"`, when each key comes from the first source that sets it.
pub fn hooks_blocked(settings_file: &Path, managed: &[Value]) -> Option<&'static str> {
    let holds = |d: &&Value| d.as_object().is_some_and(|m| m.keys().any(|k| k != "managedSourcesBehavior"));
    let merge = managed.iter().any(|d| d.get("managedSourcesBehavior").and_then(Value::as_str) == Some("merge"));
    let sources: Vec<&Value> = if merge { managed.iter().collect() } else { managed.iter().find(holds).into_iter().collect() };
    let flag = |key: &str| sources.iter().find_map(|d| d.get(key).and_then(Value::as_bool));
    match flag("disableAllHooks") {
        Some(true) => return Some("managedDisableAllHooks"),
        Some(false) => {}
        None => {
            if read_doc(settings_file).ok().and_then(|(doc, _)| doc.get("disableAllHooks").and_then(Value::as_bool)) == Some(true) {
                return Some("disableAllHooks");
            }
        }
    }
    (flag("allowManagedHooksOnly") == Some(true)).then_some("allowManagedHooksOnly")
}

/// The managed files as Claude Code reads them: `managed-settings.json` first, then each drop-in,
/// a later one's value over an earlier one's.
pub fn merged(files: Vec<Value>) -> Value {
    let mut all = Map::new();
    for f in files {
        if let Value::Object(m) = f {
            all.extend(m);
        }
    }
    Value::Object(all)
}

/// Claude Code's system folder for managed settings on this platform.
pub fn managed_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("ProgramFiles").map(|p| Path::new(&p).join("ClaudeCode"))
    } else if cfg!(target_os = "macos") {
        Some(PathBuf::from("/Library/Application Support/ClaudeCode"))
    } else {
        Some(PathBuf::from("/etc/claude-code"))
    }
}

/// `managed-settings.json` and the `managed-settings.d` drop-ins in `dir`, in the order Claude Code merges them.
pub fn managed_files(dir: &Path) -> Vec<Value> {
    let mut paths = vec![dir.join("managed-settings.json")];
    let mut drop_ins: Vec<PathBuf> = fs::read_dir(dir.join("managed-settings.d"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    drop_ins.sort();
    paths.extend(drop_ins);
    paths.iter().filter_map(|p| read_settings(p)).collect()
}

/// A settings file as JSON, when it is there and parses.
pub fn read_settings(path: &Path) -> Option<Value> {
    serde_json::from_str(fs::read_to_string(path).ok()?.trim_start_matches('\u{feff}')).ok()
}

/// Variables that give Claude Code a sign-in other than its config folder's.
const OWN_SIGN_IN: [&str; 3] = ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"];

/// Switches that send Claude Code's requests to a cloud provider instead of the plan, which
/// come before a sign-in kept in the config folder.
const OWN_PROVIDER: [&str; 3] = ["CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"];

/// Whether a switch is on, as Claude Code reads one: `1`, `true`, `yes` or `on`.
fn switched_on(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

/// Whether settings give Claude Code a sign-in of its own: a token or key in their `env`, a key
/// helper, or a cloud provider turned on. Only the names count, and for a switch whether it is on.
pub fn own_sign_in(docs: &[Value]) -> bool {
    let on = |v: &Value| match v {
        Value::String(s) => switched_on(s),
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() == Some(1.0),
        _ => false,
    };
    docs.iter().any(|d| {
        let env = d.get("env").and_then(Value::as_object);
        env.is_some_and(|e| OWN_SIGN_IN.iter().any(|k| e.contains_key(*k)) || OWN_PROVIDER.iter().any(|k| e.get(*k).is_some_and(on))) || d.get("apiKeyHelper").and_then(Value::as_str).is_some_and(|h| !h.trim().is_empty())
    })
}

/// The same in this process's environment, which the CLI inherits.
pub fn own_sign_in_env() -> bool {
    OWN_SIGN_IN.iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty())) || OWN_PROVIDER.iter().any(|k| std::env::var(k).is_ok_and(|v| switched_on(&v)))
}

pub fn install_otel(st: &mut CaptureState, data_dir: &Path, settings_file: &Path, port: u16, token: &str, now_ms: i64) -> Result<OtelChange, SettingsError> {
    let (mut doc, original) = read_doc(settings_file)?;
    if doc.get("env").is_some_and(|e| !e.is_object()) {
        return Err(SettingsError::Unparseable("`env` is not an object".into()));
    }
    let existing = telemetry_settings(&doc);
    if !existing.is_empty() {
        return Err(SettingsError::TelemetryConflict(existing.join(", ")));
    }
    let added = otel_env(port, token);
    let backup = backup(settings_file, data_dir, now_ms)?;
    let env = doc.entry("env").or_insert_with(|| Value::Object(Map::new())).as_object_mut().expect("checked above");
    for (k, v) in &added {
        env.insert(k.clone(), Value::String(v.clone()));
    }
    let change = OtelChange { settings_file: settings_file.to_owned(), port, added, backup: backup.clone(), installed_at_ms: now_ms };
    record_then_write(st, data_dir, |s| &mut s.otel, change, &backup, || write_doc(settings_file, &doc, &original))
}

/// Whether Claude Code's settings still hold every telemetry entry we installed (the user or a
/// settings reset may have removed or changed them since).
pub fn otel_in_place(change: &OtelChange) -> bool {
    !change.added.is_empty()
        && read_doc(&change.settings_file).is_ok_and(|(doc, _)| {
            doc.get("env")
                .and_then(Value::as_object)
                .is_some_and(|env| change.added.iter().all(|(k, v)| env.get(k).and_then(Value::as_str) == Some(v.as_str())))
        })
}

/// Only while our entries are still exactly as written.
pub fn add_otel_token(st: &mut CaptureState, data_dir: &Path, token: &str) -> Result<bool, SettingsError> {
    let Some(ch) = st.otel.clone().filter(|c| c.token().is_none()) else { return Ok(false) };
    let (mut doc, original) = read_doc(&ch.settings_file)?;
    if doc.contains_key("otelHeadersHelper") {
        return Ok(false);
    }
    let Some(env) = doc.get_mut("env").and_then(Value::as_object_mut) else { return Ok(false) };
    let ours = ch.added.iter().all(|(k, v)| env.get(k).and_then(Value::as_str) == Some(v.as_str()));
    if !ours || env.contains_key(HEADERS_KEY) {
        return Ok(false);
    }
    let header = otel_env(ch.port, token).remove(HEADERS_KEY).unwrap_or_default();
    env.insert(HEADERS_KEY.into(), Value::String(header.clone()));
    let mut next = ch.clone();
    next.added.insert(HEADERS_KEY.into(), header);
    let before = st.otel.replace(next);
    let result = save_state(data_dir, st).map_err(SettingsError::from).and_then(|_| write_doc(&ch.settings_file, &doc, &original));
    if let Err(e) = result {
        st.otel = before;
        let _ = save_state(data_dir, st);
        return Err(e);
    }
    Ok(true)
}

/// Moves an older install's token header to the logs-only key, while our entries are untouched.
pub fn logs_only_header(st: &mut CaptureState, data_dir: &Path) -> Result<bool, SettingsError> {
    let Some(ch) = st.otel.clone().filter(|c| c.added.contains_key(OLD_HEADERS_KEY)) else { return Ok(false) };
    let (mut doc, original) = read_doc(&ch.settings_file)?;
    let Some(env) = doc.get_mut("env").and_then(Value::as_object_mut) else { return Ok(false) };
    let ours = ch.added.iter().all(|(k, v)| env.get(k).and_then(Value::as_str) == Some(v.as_str()));
    if !ours || env.contains_key(HEADERS_KEY) {
        return Ok(false);
    }
    let mut next = ch.clone();
    let header = next.added.remove(OLD_HEADERS_KEY).unwrap_or_default();
    env.shift_remove(OLD_HEADERS_KEY);
    env.insert(HEADERS_KEY.into(), Value::String(header.clone()));
    next.added.insert(HEADERS_KEY.into(), header);
    let before = st.otel.replace(next);
    let result = save_state(data_dir, st).map_err(SettingsError::from).and_then(|_| write_doc(&ch.settings_file, &doc, &original));
    if let Err(e) = result {
        st.otel = before;
        let _ = save_state(data_dir, st);
        return Err(e);
    }
    Ok(true)
}

pub fn revert_otel(change: &OtelChange) -> Result<RevertOutcome, SettingsError> {
    let (mut doc, original) = read_doc(&change.settings_file)?;
    let Some(env) = doc.get_mut("env").and_then(Value::as_object_mut) else { return Ok(RevertOutcome::NothingToDo) };
    // one value the user changed means they use the setup themselves: leave all of it
    if change.added.iter().any(|(k, v)| env.get(k).is_some_and(|cur| cur.as_str() != Some(v.as_str()))) {
        return Ok(RevertOutcome::LeftUserValue);
    }
    // telemetry the user set up since needs it switched on
    let theirs = env.keys().any(|k| is_telemetry_key(k) && !change.added.contains_key(k));
    let mut removed = 0;
    for (k, v) in &change.added {
        if theirs && k == "CLAUDE_CODE_ENABLE_TELEMETRY" {
            continue;
        }
        if env.get(k).and_then(Value::as_str) == Some(v.as_str()) {
            env.shift_remove(k);
            removed += 1;
        }
    }
    if env.is_empty() {
        doc.shift_remove("env");
    }
    if removed > 0 {
        write_doc(&change.settings_file, &doc, &original)?;
    }
    Ok(if removed == 0 { RevertOutcome::NothingToDo } else { RevertOutcome::Restored })
}

pub fn uninstall_otel(st: &mut CaptureState, data_dir: &Path) -> Result<RevertOutcome, SettingsError> {
    let Some(ch) = st.otel.clone() else { return Ok(RevertOutcome::NothingToDo) };
    let out = revert_otel(&ch)?;
    st.otel = None;
    save_state(data_dir, st)?;
    let _ = fs::remove_file(&ch.backup);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setup(initial: Option<&str>) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join(".claude");
        fs::create_dir_all(&cfg).unwrap();
        let file = settings_path(&cfg);
        if let Some(s) = initial {
            fs::write(&file, s).unwrap();
        }
        let data = dir.path().join("data");
        (dir, file, data)
    }

    fn read(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn edits_keep_the_settings_mode_and_new_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let (_d, file, data) = setup(Some(r#"{"apiKeyHelper": "x"}"#));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let mut st = CaptureState::default();
        let ch = install_statusline(&mut st, &data, &file, "bridge", 1).unwrap();
        assert_eq!(mode(&file), 0o640);
        assert_eq!(mode(&ch.backup), 0o600);
        assert_eq!(mode(&state_file(&data)), 0o600);

        let (_d, file, data) = setup(None);
        install_statusline(&mut CaptureState::default(), &data, &file, "bridge", 1).unwrap();
        assert_eq!(mode(&file), 0o600);
    }

    #[test]
    fn statusline_install_keeps_other_keys_in_order_and_reverts_to_the_users_own() {
        let user_sl = json!({"type": "command", "command": "~/.claude/mine.sh"});
        let initial = json!({"theme": "dark", "statusLine": user_sl, "effortLevel": "high"}).to_string();
        let (_d, file, data) = setup(Some(&initial));
        let mut st = CaptureState::default();
        let ch = install_statusline(&mut st, &data, &file, "aiut --statusline", 1).unwrap();
        assert_eq!(ch.previous, Some(user_sl.clone()));
        assert_eq!(read_state(&data).unwrap().statusline, Some(ch.clone()));
        let after = read(&file);
        assert_eq!(after["statusLine"]["command"], "aiut --statusline");
        let keys: Vec<&String> = after.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["theme", "statusLine", "effortLevel"]);
        assert!(ch.backup.exists());

        assert_eq!(uninstall_statusline(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"theme": "dark", "statusLine": user_sl, "effortLevel": "high"}));
        assert_eq!(read_state(&data).unwrap(), CaptureState::default());
        assert!(!ch.backup.exists(), "the backup is not kept once the change is undone");
    }

    #[test]
    fn a_revert_keeps_the_order_of_keys_added_after_ours() {
        let (_d, file, data) = setup(Some(&json!({"theme": "dark"}).to_string()));
        let mut st = CaptureState::default();
        install_statusline(&mut st, &data, &file, "aiut --statusline", 1).unwrap();
        let mut doc = read(&file);
        doc["model"] = json!("opus");
        doc["effortLevel"] = json!("high");
        fs::write(&file, doc.to_string()).unwrap();
        assert_eq!(uninstall_statusline(&mut st, &data).unwrap(), RevertOutcome::Restored);
        let after = read(&file);
        let keys: Vec<&String> = after.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["theme", "model", "effortLevel"]);
    }

    #[test]
    fn statusline_revert_removes_the_key_when_there_was_none_and_respects_user_edits() {
        let (_d, file, data) = setup(None);
        let mut st = CaptureState::default();
        install_statusline(&mut st, &data, &file, "aiut --statusline", 1).unwrap();
        assert_eq!(uninstall_statusline(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert!(read(&file).get("statusLine").is_none());

        let ch = install_statusline(&mut st, &data, &file, "aiut --statusline", 2).unwrap();
        let mut doc = read(&file);
        doc["statusLine"] = json!({"type": "command", "command": "user-changed"});
        fs::write(&file, doc.to_string()).unwrap();
        assert_eq!(revert_statusline(&ch).unwrap(), RevertOutcome::LeftUserValue);
        assert_eq!(read(&file)["statusLine"]["command"], "user-changed");
    }

    #[test]
    fn a_moved_app_refreshes_its_status_line_and_still_reverts_to_the_users_own() {
        let user_sl = json!({"type": "command", "command": "~/.claude/mine.sh"});
        let (_d, file, data) = setup(Some(&json!({"statusLine": user_sl}).to_string()));
        let mut st = CaptureState::default();
        let ch = install_statusline(&mut st, &data, &file, "'/old/aiut' --statusline", 1).unwrap();
        assert!(!refresh_statusline(&mut st, &data, "'/old/aiut' --statusline").unwrap(), "same place, nothing to do");

        assert!(refresh_statusline(&mut st, &data, "'/new/aiut' --statusline").unwrap());
        assert_eq!(read(&file)["statusLine"]["command"], "'/new/aiut' --statusline");
        let now = read_state(&data).unwrap().statusline.unwrap();
        assert_eq!((now.previous, now.backup.clone()), (ch.previous.clone(), ch.backup.clone()));

        assert_eq!(uninstall_statusline(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"statusLine": user_sl}));
    }

    #[test]
    fn a_status_line_the_user_tweaked_is_still_ours_and_gives_back_their_own() {
        let user_sl = json!({"type": "command", "command": "~/.claude/mine.sh"});
        let (_d, file, data) = setup(Some(&json!({"statusLine": user_sl}).to_string()));
        let mut st = CaptureState::default();
        let ch = install_statusline(&mut st, &data, &file, "aiut --statusline", 1).unwrap();
        let mut doc = read(&file);
        doc["statusLine"]["padding"] = json!(1);
        fs::write(&file, doc.to_string()).unwrap();
        assert!(statusline_in_place(&ch));
        // turned on again, the record keeps the user's line rather than our tweaked one
        let again = install_statusline(&mut st, &data, &file, "aiut --statusline", 2).unwrap();
        assert_eq!(again.previous, Some(user_sl.clone()));
        doc["statusLine"]["padding"] = json!(2);
        fs::write(&file, doc.to_string()).unwrap();
        assert!(refresh_statusline(&mut st, &data, "'/new/aiut' --statusline").unwrap());
        assert_eq!(read(&file)["statusLine"], json!({"type": "command", "command": "'/new/aiut' --statusline", "padding": 2}));
        assert_eq!(uninstall_statusline(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"statusLine": user_sl}));
    }

    #[test]
    fn a_status_line_the_user_edited_is_not_refreshed() {
        let (_d, file, data) = setup(None);
        let mut st = CaptureState::default();
        install_statusline(&mut st, &data, &file, "'/old/aiut' --statusline", 1).unwrap();
        fs::write(&file, json!({"statusLine": {"type": "command", "command": "user-changed"}}).to_string()).unwrap();
        assert!(!refresh_statusline(&mut st, &data, "'/new/aiut' --statusline").unwrap());
        assert_eq!(read(&file)["statusLine"]["command"], "user-changed");
        assert_eq!(read_state(&data).unwrap().statusline.unwrap().installed["command"], "'/old/aiut' --statusline");
    }

    #[test]
    fn otel_install_refuses_existing_telemetry_and_reverts_only_its_own_keys() {
        let mut st = CaptureState::default();
        let (_d, file, data) = setup(Some(r#"{"env": {"OTEL_METRICS_EXPORTER": "console"}}"#));
        assert!(matches!(install_otel(&mut st, &data, &file, 43180, "t", 1), Err(SettingsError::TelemetryConflict(_))));
        assert_eq!(read(&file), json!({"env": {"OTEL_METRICS_EXPORTER": "console"}}));
        assert_eq!(st, CaptureState::default());

        let (_d, file, data) = setup(Some(r#"{"env": {"MY_VAR": "1"}, "model": "opus"}"#));
        let ch = install_otel(&mut st, &data, &file, 43180, "tok", 1).unwrap();
        assert_eq!(ch.token(), Some("tok"));
        let env = read(&file)["env"].clone();
        assert_eq!(env["MY_VAR"], "1");
        assert_eq!(env["OTEL_EXPORTER_OTLP_LOGS_ENDPOINT"], "http://127.0.0.1:43180/v1/logs");
        assert_eq!(env[HEADERS_KEY], "x-aiut-token=tok");
        assert!(env.get("OTEL_LOG_USER_PROMPTS").is_none());
        assert_eq!(uninstall_otel(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"env": {"MY_VAR": "1"}, "model": "opus"}));
        assert!(st.otel.is_none());
    }

    #[test]
    fn telemetry_the_user_took_over_is_left_whole() {
        let mut st = CaptureState::default();
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        install_otel(&mut st, &data, &file, 43180, "tok", 1).unwrap();
        let mut doc = read(&file);
        doc["env"]["OTEL_EXPORTER_OTLP_LOGS_ENDPOINT"] = json!("https://my-collector/v1/logs");
        fs::write(&file, doc.to_string()).unwrap();
        let before = read(&file);
        assert_eq!(uninstall_otel(&mut st, &data).unwrap(), RevertOutcome::LeftUserValue);
        assert_eq!(read(&file), before, "their collector keeps the switches it needs");
    }

    #[test]
    fn our_status_line_is_known_to_be_in_place_until_someone_replaces_it() {
        let (_d, file, data) = setup(None);
        let mut st = CaptureState::default();
        let ch = install_statusline(&mut st, &data, &file, "aiut --statusline", 1).unwrap();
        assert!(statusline_in_place(&ch));
        fs::write(&file, json!({"statusLine": {"type": "command", "command": "user-changed"}}).to_string()).unwrap();
        assert!(!statusline_in_place(&ch));
        // installing again chains the new command
        let again = install_statusline(&mut st, &data, &file, "aiut --statusline", 2).unwrap();
        assert_eq!(again.previous.as_ref().unwrap()["command"], "user-changed");
        assert!(statusline_in_place(&again));
    }

    #[test]
    fn a_headers_helper_is_a_conflict_in_the_users_file_and_in_managed_settings() {
        let mut st = CaptureState::default();
        let (_d, file, data) = setup(Some(r#"{"otelHeadersHelper": "/bin/gen-headers.sh"}"#));
        assert!(matches!(install_otel(&mut st, &data, &file, 43180, "t", 1), Err(SettingsError::TelemetryConflict(k)) if k == "otelHeadersHelper"));
        let docs = [json!({"env": {"OTEL_LOGS_EXPORTER": "otlp", "OTHER": "1"}}), json!({"otelHeadersHelper": "x"}), json!("not an object")];
        assert_eq!(managed_conflicts(&docs), ["OTEL_LOGS_EXPORTER", "otelHeadersHelper"]);
    }

    #[test]
    fn managed_files_are_read_with_their_drop_ins() {
        let dir = tempfile::tempdir().unwrap();
        let cc = dir.path().join("ClaudeCode");
        fs::create_dir_all(cc.join("managed-settings.d")).unwrap();
        fs::write(cc.join("managed-settings.json"), r#"{"a": 1}"#).unwrap();
        fs::write(cc.join("managed-settings.d").join("10-x.json"), "\u{feff}{\"b\": 2}").unwrap();
        fs::write(cc.join("managed-settings.d").join("notes.txt"), "{}").unwrap();
        assert_eq!(managed_files(&cc), vec![json!({"a": 1}), json!({"b": 2})]);
        assert!(managed_files(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn a_token_key_or_key_helper_in_settings_is_a_sign_in_of_its_own() {
        for doc in [json!({"env": {"CLAUDE_CODE_OAUTH_TOKEN": "x"}}), json!({"env": {"ANTHROPIC_API_KEY": ""}}), json!({"apiKeyHelper": "/bin/key.sh"})] {
            assert!(own_sign_in(&[json!({"model": "opus"}), doc.clone()]), "{doc}");
        }
        // a cloud provider turned on comes before the folder's sign-in, however the switch is written
        for on in [json!("1"), json!("true"), json!(1), json!(true)] {
            for k in ["CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"] {
                assert!(own_sign_in(&[json!({"env": {k: on}})]), "{k} {on}");
            }
        }
        for off in [json!("0"), json!("false"), json!(""), json!("2"), json!(0), json!(false), json!(null)] {
            assert!(!own_sign_in(&[json!({"env": {"CLAUDE_CODE_USE_BEDROCK": off}})]), "{off}");
        }
        assert!(!own_sign_in(&[json!({"env": {"OTEL_LOGS_EXPORTER": "otlp", "ANTHROPIC_BASE_URL": "x"}}), json!("not an object")]));
        let (_d, file, _) = setup(Some("\u{feff}{\"env\": {\"ANTHROPIC_AUTH_TOKEN\": \"x\"}}"));
        assert!(own_sign_in(&read_settings(&file).into_iter().collect::<Vec<_>>()));
        assert!(read_settings(&file.with_extension("missing")).is_none());
    }

    #[test]
    fn an_old_install_gets_a_token_only_while_its_entries_are_untouched() {
        let (_d, file, data) = setup(Some(r#"{"env": {"MY_VAR": "1"}}"#));
        let mut st = CaptureState::default();
        install_otel(&mut st, &data, &file, 43180, "old", 1).unwrap();
        // as an install from before tokens existed
        let legacy = {
            let mut doc = read(&file);
            doc["env"].as_object_mut().unwrap().remove(HEADERS_KEY);
            fs::write(&file, doc.to_string()).unwrap();
            st.otel.as_mut().unwrap().added.remove(HEADERS_KEY);
            st.clone()
        };
        assert!(add_otel_token(&mut st, &data, "new").unwrap());
        assert_eq!(st.otel.as_ref().unwrap().token(), Some("new"));
        assert_eq!(read(&file)["env"][HEADERS_KEY], "x-aiut-token=new");
        assert_eq!(read_state(&data).unwrap(), st);
        assert!(!add_otel_token(&mut st, &data, "newer").unwrap(), "already has one");

        let mut st = legacy;
        let mut doc = read(&file);
        doc["env"].as_object_mut().unwrap().remove(HEADERS_KEY);
        doc["env"]["OTEL_LOGS_EXPORTER"] = json!("console");
        fs::write(&file, doc.to_string()).unwrap();
        assert!(!add_otel_token(&mut st, &data, "new").unwrap(), "the user changed our entries");
        assert!(st.otel.as_ref().unwrap().token().is_none());
    }

    #[test]
    fn an_older_install_moves_its_header_to_logs_only_and_a_users_telemetry_stays_on() {
        let (_d, file, data) = setup(Some(r#"{"env": {"MY_VAR": "1"}}"#));
        let mut st = CaptureState::default();
        install_otel(&mut st, &data, &file, 43180, "tok", 1).unwrap();
        assert_eq!(read(&file)["env"]["OTEL_EXPORTER_OTLP_LOGS_HEADERS"], "x-aiut-token=tok");
        assert!(read(&file)["env"].get(OLD_HEADERS_KEY).is_none(), "the user's other signals keep their own headers");
        // as installed before 1.4
        let mut doc = read(&file);
        let header = doc["env"].as_object_mut().unwrap().remove(HEADERS_KEY).unwrap();
        doc["env"][OLD_HEADERS_KEY] = header.clone();
        fs::write(&file, doc.to_string()).unwrap();
        let ch = st.otel.as_mut().unwrap();
        ch.added.remove(HEADERS_KEY);
        ch.added.insert(OLD_HEADERS_KEY.into(), header.as_str().unwrap().into());
        assert_eq!(st.otel.as_ref().unwrap().token(), Some("tok"), "an older install still has its token");
        assert!(logs_only_header(&mut st, &data).unwrap());
        assert_eq!(read(&file)["env"][HEADERS_KEY], "x-aiut-token=tok");
        assert!(read(&file)["env"].get(OLD_HEADERS_KEY).is_none());
        assert!(!logs_only_header(&mut st, &data).unwrap(), "once is enough");

        // the user set up telemetry of their own meanwhile: the switch stays, our entries go
        let mut doc = read(&file);
        doc["env"]["OTEL_METRICS_EXPORTER"] = json!("otlp");
        fs::write(&file, doc.to_string()).unwrap();
        assert_eq!(uninstall_otel(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file)["env"], json!({"MY_VAR": "1", "OTEL_METRICS_EXPORTER": "otlp", "CLAUDE_CODE_ENABLE_TELEMETRY": "1"}));
    }

    #[test]
    fn a_failed_revert_keeps_the_record() {
        let (_d, file, data) = setup(None);
        let mut st = CaptureState::default();
        install_statusline(&mut st, &data, &file, "aiut --statusline", 1).unwrap();
        fs::write(&file, "{ not json").unwrap();
        assert!(uninstall_statusline(&mut st, &data).is_err());
        assert!(st.statusline.is_some());
        assert!(read_state(&data).unwrap().statusline.is_some());
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_write_leaves_no_record_and_no_backup() {
        let (_d, file, data) = setup(Some("{}"));
        let mut st = CaptureState::default();
        // Windows refuses to replace a read-only file
        let mut perm = fs::metadata(&file).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&file, perm.clone()).unwrap();
        let r = install_statusline(&mut st, &data, &file, "x", 1);
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        fs::set_permissions(&file, perm).unwrap();
        assert!(r.is_err());
        assert_eq!(st, CaptureState::default());
        assert_eq!(read_state(&data).unwrap(), CaptureState::default());
        assert_eq!(fs::read_dir(data.join("backups")).unwrap().count(), 0);
        assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn unparseable_settings_are_never_touched() {
        let (_d, file, data) = setup(Some("{ // comments are not JSON\n }"));
        assert!(matches!(install_statusline(&mut CaptureState::default(), &data, &file, "x", 1), Err(SettingsError::Unparseable(_))));
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ // comments are not JSON\n }");
    }

    #[test]
    fn a_file_changed_after_it_was_read_is_not_overwritten() {
        let (_d, file, _data) = setup(Some(r#"{"a": 1}"#));
        let (mut doc, original) = read_doc(&file).unwrap();
        fs::write(&file, r#"{"a": 2}"#).unwrap();
        doc.insert("b".into(), json!(1));
        assert!(matches!(write_doc(&file, &doc, &original), Err(SettingsError::Changed)));
        assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"a": 2}"#);
    }

    #[test]
    fn state_round_trips_and_an_unreadable_record_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let st = CaptureState::default();
        save_state(dir.path(), &st).unwrap();
        assert_eq!(load_state(dir.path()), st);
        assert_eq!(load_state(&dir.path().join("missing")), CaptureState::default());
        assert_eq!(read_state(&dir.path().join("missing")).unwrap(), CaptureState::default());
        fs::write(state_file(dir.path()), "{ broken").unwrap();
        assert!(matches!(read_state(dir.path()), Err(SettingsError::StateUnreadable(_))));
        assert_eq!(load_state(dir.path()), CaptureState::default());
    }

    #[test]
    fn tokens_differ() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[test]
    fn the_refresh_hook_sits_next_to_the_users_own_and_leaves_only_them_behind() {
        let mine = json!({"matcher": "", "hooks": [{"type": "command", "command": "~/.claude/notify.sh"}]});
        let initial = json!({"theme": "dark", "hooks": {"Stop": [mine], "PreToolUse": []}}).to_string();
        let (_d, file, data) = setup(Some(&initial));
        let mut st = CaptureState::default();
        let ch = install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 1).unwrap();
        let after = read(&file);
        assert_eq!(after["hooks"]["Stop"], json!([mine, refresh_hook_value("aiut --cache-hook")]));
        assert_eq!(after["hooks"]["Stop"][1]["hooks"][0]["asyncRewake"], true);
        for event in ["UserPromptSubmit", "SessionEnd"] {
            assert_eq!(after["hooks"][event], json!([{"hooks": [{"type": "command", "command": "aiut --cache-hook", "timeout": 10}]}]));
        }
        assert!(refresh_hook_in_place(&ch));
        assert_eq!(read_state(&data).unwrap().refresh, Some(ch.clone()));

        // the app moved: our hook follows it, the user's stays
        assert!(refresh_refresh_hook(&mut st, &data, "aiut2 --cache-hook").unwrap());
        assert_eq!(read(&file)["hooks"]["Stop"][1]["hooks"][0]["command"], "aiut2 --cache-hook");
        assert_eq!(read(&file)["hooks"]["SessionEnd"][0]["hooks"][0]["command"], "aiut2 --cache-hook");
        assert!(!refresh_refresh_hook(&mut st, &data, "aiut2 --cache-hook").unwrap(), "nothing to do twice");

        assert_eq!(uninstall_refresh_hook(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"theme": "dark", "hooks": {"Stop": [mine], "PreToolUse": []}}));
        assert_eq!(read_state(&data).unwrap(), CaptureState::default());
    }

    #[test]
    fn a_refresh_hook_alone_leaves_no_empty_hooks_and_a_removed_one_is_not_put_back() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 1).unwrap();
        uninstall_refresh_hook(&mut st, &data).unwrap();
        assert_eq!(read(&file), json!({"model": "opus"}));

        let ch = install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 2).unwrap();
        fs::write(&file, r#"{"model": "opus", "hooks": {"Stop": []}}"#).unwrap();
        assert!(!refresh_hook_in_place(&ch));
        assert!(!refresh_refresh_hook(&mut st, &data, "elsewhere --cache-hook").unwrap());
        assert_eq!(uninstall_refresh_hook(&mut st, &data).unwrap(), RevertOutcome::NothingToDo);
        assert_eq!(read(&file), json!({"model": "opus", "hooks": {"Stop": []}}), "the user's own edit is left as it is");
    }

    #[test]
    fn the_limit_hook_and_the_refresh_hook_come_and_go_apart() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 1).unwrap();
        let ch = install_hook(&mut st, Hook::Resume, &data, &file, "aiut --limit-hook", 2).unwrap();
        let after = read(&file);
        assert_eq!(
            after["hooks"]["StopFailure"],
            json!([{"matcher": "rate_limit", "hooks": [{"type": "command", "command": "aiut --limit-hook", "asyncRewake": true, "timeout": RESUME_HOOK_TIMEOUT_SECS}]}])
        );
        for event in ["UserPromptSubmit", "SessionEnd"] {
            let commands: Vec<&str> = after["hooks"][event].as_array().unwrap().iter().map(|g| g["hooks"][0]["command"].as_str().unwrap()).collect();
            assert_eq!(commands, ["aiut --cache-hook", "aiut --limit-hook"], "{event}");
        }
        assert_eq!(after["hooks"]["Stop"].as_array().unwrap().len(), 1, "a turn that ends well is the refresh hook's alone");
        assert!(refresh_hook_in_place(&ch) && refresh_hook_in_place(st.refresh.as_ref().unwrap()));

        // an older record has no event, and is the refresh hook's
        let mut legacy = serde_json::to_value(st.refresh.as_ref().unwrap()).unwrap();
        legacy.as_object_mut().unwrap().remove("event");
        assert_eq!(serde_json::from_value::<RefreshHookChange>(legacy).unwrap(), st.refresh.clone().unwrap());

        assert!(refresh_hook(&mut st, Hook::Resume, &data, "moved --limit-hook").unwrap());
        assert_eq!(read(&file)["hooks"]["StopFailure"][0]["hooks"][0]["command"], "moved --limit-hook");
        assert_eq!(read(&file)["hooks"]["Stop"][0]["hooks"][0]["command"], "aiut --cache-hook");
        assert_eq!(uninstall_refresh_hook(&mut st, &data).unwrap(), RevertOutcome::Restored);
        let left = read(&file);
        assert!(left["hooks"].get("Stop").is_none() && left["hooks"]["UserPromptSubmit"].as_array().unwrap().len() == 1);
        assert_eq!(uninstall_hook(&mut st, Hook::Resume, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"model": "opus"}));
        assert_eq!(st, CaptureState::default());
    }

    #[test]
    fn the_handoff_hook_brings_its_edit_rule_and_takes_only_its_own_away() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus", "permissions": {"allow": ["Bash(ls)"]}}"#));
        let mut st = CaptureState::default();
        let ch = install_hook(&mut st, Hook::Handoff, &data, &file, "aiut --handoff-hook", 1).unwrap();
        let rules = super::super::handoff::permission_rules(&super::super::handoff::dir(&data));
        let after = read(&file);
        for event in ["PostToolUse", "SessionStart", "UserPromptSubmit"] {
            assert_eq!(after["hooks"][event], json!([{"hooks": [{"type": "command", "command": "aiut --handoff-hook", "timeout": 10}]}]), "{event}");
        }
        let mut allow = vec![json!("Bash(ls)")];
        allow.extend(rules.iter().map(|r| json!(r)));
        assert_eq!(after["permissions"]["allow"], Value::Array(allow));
        assert!(refresh_hook_in_place(&ch));

        // a rule the user takes out makes the hook incomplete, so it is put back whole
        let mut doc = after.as_object().unwrap().clone();
        drop_rules(&mut doc, &rules[..1]);
        fs::write(&file, Value::Object(doc).to_string()).unwrap();
        assert!(!refresh_hook_in_place(&ch));

        assert_eq!(uninstall_hook(&mut st, Hook::Handoff, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"model": "opus", "permissions": {"allow": ["Bash(ls)"]}}));
        assert_eq!(st, CaptureState::default());
    }

    #[test]
    fn a_rule_the_user_already_had_stays_after_the_handoff_hook_goes() {
        let rules = super::super::handoff::permission_rules(&super::super::handoff::dir(Path::new("/d/data")));
        let (_d, file, data) = setup(None);
        let rules_here = super::super::handoff::permission_rules(&super::super::handoff::dir(&data));
        assert_ne!(rules, rules_here);
        fs::write(&file, json!({"permissions": {"allow": [rules_here[0]]}}).to_string()).unwrap();
        let mut st = CaptureState::default();
        let ch = install_hook(&mut st, Hook::Handoff, &data, &file, "aiut --handoff-hook", 1).unwrap();
        assert!(ch.allow.is_empty());
        uninstall_hook(&mut st, Hook::Handoff, &data).unwrap();
        assert_eq!(read(&file), json!({"permissions": {"allow": [rules_here[0]]}}));
    }

    #[test]
    fn an_older_handoff_install_loses_the_write_rule_claude_code_never_matched() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        let ch = install_hook(&mut st, Hook::Handoff, &data, &file, "aiut --handoff-hook", 1).unwrap();
        // as an older version recorded and wrote it
        let write = ch.allow[0].replacen("Edit(", "Write(", 1);
        st.handoff = Some(RefreshHookChange { allow: vec![write.clone(), ch.allow[0].clone()], ..ch.clone() });
        let mut doc = read(&file);
        doc["permissions"]["allow"] = json!([write, ch.allow[0]]);
        fs::write(&file, doc.to_string()).unwrap();

        assert!(refresh_hook(&mut st, Hook::Handoff, &data, "aiut --handoff-hook").unwrap());
        assert_eq!(read(&file)["permissions"]["allow"], json!([ch.allow[0]]));
        assert_eq!(st.handoff.as_ref().unwrap().allow, ch.allow);
        assert!(!refresh_hook(&mut st, Hook::Handoff, &data, "aiut --handoff-hook").unwrap());
        assert_eq!(uninstall_hook(&mut st, Hook::Handoff, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"model": "opus"}));
    }

    #[test]
    fn an_older_install_gets_the_prompt_and_end_hooks() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        let ch = install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 1).unwrap();
        // as recorded before the other events were added
        let legacy = RefreshHookChange { also: BTreeMap::new(), ..ch };
        st.refresh = Some(legacy.clone());
        fs::write(&file, json!({"model": "opus", "hooks": {"Stop": [legacy.installed.clone()]}}).to_string()).unwrap();
        assert!(refresh_refresh_hook(&mut st, &data, "aiut --cache-hook").unwrap());
        assert_eq!(read(&file)["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"], "aiut --cache-hook");
        assert!(!refresh_refresh_hook(&mut st, &data, "aiut --cache-hook").unwrap());
        assert_eq!(uninstall_refresh_hook(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert_eq!(read(&file), json!({"model": "opus"}));
    }

    #[test]
    fn a_hook_missing_a_part_is_not_ready_and_adding_it_again_makes_it_whole() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        let ch = install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 1).unwrap();
        fs::write(&file, json!({"model": "opus", "hooks": {"Stop": [ch.installed.clone()]}}).to_string()).unwrap();
        assert!(!refresh_hook_in_place(&ch), "the prompt and end parts were taken out");
        assert!(!refresh_refresh_hook(&mut st, &data, "aiut --cache-hook").unwrap(), "a part the user removed is not put back by itself");
        // adding it again from the app replaces the record cleanly
        uninstall_refresh_hook(&mut st, &data).unwrap();
        let again = install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 2).unwrap();
        assert!(refresh_hook_in_place(&again));
        assert_eq!(read(&file)["hooks"]["Stop"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn our_hook_with_a_timeout_the_user_raised_is_still_ours_and_theirs_in_it_stays() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        let ch = install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 1).unwrap();
        let mut doc = read(&file);
        doc["hooks"]["Stop"][0]["hooks"][0]["timeout"] = json!(7200);
        doc["hooks"]["SessionEnd"][0]["matcher"] = json!("");
        fs::write(&file, doc.to_string()).unwrap();
        assert!(refresh_hook_in_place(&ch), "a raised timeout or a matcher keeps it ours");
        // a hook of the user's own put in our group makes it theirs
        let mut doc = read(&file);
        doc["hooks"]["UserPromptSubmit"][0]["hooks"].as_array_mut().unwrap().push(json!({"type": "command", "command": "~/mine.sh"}));
        fs::write(&file, doc.to_string()).unwrap();
        assert_eq!(uninstall_refresh_hook(&mut st, &data).unwrap(), RevertOutcome::Restored);
        let after = read(&file);
        assert_eq!(after["hooks"]["UserPromptSubmit"][0]["hooks"][1]["command"], "~/mine.sh");
        assert!(after["hooks"].get("Stop").is_none() && after["hooks"].get("SessionEnd").is_none());
    }

    #[test]
    fn an_empty_key_helper_is_no_sign_in_of_its_own() {
        assert!(!own_sign_in(&[json!({"apiKeyHelper": null})]));
        assert!(!own_sign_in(&[json!({"apiKeyHelper": " "})]));
        assert!(own_sign_in(&[json!({"apiKeyHelper": "~/bin/key.sh"})]));
    }

    #[test]
    fn hooks_turned_off_in_the_users_or_managed_settings_are_told() {
        let (_d, file, _data) = setup(Some(r#"{"model": "opus"}"#));
        assert_eq!(hooks_blocked(&file, &[]), None);
        assert_eq!(hooks_blocked(&file, &[json!({"allowManagedHooksOnly": true})]), Some("allowManagedHooksOnly"));
        assert_eq!(hooks_blocked(&file, &[json!({"disableAllHooks": true})]), Some("managedDisableAllHooks"));
        let ranked = [json!({"allowManagedHooksOnly": false, "disableAllHooks": false}), json!({"allowManagedHooksOnly": true, "disableAllHooks": true})];
        assert_eq!(hooks_blocked(&file, &ranked), None, "the first managed source decides");
        let ranked = [json!({"permissions": {}}), json!({"allowManagedHooksOnly": true})];
        assert_eq!(hooks_blocked(&file, &ranked), None, "the others are not read at all");
        let ranked = [json!({"permissions": {}, "managedSourcesBehavior": "merge"}), json!({"allowManagedHooksOnly": true})];
        assert_eq!(hooks_blocked(&file, &ranked), Some("allowManagedHooksOnly"), "unless they are merged");
        assert_eq!(merged(vec![json!({"a": 1, "b": 1}), json!({"b": 2})]), json!({"a": 1, "b": 2}), "a later drop-in wins");
        fs::write(&file, r#"{"disableAllHooks": true}"#).unwrap();
        assert_eq!(hooks_blocked(&file, &[json!({"allowManagedHooksOnly": true})]), Some("disableAllHooks"));
        assert_eq!(hooks_blocked(&file, &[json!({"disableAllHooks": false})]), None, "managed settings win");
        fs::write(&file, r#"{"disableAllHooks": false}"#).unwrap();
        assert_eq!(hooks_blocked(&file, &[]), None);
        fs::remove_file(&file).unwrap();
        assert_eq!(hooks_blocked(&file, &[]), None, "no settings file");
    }

    #[test]
    fn a_moved_app_keeps_the_timeout_and_matcher_the_user_gave_its_hook() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        install_refresh_hook(&mut st, &data, &file, "aiut --cache-hook", 1).unwrap();
        let mut doc = read(&file);
        doc["hooks"]["Stop"][0]["hooks"][0]["timeout"] = json!(7200);
        doc["hooks"]["SessionEnd"][0]["matcher"] = json!("mine");
        fs::write(&file, doc.to_string()).unwrap();
        assert!(refresh_refresh_hook(&mut st, &data, "aiut2 --cache-hook").unwrap());
        let after = read(&file);
        assert_eq!(after["hooks"]["Stop"][0]["hooks"][0]["command"], "aiut2 --cache-hook");
        assert_eq!(after["hooks"]["Stop"][0]["hooks"][0]["timeout"], 7200);
        assert_eq!(after["hooks"]["SessionEnd"][0]["matcher"], "mine");

        // a timeout taken out stays out; an entry of ours added twice gets the new command in both
        let mut doc = read(&file);
        doc["hooks"]["Stop"][0]["hooks"][0].as_object_mut().unwrap().remove("timeout");
        let twice = doc["hooks"]["SessionEnd"][0]["hooks"][0].clone();
        doc["hooks"]["SessionEnd"][0]["hooks"].as_array_mut().unwrap().push(twice);
        fs::write(&file, doc.to_string()).unwrap();
        assert!(refresh_refresh_hook(&mut st, &data, "aiut3 --cache-hook").unwrap());
        let after = read(&file);
        assert!(after["hooks"]["Stop"][0]["hooks"][0].get("timeout").is_none());
        let commands: Vec<&str> = after["hooks"]["SessionEnd"][0]["hooks"].as_array().unwrap().iter().map(|h| h["command"].as_str().unwrap()).collect();
        assert!(commands.iter().all(|c| c.starts_with("aiut3")), "{commands:?}");
        assert_eq!(uninstall_refresh_hook(&mut st, &data).unwrap(), RevertOutcome::Restored);
        assert!(read(&file).get("hooks").is_none());
    }

    #[test]
    fn a_change_made_again_keeps_one_backup() {
        let (_d, file, data) = setup(Some(r#"{"model": "opus"}"#));
        let mut st = CaptureState::default();
        install_statusline(&mut st, &data, &file, "aiut --statusline", 1).unwrap();
        fs::write(&file, r#"{"model": "opus", "statusLine": {"type": "command", "command": "mine"}}"#).unwrap();
        install_statusline(&mut st, &data, &file, "aiut --statusline", 2).unwrap();
        assert_eq!(fs::read_dir(data.join("backups")).unwrap().count(), 1);
    }

    #[test]
    fn otel_in_place_detects_missing_or_edited_entries() {
        let (_d, file, data) = setup(Some(r#"{"env": {"MY_VAR": "1"}}"#));
        let mut st = CaptureState::default();
        let ch = install_otel(&mut st, &data, &file, 43180, "tok", 1).unwrap();
        assert!(otel_in_place(&ch));

        // editing one entry means ours is no longer in place
        let mut doc = read(&file);
        doc["env"]["OTEL_EXPORTER_OTLP_LOGS_ENDPOINT"] = json!("http://127.0.0.1:9999/v1/logs");
        fs::write(&file, doc.to_string()).unwrap();
        assert!(!otel_in_place(&ch));

        // removing an entry also means not in place
        let mut doc = read(&file);
        doc["env"].as_object_mut().unwrap().remove("OTEL_LOGS_EXPORTER");
        fs::write(&file, doc.to_string()).unwrap();
        assert!(!otel_in_place(&ch));

        // deleting settings.json also means not in place
        fs::remove_file(&file).unwrap();
        assert!(!otel_in_place(&ch));
    }

    #[test]
    fn hooks_of_an_unexpected_shape_are_not_replaced() {
        let (_d, file, data) = setup(Some(r#"{"hooks": {"Stop": "x"}}"#));
        let err = install_refresh_hook(&mut CaptureState::default(), &data, &file, "aiut --cache-hook", 1).unwrap_err();
        assert!(matches!(err, SettingsError::Unparseable(_)));
        assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"hooks": {"Stop": "x"}}"#);
        assert!(read_state(&data).unwrap().refresh.is_none());
    }
}
