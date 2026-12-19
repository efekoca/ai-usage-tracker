//! Finds the data sources installed on *this* machine for *this* user. Nothing is hardcoded:
//! roots come from Known Folders (`dirs`), tool-specific environment variables
//! (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `ANTIGRAVITY_APP_DATA_DIR`, `XDG_DATA_HOME`, `OPENCODE_DB`)
//! and user-added paths. MSIX packages expose the same
//! folder under two paths, so files are de-duplicated by their NTFS file id.

use crate::sources::{is_compressed, ParserKind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceId {
    ClaudeCode,
    Cowork,
    ClaudeDesktop,
    Codex,
    ChatgptDesktop,
    Antigravity,
    // one word, as `as_str` writes it; 0.6.0 saved `open_code` in the settings
    #[serde(rename = "opencode", alias = "open_code")]
    OpenCode,
}

impl SourceId {
    pub const ALL: [SourceId; 7] = [
        SourceId::ClaudeCode,
        SourceId::Cowork,
        SourceId::ClaudeDesktop,
        SourceId::Codex,
        SourceId::Antigravity,
        SourceId::OpenCode,
        SourceId::ChatgptDesktop,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SourceId::ClaudeCode => "claude_code",
            SourceId::Cowork => "cowork",
            SourceId::ClaudeDesktop => "claude_desktop",
            SourceId::Codex => "codex",
            SourceId::ChatgptDesktop => "chatgpt_desktop",
            SourceId::Antigravity => "antigravity",
            SourceId::OpenCode => "opencode",
        }
    }
    /// Whether usage can actually be read (ChatGPT desktop is detection-only).
    pub fn supported(self) -> bool {
        !matches!(self, SourceId::ChatgptDesktop)
    }
}

/// Everything discovery needs from the outside world — injectable for tests.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub home: Option<PathBuf>,
    /// `%APPDATA%` (Roaming)
    pub roaming: Option<PathBuf>,
    /// `%LOCALAPPDATA%`
    pub local: Option<PathBuf>,
    pub claude_config_dir: Option<String>,
    pub codex_home: Option<String>,
    pub antigravity_data_dir: Option<String>,
    /// K2 Code / T3 Code home folder (`T3CODE_HOME`), `~/.k2` and `~/.t3` when unset.
    pub t3code_home: Option<String>,
    pub xdg_data_home: Option<String>,
    pub opencode_db: Option<String>,
}

impl Env {
    pub fn from_system() -> Env {
        let var = |k: &str| std::env::var(k).ok().filter(|s| !s.trim().is_empty());
        Env {
            home: dirs::home_dir(),
            roaming: dirs::data_dir(),
            local: dirs::data_local_dir(),
            claude_config_dir: var("CLAUDE_CONFIG_DIR"),
            codex_home: var("CODEX_HOME"),
            antigravity_data_dir: var("ANTIGRAVITY_APP_DATA_DIR"),
            t3code_home: var("T3CODE_HOME"),
            xdg_data_home: var("XDG_DATA_HOME"),
            opencode_db: var("OPENCODE_DB"),
        }
    }
}

/// User-added roots from settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtraPaths {
    #[serde(default)]
    pub claude_config_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub codex_homes: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceStatus {
    pub id: SourceId,
    pub found: bool,
    pub supported: bool,
    pub roots: Vec<PathBuf>,
    pub file_count: usize,
    /// Cowork with no local logs but with cloud sessions: their token counts live on the server.
    pub cloud_only: bool,
}

#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub path: PathBuf,
    pub parser: ParserKind,
    pub source: SourceId,
    /// Stable identity of the underlying file (volume + file index on NTFS).
    pub file_id: String,
}

/// Claude Code config roots: `CLAUDE_CONFIG_DIR` (comma/semicolon separated) or `~/.claude`,
/// plus the legacy `~/.config/claude`, plus user extras and K2/T3 Code managed Claude homes.
pub fn claude_config_roots(env: &Env, extra: &ExtraPaths) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(list) = &env.claude_config_dir {
        // a folder whose name holds a comma (`C:\Users\Doe, John\.claude`) is one root, not two
        if Path::new(list.trim()).is_dir() {
            v.push(PathBuf::from(list.trim()));
        } else {
            v.extend(list.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from));
        }
    } else if let Some(h) = &env.home {
        v.push(h.join(".claude"));
        v.push(h.join(".config").join("claude"));
    }
    v.extend(extra.claude_config_dirs.iter().cloned());
    v.extend(t3_provider_dirs(env, "claudeAgent", "home").into_iter().filter(|p| p.is_dir()));
    unique(v)
}

/// A folder listed twice (an extra that is also the default, or twice in `CLAUDE_CONFIG_DIR`)
/// is one root.
fn unique(v: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::with_capacity(v.len());
    for p in v {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

pub fn codex_homes(env: &Env, extra: &ExtraPaths) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(h) = &env.codex_home {
        v.push(PathBuf::from(h));
    } else if let Some(h) = &env.home {
        v.push(h.join(".codex"));
    }
    v.extend(extra.codex_homes.iter().cloned());
    let mut v = unique(v);
    // K2/T3 Code's Codex shadow homes normally link `sessions` and `archived_sessions` into the
    // shared Codex home; include one only when it holds a session folder not already covered.
    let mut covered: HashSet<PathBuf> = v
        .iter()
        .flat_map(|h| ["sessions", "archived_sessions"].into_iter().filter_map(|sub| std::fs::canonicalize(h.join(sub)).ok()))
        .collect();
    for dir in t3_provider_dirs(env, "codex", "shadow") {
        let targets: Vec<PathBuf> = ["sessions", "archived_sessions"]
            .into_iter()
            .filter_map(|sub| std::fs::canonicalize(dir.join(sub)).ok())
            .filter(|p| p.is_dir())
            .collect();
        if targets.iter().any(|t| !covered.contains(t)) {
            covered.extend(targets);
            v.push(dir);
        }
    }
    v
}

/// `%APPDATA%\Claude` and the MSIX-virtualised `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude`.
pub fn claude_desktop_dirs(env: &Env) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(r) = &env.roaming {
        v.push(r.join("Claude"));
    }
    if let Some(l) = &env.local {
        for pkg in packages_matching(l, "Claude_") {
            v.push(pkg.join("LocalCache").join("Roaming").join("Claude"));
        }
    }
    v
}

fn packages_matching(local: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(local.join("Packages")) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Only shows the app is installed: nothing in its folders is read, on any system.
fn chatgpt_desktop_dirs(env: &Env) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(l) = &env.local {
        v.extend(packages_matching(l, "OpenAI.ChatGPT"));
        v.push(l.join("Programs").join("ChatGPT"));
    }
    if let Some(r) = &env.roaming {
        v.push(r.join("ChatGPT"));
        // `~/Library/Application Support/com.openai.chat` on macOS
        v.push(r.join("com.openai.chat"));
    }
    v
}

/// Data folders of the Antigravity 2.0 app, IDE and CLI under `~/.gemini`, of agy run over ACP by
/// another app (`antigravity-acp`), of each Antigravity instance K2/T3 Code runs, plus
/// `ANTIGRAVITY_APP_DATA_DIR`. Other `antigravity*` folders are left alone: Antigravity keeps
/// backups there (`antigravity-backup`).
pub fn antigravity_dirs(env: &Env) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(gemini) = env.home.as_ref().map(|h| h.join(".gemini")) {
        for name in ["antigravity", "antigravity-ide", "antigravity-cli", "antigravity-acp"] {
            v.push(gemini.join(name));
        }
        if let Some(d) = &env.antigravity_data_dir {
            let p = if Path::new(d).is_absolute() { PathBuf::from(d) } else { gemini.join(d) };
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v.extend(t3_provider_dirs(env, "antigravity", "antigravity-acp"));
    unique(v)
}

/// K2 Code and T3 Code homes: `T3CODE_HOME` when set, else `~/.k2` and `~/.t3`.
fn t3code_homes(env: &Env) -> Vec<PathBuf> {
    if let Some(h) = &env.t3code_home {
        vec![PathBuf::from(h)]
    } else if let Some(h) = &env.home {
        vec![h.join(".k2"), h.join(".t3")]
    } else {
        Vec::new()
    }
}

/// Parent directories holding K2/T3 Code provider instances for `driver`:
/// `<home>/{userdata,dev}/providers/<driver>`.
pub fn t3_provider_parents(env: &Env, driver: &str) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for base in t3code_homes(env) {
        for state in ["userdata", "dev"] {
            v.push(base.join(state).join("providers").join(driver));
        }
    }
    unique(v)
}

/// Provider instance folders K2/T3 Code manages:
/// `<home>/{userdata,dev}/providers/<driver>/<instance>/<leaf>`.
pub fn t3_provider_dirs(env: &Env, driver: &str, leaf: &str) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for parent in t3_provider_parents(env, driver) {
        let Ok(rd) = std::fs::read_dir(parent) else { continue };
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            v.push(e.path().join(leaf));
        }
    }
    v.sort();
    unique(v)
}

/// Whether a K2/T3 Code home folder (`~/.k2`, `~/.t3`, or a custom `T3CODE_HOME`) belongs to
/// K2 Code or T3 Code. Checks alphanumeric tokens in the folder name (and its immediate parent
/// when neutral) so names like `work2` never false-match.
pub fn host_client_from_home(home: &Path) -> &'static str {
    for dir in [Some(home), home.parent()].into_iter().flatten() {
        let Some(name) = dir.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()) else {
            continue;
        };
        let (mut k2, mut t3) = (false, false);
        for tok in name.split(|c: char| !c.is_ascii_alphanumeric()) {
            k2 |= matches!(tok, "k2" | "k2code" | "k2dev" | "k2home");
            t3 |= matches!(tok, "t3" | "t3code" | "t3dev" | "t3home");
        }
        if k2 != t3 {
            return if k2 { "k2-code" } else { "t3-code" };
        }
    }
    "t3-code"
}

/// Identifies K2 Code or T3 Code from a path at or inside a managed provider folder:
/// `<home>/{userdata,dev}/providers/<driver>/<instance>/<leaf>[/...]`.
pub fn managed_host_client(path: &Path, driver: &str, leaf: &str) -> Option<&'static str> {
    let eq = |p: &Path, want: &str| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(want));
    for dir in path.ancestors() {
        if !eq(dir, leaf) {
            continue;
        }
        let Some(instance) = dir.parent() else { continue };
        let Some(drv) = instance.parent() else { continue };
        let Some(providers) = drv.parent() else { continue };
        let Some(state) = providers.parent() else { continue };
        if eq(drv, driver) && eq(providers, "providers") && (eq(state, "userdata") || eq(state, "dev")) {
            return Some(state.parent().map_or("t3-code", host_client_from_home));
        }
    }
    None
}

/// OpenCode's data folder: `$XDG_DATA_HOME/opencode`, else `~/.local/share/opencode` on every
/// system (it does not use the Windows folders). An app started from the Dock or Start menu may
/// not see the shell's `XDG_DATA_HOME`, so the default folder is always checked too.
pub fn opencode_dirs(env: &Env) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(x) = env.xdg_data_home.as_deref().filter(|x| Path::new(x).is_absolute()) {
        v.push(Path::new(x).join("opencode"));
    }
    if let Some(h) = &env.home {
        let p = h.join(".local").join("share").join("opencode");
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// `opencode.db`, plus `opencode-<channel>.db` of other release channels and `OPENCODE_DB`
/// (absolute, or relative to the data folder).
fn opencode_dbs(env: &Env) -> Vec<PathBuf> {
    let dirs = opencode_dirs(env);
    let mut v = Vec::new();
    for d in &dirs {
        for p in files_with_ext(d, "db") {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name == "opencode.db" || name.starts_with("opencode-") {
                v.push(p);
            }
        }
    }
    v.extend(opencode_custom_dbs(env).into_iter().filter(|p| p.is_file()));
    v
}

/// Where `OPENCODE_DB` points (absolute, or in each data folder), whether or not the file is there
/// yet, so a database made later is watched too.
pub fn opencode_custom_dbs(env: &Env) -> Vec<PathBuf> {
    let Some(db) = env.opencode_db.as_deref().filter(|d| *d != ":memory:") else { return Vec::new() };
    let given = Path::new(db);
    if given.is_absolute() { vec![given.to_path_buf()] } else { opencode_dirs(env).iter().map(|d| d.join(given)).collect() }
}

/// When a SQLite database was last written: the file itself or its write-ahead log.
fn last_write(db: &Path) -> std::time::SystemTime {
    let at = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    at(db).max(at(Path::new(&wal)))
}

fn files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> =
        rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|x| x == ext)).collect();
    v.sort();
    v
}

/// Past the deepest layout a tool writes (Claude Code's `<project>/<session>/subagents/workflows/<run>/<agent>.jsonl`).
const MAX_DEPTH: usize = 10;

/// Files under `dir`, through links too: a log or folder kept elsewhere behind a link is read like
/// one in place. walkdir skips a link back into the walk (a loop), and a link to a folder holding
/// `dir` (the home folder, the drive) is not followed, so no link takes the walk over the disk.
fn files_under(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let held: Vec<PathBuf> = dir.ancestors().filter_map(|a| std::fs::canonicalize(a).ok()).collect();
    let outward = move |e: &walkdir::DirEntry| {
        e.depth() > 0 && e.path_is_symlink() && e.file_type().is_dir() && std::fs::canonicalize(e.path()).is_ok_and(|t| held.iter().any(|h| h.starts_with(&t)))
    };
    WalkDir::new(dir)
        .follow_links(true)
        .max_depth(MAX_DEPTH)
        .into_iter()
        .filter_entry(move |e| !outward(e))
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
}

fn jsonl_under(dir: &Path) -> impl Iterator<Item = PathBuf> {
    files_under(dir).filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
}

/// Codex rollouts, plain or compressed. While Codex compresses one, both copies exist and the
/// plain one, which is complete, is read.
fn rollouts_under(dir: &Path) -> Vec<PathBuf> {
    let files: Vec<PathBuf> = files_under(dir)
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl") || (is_compressed(p) && p.with_extension("").extension().is_some_and(|x| x == "jsonl")))
        .collect();
    let plain: HashSet<PathBuf> = files.iter().filter(|p| !is_compressed(p)).cloned().collect();
    files.into_iter().filter(|p| !is_compressed(p) || !plain.contains(&p.with_extension(""))).collect()
}

/// Lists every file to ingest for the enabled sources, de-duplicated by physical file identity.
pub fn enumerate_files(env: &Env, extra: &ExtraPaths, enabled: &HashSet<SourceId>) -> Vec<DiscoveredFile> {
    let mut candidates: Vec<(PathBuf, ParserKind, SourceId)> = Vec::new();

    if enabled.contains(&SourceId::ClaudeCode) {
        for root in claude_config_roots(env, extra) {
            for p in jsonl_under(&root.join("projects")) {
                candidates.push((p, ParserKind::ClaudeCodeJsonl, SourceId::ClaudeCode));
            }
        }
    }
    let desktop = claude_desktop_dirs(env);
    if enabled.contains(&SourceId::Cowork) {
        for d in &desktop {
            let base = d.join("local-agent-mode-sessions");
            for e in WalkDir::new(&base).max_depth(4).into_iter().filter_map(Result::ok) {
                let name = e.file_name().to_string_lossy();
                if e.file_type().is_dir() && name == ".claude" {
                    for p in jsonl_under(&e.path().join("projects")) {
                        candidates.push((p, ParserKind::CoworkJsonl, SourceId::Cowork));
                    }
                } else if e.file_type().is_file() && name == "audit.jsonl" {
                    candidates.push((e.into_path(), ParserKind::CoworkAudit, SourceId::Cowork));
                }
            }
        }
    }
    if enabled.contains(&SourceId::ClaudeDesktop) {
        for d in &desktop {
            let p = d.join("plan-usage-history.json");
            if p.is_file() {
                candidates.push((p, ParserKind::ClaudePlanHistory, SourceId::ClaudeDesktop));
            }
            // <account>/<organisation>/local_<id>.json: which account ran each Code-tab session
            for e in WalkDir::new(d.join("claude-code-sessions")).min_depth(3).max_depth(3).into_iter().filter_map(Result::ok) {
                let name = e.file_name().to_string_lossy();
                if e.file_type().is_file() && name.starts_with("local_") && name.ends_with(".json") {
                    candidates.push((e.into_path(), ParserKind::ClaudeDesktopSession, SourceId::ClaudeDesktop));
                }
            }
        }
    }
    if enabled.contains(&SourceId::Codex) {
        for home in codex_homes(env, extra) {
            for sub in ["sessions", "archived_sessions"] {
                for p in rollouts_under(&home.join(sub)) {
                    candidates.push((p, ParserKind::CodexRollout, SourceId::Codex));
                }
            }
        }
    }

    if enabled.contains(&SourceId::Antigravity) {
        // a conversation copied into another surface keeps its id: only the copy written last is
        // read, so one that goes on in its new place is followed (its steps merge by key)
        let mut newest: Vec<(std::ffi::OsString, std::time::SystemTime, PathBuf)> = Vec::new();
        for dir in antigravity_dirs(env) {
            for p in files_with_ext(&dir.join("conversations"), "db") {
                let Some(id) = p.file_stem().map(|s| s.to_ascii_lowercase()) else { continue };
                let written = last_write(&p);
                match newest.iter_mut().find(|n| n.0 == id) {
                    Some(n) if written > n.1 => (n.1, n.2) = (written, p),
                    Some(_) => {}
                    None => newest.push((id, written, p)),
                }
            }
        }
        candidates.extend(newest.into_iter().map(|(_, _, p)| (p, ParserKind::AntigravityDb, SourceId::Antigravity)));
        // after the conversations, so links written meanwhile reach the rows read in the same pass
        for dir in antigravity_dirs(env) {
            let summary = dir.join("conversation_summaries.db");
            if summary.is_file() {
                candidates.push((summary, ParserKind::AntigravitySummary, SourceId::Antigravity));
            }
        }
    }

    if enabled.contains(&SourceId::OpenCode) {
        for p in opencode_dbs(env) {
            candidates.push((p, ParserKind::OpenCodeDb, SourceId::OpenCode));
        }
    }

    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(candidates.len());
    for (path, parser, source) in candidates {
        let id = file_identity(&path);
        if seen.insert(id.clone()) {
            out.push(DiscoveredFile { path, parser, source, file_id: id });
        }
    }
    out
}

/// The name a file is kept and reported under: the Claude desktop app names its session folders
/// after account ids, which become digests like every account id.
pub fn file_key(path: &Path) -> String {
    let named = |c: &Component| matches!(c, Component::Normal(n) if *n == "claude-code-sessions" || *n == "local-agent-mode-sessions");
    if !path.components().any(|c| named(&c)) {
        return path.to_string_lossy().into_owned();
    }
    let (mut out, mut hide) = (PathBuf::new(), 0);
    for c in path.components() {
        if hide > 0 {
            hide -= 1;
            out.push(crate::model::account_digest(&c.as_os_str().to_string_lossy()));
        } else {
            out.push(c);
        }
        if named(&c) {
            hide = 2;
        }
    }
    out.to_string_lossy().into_owned()
}

/// Physical identity of a file; falls back to the lower-cased name it is kept under.
pub fn file_identity(path: &Path) -> String {
    match file_id::get_file_id(path) {
        Ok(id) => format!("{id:?}"),
        Err(_) => format!("path:{}", file_key(path).to_lowercase()),
    }
}

/// Onboarding view: which tools exist on this machine, regardless of enabled state.
pub fn detect(env: &Env, extra: &ExtraPaths) -> Vec<SourceStatus> {
    let all: HashSet<SourceId> = SourceId::ALL.into_iter().collect();
    let files = enumerate_files(env, extra, &all);
    // Antigravity's summary DB is read beside the conversations, not counted as one
    let count = |s: SourceId| files.iter().filter(|f| f.source == s && f.parser != ParserKind::AntigravitySummary).count();
    let existing = |v: Vec<PathBuf>| v.into_iter().filter(|p| p.exists()).collect::<Vec<_>>();
    let desktop = existing(claude_desktop_dirs(env));

    SourceId::ALL
        .into_iter()
        .map(|id| {
            let roots = match id {
                SourceId::ClaudeCode => existing(claude_config_roots(env, extra)),
                SourceId::Cowork => existing(desktop.iter().map(|d| d.join("local-agent-mode-sessions")).collect()),
                SourceId::ClaudeDesktop => desktop.clone(),
                SourceId::Codex => existing(codex_homes(env, extra)),
                SourceId::ChatgptDesktop => existing(chatgpt_desktop_dirs(env)),
                SourceId::Antigravity => existing(antigravity_dirs(env)),
                // `OPENCODE_DB` can name a database outside the data folder
                SourceId::OpenCode => {
                    let mut roots = existing(opencode_dirs(env));
                    roots.extend(files.iter().filter(|f| f.source == id).filter_map(|f| f.path.parent().map(Path::to_path_buf)));
                    unique(roots)
                }
            };
            let file_count = count(id);
            // A tool counts as found if its data directory exists, even with no usage yet.
            let found = !roots.is_empty();
            let cloud_only = id == SourceId::Cowork && file_count == 0 && roots.iter().any(|r| has_cloud_sessions(r));
            SourceStatus { id, found, supported: id.supported(), roots, file_count, cloud_only }
        })
        .collect()
}

/// The desktop app lists cloud Cowork sessions in `<org>/<user>/remote-session-spaces.json`.
fn has_cloud_sessions(sessions_dir: &Path) -> bool {
    WalkDir::new(sessions_dir)
        .max_depth(3)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && e.file_name() == "remote-session-spaces.json")
        .any(|e| {
            let Ok(text) = std::fs::read_to_string(e.path()) else { return false };
            serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.get("entries")?.as_array().map(|a| !a.is_empty()))
                .unwrap_or(false)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_reach_the_ui_and_settings_under_their_own_names() {
        for s in SourceId::ALL {
            let json = serde_json::to_string(&s).unwrap();
            assert_eq!(json, format!("\"{}\"", s.as_str()));
            assert_eq!(serde_json::from_str::<SourceId>(&json).unwrap(), s);
        }
        assert_eq!(serde_json::from_str::<SourceId>("\"open_code\"").unwrap(), SourceId::OpenCode, "saved by 0.6.0");
    }

    #[test]
    fn a_folder_listed_twice_is_one_root() {
        let env = Env { home: Some(PathBuf::from("/home/u")), roaming: None, local: None, claude_config_dir: None, codex_home: None, antigravity_data_dir: None, t3code_home: None, xdg_data_home: None, opencode_db: None };
        let extra = ExtraPaths { claude_config_dirs: vec![PathBuf::from("/home/u/.claude/"), PathBuf::from("/x")], codex_homes: vec![PathBuf::from("/home/u/.codex")] };
        assert_eq!(claude_config_roots(&env, &extra), [PathBuf::from("/home/u/.claude"), PathBuf::from("/home/u/.config/claude"), PathBuf::from("/x")]);
        assert_eq!(codex_homes(&env, &extra), [PathBuf::from("/home/u/.codex")]);
        let twice = Env { claude_config_dir: Some("/a,/b,/a".into()), ..env };
        assert_eq!(claude_config_roots(&twice, &ExtraPaths::default()), [PathBuf::from("/a"), PathBuf::from("/b")]);
    }

    #[test]
    fn the_chatgpt_app_is_found_in_its_macos_folder() {
        let dir = tempfile::tempdir().unwrap();
        let roaming = dir.path().join("Library").join("Application Support");
        std::fs::create_dir_all(roaming.join("com.openai.chat")).unwrap();
        let env = Env { home: Some(dir.path().to_owned()), roaming: Some(roaming), ..Default::default() };
        let chatgpt = detect(&env, &ExtraPaths::default()).into_iter().find(|s| s.id == SourceId::ChatgptDesktop).unwrap();
        assert!(chatgpt.found && !chatgpt.supported);
        assert_eq!(chatgpt.file_count, 0, "nothing in it is read");
    }

    #[cfg(unix)]
    #[test]
    fn logs_behind_links_are_read_once_without_following_links_out_of_the_folder() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let (home, elsewhere) = (dir.path().join("home"), dir.path().join("disk"));
        let write = |p: PathBuf| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "{}\n").unwrap();
        };
        // the whole projects folder, one project, one log and a Codex year kept on another disk
        let projects = elsewhere.join("projects");
        write(projects.join("-p1").join("s1.jsonl"));
        write(elsewhere.join("p2").join("s2.jsonl"));
        write(elsewhere.join("p2").join("s2").join("subagents").join("agent-a.jsonl"));
        write(elsewhere.join("s3.jsonl"));
        write(elsewhere.join("2026").join("09").join("01").join("rollout-2026-09-01T10-00-00-x.jsonl"));
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        symlink(&projects, home.join(".claude").join("projects")).unwrap();
        symlink(elsewhere.join("p2"), projects.join("-p2")).unwrap();
        symlink(elsewhere.join("s3.jsonl"), projects.join("-p1").join("s3.jsonl")).unwrap();
        // a loop, and links out to folders that hold the projects: not followed
        symlink(&projects, projects.join("-p1").join("loop")).unwrap();
        symlink(&home, projects.join("-home")).unwrap();
        symlink(dir.path(), projects.join("-root")).unwrap();
        std::fs::create_dir_all(home.join(".codex").join("sessions")).unwrap();
        symlink(elsewhere.join("2026"), home.join(".codex").join("sessions").join("2026")).unwrap();

        let env = Env { home: Some(home.clone()), ..Default::default() };
        let enabled: HashSet<SourceId> = [SourceId::ClaudeCode, SourceId::Codex].into_iter().collect();
        let mut found: Vec<String> = enumerate_files(&env, &ExtraPaths::default(), &enabled)
            .iter()
            .map(|f| f.path.strip_prefix(&home).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                ".claude/projects/-p1/s1.jsonl",
                ".claude/projects/-p1/s3.jsonl",
                ".claude/projects/-p2/s2.jsonl",
                ".claude/projects/-p2/s2/subagents/agent-a.jsonl",
                ".codex/sessions/2026/09/01/rollout-2026-09-01T10-00-00-x.jsonl",
            ]
        );
    }

    #[test]
    fn k2_and_t3_managed_claude_and_separate_codex_homes_are_discovered() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_owned();
        let write = |p: PathBuf| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "{}\n").unwrap();
        };
        // managed Claude homes in both ~/.k2 (userdata & dev) and ~/.t3
        let k2_claude = home.join(".k2/userdata/providers/claudeAgent/claudeAgent_1/home");
        let k2_dev_claude = home.join(".k2/dev/providers/claudeAgent/claudeAgent_2/home");
        let t3_claude = home.join(".t3/userdata/providers/claudeAgent/claudeAgent_3/home");
        write(k2_claude.join("projects/-p/s1.jsonl"));
        write(k2_dev_claude.join("projects/-p/s2.jsonl"));
        write(t3_claude.join("projects/-p/s3.jsonl"));
        // a Codex shadow home with its own sessions directory is discovered
        let k2_codex = home.join(".k2/userdata/providers/codex/codex_1/shadow");
        write(k2_codex.join("sessions/2026/12/20/rollout-2026-12-20T00-00-00-a.jsonl"));
        #[cfg(unix)]
        {
            // a Codex shadow home linked to ~/.codex/sessions is already covered by ~/.codex
            std::fs::create_dir_all(home.join(".codex/sessions")).unwrap();
            let linked = home.join(".k2/userdata/providers/codex/codex_linked/shadow");
            std::fs::create_dir_all(&linked).unwrap();
            std::os::unix::fs::symlink(home.join(".codex/sessions"), linked.join("sessions")).unwrap();
        }

        let env = Env { home: Some(home.clone()), ..Default::default() };
        let claude = claude_config_roots(&env, &ExtraPaths::default());
        assert!(claude.contains(&k2_claude) && claude.contains(&k2_dev_claude) && claude.contains(&t3_claude), "{claude:?}");
        let codex = codex_homes(&env, &ExtraPaths::default());
        assert!(codex.contains(&k2_codex), "{codex:?}");
        assert!(!codex.iter().any(|p| p.to_string_lossy().contains("codex_linked")), "linked shadow is already covered: {codex:?}");

        let enabled: HashSet<SourceId> = [SourceId::ClaudeCode, SourceId::Codex].into_iter().collect();
        let files = enumerate_files(&env, &ExtraPaths::default(), &enabled);
        assert_eq!(files.len(), 4);

        // T3CODE_HOME replaces both ~/.k2 and ~/.t3
        let custom = dir.path().join("custom-k2");
        let moved_claude = custom.join("userdata/providers/claudeAgent/claudeAgent_9/home");
        write(moved_claude.join("projects/-p/s9.jsonl"));
        let moved_env = Env { t3code_home: Some(custom.to_string_lossy().into_owned()), ..env };
        let moved_roots = claude_config_roots(&moved_env, &ExtraPaths::default());
        assert!(moved_roots.contains(&moved_claude));
        assert!(!moved_roots.contains(&k2_claude) && !moved_roots.contains(&t3_claude));
    }

    #[test]
    fn managed_host_client_distinguishes_k2_and_t3_homes_safely() {
        assert_eq!(host_client_from_home(Path::new("/h/.k2")), "k2-code");
        assert_eq!(host_client_from_home(Path::new("/h/.t3")), "t3-code");
        assert_eq!(host_client_from_home(Path::new("/h/custom-k2")), "k2-code");
        assert_eq!(host_client_from_home(Path::new("/h/K2 Code")), "k2-code");
        assert_eq!(host_client_from_home(Path::new("/h/k2code")), "k2-code");
        assert_eq!(host_client_from_home(Path::new("/h/k2-code/state")), "k2-code");
        assert_eq!(host_client_from_home(Path::new("/h/t3 home")), "t3-code");
        assert_eq!(host_client_from_home(Path::new("/h/work2")), "t3-code", "does not false-match suffix k2");
        assert_eq!(host_client_from_home(Path::new("/h/.k2/worktrees/.t3")), "t3-code", "home name beats parent");

        assert_eq!(
            managed_host_client(Path::new("/h/.k2/userdata/providers/claudeAgent/c1/home/projects/-p/s.jsonl"), "claudeAgent", "home"),
            Some("k2-code")
        );
        assert_eq!(
            managed_host_client(Path::new("/h/.t3/dev/providers/codex/x/shadow/sessions/r.jsonl"), "codex", "shadow"),
            Some("t3-code")
        );
        assert_eq!(
            managed_host_client(Path::new("/h/custom-k2/userdata/providers/antigravity/a/antigravity-acp"), "antigravity", "antigravity-acp"),
            Some("k2-code")
        );
        assert_eq!(managed_host_client(Path::new("/h/.claude/projects/-p/s.jsonl"), "claudeAgent", "home"), None);
    }
}
