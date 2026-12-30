//! Google Antigravity conversation databases (`~/.gemini/<surface>/conversations/<id>.db`).
//! The Antigravity 2.0 app, the IDE and the `agy` CLI run the same agent engine and each keeps
//! its own data folder: `antigravity`, `antigravity-ide`, `antigravity-cli`, and `antigravity-acp`
//! when another app runs agy over ACP. K2 Code and T3 Code give each of their Antigravity
//! instances a home of its own (`GEMINI_HOME`) under `~/.k2` or `~/.t3`.
//!
//! Format notes (SQLite in WAL mode, protobuf blobs):
//! * `gen_metadata(idx, data)`: one row per model generation. `data.1` holds `4` = usage summed
//!   over the generation's API calls (`1` model enum, `2` uncached input, `3` output, `4` cache
//!   write, `5` cache read, `6` API provider, `9` thinking, `10` response, `11`/`12`/`7` request
//!   ids), `17.2` = each call's own usage, `3` = model enum, `19` = model id, `21` = the model's
//!   label (`Gemini 4 Neon (High)`), `20` = `{key, value}` pairs incl. `last_step_index`.
//!   Generations that failed before the model answered carry no usage and are skipped.
//! * `steps(idx, status, metadata, error_details)`: `metadata.1` = creation timestamp,
//!   `metadata.4` = the tool call a tool step runs (`1` call id, `2` tool name). A generation
//!   writes step `last_step_index + 1`. A step can hold a request's usage too: `metadata.9` like
//!   a generation's `4`, `28.2` its calls, `8` when it ended, `24` its model (`1` enum, `12` id,
//!   `8` label). Most repeat a generation's call; the others are requests only the step records.
//! * `trajectory_metadata_blob.data`: `1` = workspace (`1` URI, `4` git branch), `2` = creation
//!   time, `7` = workspace URI.
//! * `<surface>/conversation_summaries.db` names a subagent's parent conversation and agent.
//!
//! The live database is never opened: it is copied with its WAL to a private temporary folder
//! and read there, so Antigravity's files are not touched or locked.

use super::{ParseOutput, SubagentLink};
use crate::model::{Accuracy, Tokens, Tool, ToolCall, UsageEvent};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const SOURCE: &str = "antigravity_db";

/// Step statuses that end a tool call successfully; anything with error details failed.
const STEP_DONE: i64 = 3;
const STEP_FAILED: [i64; 2] = [6, 7];

#[derive(Clone, Copy)]
enum Val<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    Fixed,
}

/// Protobuf wire-format fields of one message; stops at the first malformed byte.
struct Fields<'a> {
    buf: &'a [u8],
    pos: usize,
}

fn fields(buf: &[u8]) -> Fields<'_> {
    Fields { buf, pos: 0 }
}

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.buf.get(self.pos)?;
            self.pos += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Val<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let item = (|| {
            let key = self.varint()?;
            let (field, wire) = (key >> 3, key & 7);
            let val = match wire {
                0 => Val::Int(self.varint()?),
                1 | 5 => {
                    let n = if wire == 1 { 8 } else { 4 };
                    self.buf.get(self.pos..self.pos + n)?;
                    self.pos += n;
                    Val::Fixed
                }
                2 => {
                    let n = usize::try_from(self.varint()?).ok()?;
                    let b = self.buf.get(self.pos..self.pos.checked_add(n)?)?;
                    self.pos += n;
                    Val::Bytes(b)
                }
                _ => return None,
            };
            (field != 0).then_some((field, val))
        })();
        if item.is_none() {
            self.pos = self.buf.len();
        }
        item
    }
}

fn int(buf: &[u8], field: u64) -> Option<u64> {
    fields(buf).find_map(|(f, v)| match v {
        Val::Int(n) if f == field => Some(n),
        _ => None,
    })
}

fn msgs(buf: &[u8], field: u64) -> impl Iterator<Item = &[u8]> {
    fields(buf).filter_map(move |(f, v)| match v {
        Val::Bytes(b) if f == field => Some(b),
        _ => None,
    })
}

fn msg(buf: &[u8], field: u64) -> Option<&[u8]> {
    msgs(buf, field).next()
}

fn text(buf: &[u8], field: u64) -> Option<String> {
    msg(buf, field).and_then(|b| std::str::from_utf8(b).ok()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// More tokens than any real request has; a larger count means a damaged record.
const MAX_COUNT: u64 = 1_000_000_000_000;

/// `google.protobuf.Timestamp` → epoch milliseconds; `None` outside 1970–3000.
fn timestamp_ms(buf: &[u8]) -> Option<i64> {
    let secs = int(buf, 1).filter(|&s| s <= crate::model::MAX_EPOCH_SECS as u64)? as i64;
    let nanos = int(buf, 2).unwrap_or(0).min(999_999_999) as i64;
    Some(secs * 1000 + nanos / 1_000_000)
}

/// `None` when a count is too large to be real.
fn usage_tokens(u: &[u8]) -> Option<Tokens> {
    let counts = [2, 3, 4, 5, 9, 10].map(|f| int(u, f).unwrap_or(0));
    if counts.iter().any(|&c| c > MAX_COUNT) {
        return None;
    }
    let [input, output, cache_write, cache_read, thinking, response] = counts;
    Some(Tokens { input, cache_read, cache_write, cache_write_1h: 0, output: output.max(thinking + response), reasoning: thinking })
}

/// A request's tokens and the largest prompt one of its calls sent; `None` when a count is too
/// large to be real.
fn request_tokens(usage: &[u8], calls: &[&[u8]]) -> Option<(Tokens, u64)> {
    let tokens = usage_tokens(usage)?;
    if calls.iter().any(|c| usage_tokens(c).is_none()) {
        return None;
    }
    // every count is below MAX_COUNT here, so these sums cannot overflow
    let prompt = |u: &[u8]| int(u, 2).unwrap_or(0) + int(u, 4).unwrap_or(0) + int(u, 5).unwrap_or(0);
    // a retried request sums its calls; the long-context tier depends on one call's prompt
    Some((tokens, calls.iter().map(|c| prompt(c)).max().unwrap_or_else(|| prompt(usage))))
}

fn request_ids(usage: &[u8]) -> impl Iterator<Item = (u64, String)> + '_ {
    [11, 12, 7].into_iter().filter_map(|f| text(usage, f).map(|id| (f, id)))
}

/// `Gemini 4 Neon (XHigh)` → `gemini-4-neon-xhigh`, `Gemini Neon (XHigh)` → `gemini-4-neon-xhigh`,
/// `Claude 4.6 Opus (Thinking)` → `claude-opus-4-6-thinking`; `None` for a label that names no
/// model, like `Auto`.
fn label_model(label: &str) -> Option<String> {
    let mut s = label.trim().to_lowercase();
    if s.ends_with(')')
        && let Some(open) = s.rfind('(')
        && !s[open + 1..s.len() - 1].contains(')')
    {
        s = format!("{}-{}", s[..open].trim_end(), &s[open + 1..s.len() - 1]);
    }
    let mut s = s.split_whitespace().collect::<Vec<_>>().join("-");
    if let Some(rest) = s.strip_prefix("gemini-")
        && ["neon", "carbon", "argon", "hydrogen", "helium"]
            .into_iter()
            .any(|e| rest == e || rest.strip_prefix(e).is_some_and(|t| t.starts_with('-')))
    {
        s = format!("gemini-4-{rest}");
    }
    if let Some(rest) = s.strip_prefix("claude-") {
        let (version, family) = rest.split_once('-').unwrap_or((rest, ""));
        let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
        let versioned = version.split_once('.').map_or(number(version), |(a, b)| number(a) && number(b));
        if versioned && let Some(f) = ["sonnet", "opus", "haiku"].into_iter().find(|f| family.starts_with(f)) {
            s = format!("claude-{f}-{version}{}", &family[f.len()..]);
        }
        s = s.replace('.', "-");
    }
    let after = |p: &str| s.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    // routers that pick a model per request
    let routed = s.strip_prefix("gemini-3-flash-").is_some_and(|r| ["a", "b", "agent", "agent-a", "agent-b"].contains(&r));
    let named = after("gemini-") || ["claude-sonnet-", "claude-opus-", "claude-haiku-"].into_iter().any(after) || s.starts_with("gpt-");
    (named && !routed).then_some(s)
}

/// What a record says about its model: the enum, the served id and the label as an id.
struct Model {
    code: Option<u64>,
    id: Option<String>,
    label: Option<String>,
}

impl Model {
    fn of(usage: &[u8], code: Option<u64>, id: Option<String>, label: Option<String>) -> Model {
        Model { code: int(usage, 1).or(code), id, label: label.as_deref().and_then(label_model) }
    }
}

/// The name each model enum has in one database; `None` once two records disagree. A served id
/// outranks a label.
#[derive(Default)]
struct Names {
    ids: HashMap<u64, Option<String>>,
    labels: HashMap<u64, Option<String>>,
}

impl Names {
    fn learn(&mut self, m: &Model) {
        let Some(code) = m.code else { return };
        for (names, name) in [(&mut self.ids, &m.id), (&mut self.labels, &m.label)] {
            if let Some(name) = name {
                let known = names.entry(code).or_insert_with(|| Some(name.clone()));
                if known.as_ref() != Some(name) {
                    *known = None;
                }
            }
        }
    }

    fn get(&self, code: u64) -> Option<&str> {
        match self.ids.get(&code) {
            Some(id) => id.as_deref(),
            None => self.labels.get(&code)?.as_deref(),
        }
    }
}

/// A request read from either table, named once every row of the database is known.
struct Request {
    key: String,
    ts_ms: i64,
    tokens: Tokens,
    request_input: u64,
    model: Model,
}

/// `file:///c%3A/Users/x` → `c:\Users\x`; `file:///home/x` → `/home/x`.
pub fn file_uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8(out).ok()?;
    // a host part (`file://server/share`) is a UNC path
    let path = match path.strip_prefix('/') {
        Some(p) if p.len() >= 2 && p.as_bytes()[0].is_ascii_alphabetic() && p.as_bytes()[1] == b':' => p.replace('/', "\\"),
        Some(_) => path,
        None => format!("//{path}"),
    };
    let trimmed = path.trim_end_matches(['/', '\\']).to_owned();
    (!trimmed.is_empty()).then(|| if trimmed.ends_with(':') { path } else { trimmed })
}

const SNAPSHOT_PREFIX: &str = "ai-usage-tracker-ag-";

/// A private copy of a live SQLite database and its WAL, removed when dropped. The folder gets a
/// random name, is created exclusively and is readable only by this user, so nothing another
/// user prepared in a shared temp folder is ever written through.
struct Snapshot {
    dir: Option<tempfile::TempDir>,
    conn: Option<Connection>,
}

/// Copies left behind when the app was killed mid-read; folders only, links are never followed.
/// Also called on every scan, so they go while Antigravity is not read too.
pub fn remove_stale_snapshots() {
    let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else { return };
    // a read takes seconds; anything this old belongs to no running read
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    for e in rd.flatten() {
        let old = e.file_name().to_string_lossy().starts_with(SNAPSHOT_PREFIX)
            && std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_dir() && m.modified().is_ok_and(|t| t < cutoff));
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Avoids scanning the system temp folder on every database open during a batch scan.
fn remove_stale_snapshots_throttled() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_SECS: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let prev = LAST_SECS.load(Ordering::Relaxed);
    if now.saturating_sub(prev) >= 60 && LAST_SECS.compare_exchange(prev, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        remove_stale_snapshots();
    }
}

impl Snapshot {
    fn open(db: &Path) -> std::io::Result<Snapshot> {
        // before reads, so a copy left by a crash goes once it is old enough, even when the
        // app was started again soon after
        remove_stale_snapshots_throttled();
        let mut builder = tempfile::Builder::new();
        builder.prefix(SNAPSHOT_PREFIX);
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let dir = builder.tempdir()?;
        let copy = dir.path().join("c.db");
        let copy_wal = dir.path().join("c.db-wal");
        let mut snap = Snapshot { dir: Some(dir), conn: None };
        let mut wal = db.as_os_str().to_owned();
        wal.push("-wal");
        let wal = PathBuf::from(wal);
        let stamp = || -> Vec<Option<(u64, std::time::SystemTime)>> {
            [db, wal.as_path()].iter().map(|p| std::fs::metadata(p).ok().and_then(|m| Some((m.len(), m.modified().ok()?)))).collect()
        };
        // a copy taken while Antigravity checkpoints can mix old and new pages: take it again
        for attempt in 0.. {
            let before = stamp();
            std::fs::copy(db, &copy)?;
            // the WAL holds everything written since Antigravity's last checkpoint
            match std::fs::copy(&wal, &copy_wal) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                Err(_) => {
                    let _ = std::fs::remove_file(&copy_wal);
                }
                Ok(_) => {}
            }
            if stamp() == before || attempt == 4 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let conn = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(std::io::Error::other)?;
        // Avoid writing the WAL back into the throwaway temp copy right before `TempDir` deletes it.
        let _ = conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true);
        snap.conn = Some(conn);
        Ok(snap)
    }

    fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("opened")
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        // the database closes before its folder goes
        drop(self.conn.take());
        drop(self.dir.take());
    }
}

/// The surface a data folder belongs to, used as the event's client.
pub fn client_for(data_dir: &Path) -> String {
    let up = |n: usize| data_dir.ancestors().nth(n).and_then(Path::file_name).map(|n| n.to_string_lossy().to_ascii_lowercase());
    // `<K2/T3 Code home>/{userdata,dev}/providers/antigravity/<instance>/antigravity-acp`, named
    // like the entrypoint given to Claude Code
    if up(0).as_deref() == Some("antigravity-acp") && up(2).as_deref() == Some("antigravity") && up(3).as_deref() == Some("providers") {
        return data_dir.ancestors().nth(5).map_or("t3-code", crate::discovery::host_client_from_home).into();
    }
    let name = up(0).unwrap_or_default();
    if name.is_empty() { "antigravity".into() } else { name.replace('-', "_") }
}

/// A row with a field of another type is skipped with a warning; any other error (the database
/// went away, was locked) still ends the read, so the file is read again.
fn skip_mistyped<T>(row: rusqlite::Result<T>, out: &mut ParseOutput, what: &str) -> rusqlite::Result<Option<T>> {
    match row {
        Ok(r) => Ok(Some(r)),
        Err(e @ (rusqlite::Error::InvalidColumnType(..) | rusqlite::Error::FromSqlConversionFailure(..) | rusqlite::Error::IntegralValueOutOfRange(..))) => {
            out.warn(format!("antigravity_row_type:{what}: {e}"));
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Maps a subagent's `conversation_id` to `(parent_conversation_id, agent_name)`.
type SubagentMap = HashMap<String, (String, Option<String>)>;
type SummaryEntry = (Option<(u64, i64)>, Result<Option<SubagentMap>, String>);

/// Caches `conversation_summaries.db` per Antigravity data folder across one scan pass so
/// reading many conversations snapshots the summary database at most once per folder.
#[derive(Default)]
pub struct SummaryCache {
    entries: HashMap<PathBuf, SummaryEntry>,
    #[cfg(test)]
    reads: usize,
}

fn db_stamp(db: &Path) -> Option<(u64, i64)> {
    let stat = |p: &Path| -> Option<(u64, i64)> {
        let meta = std::fs::metadata(p).ok()?;
        let mtime_ms = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
        Some((meta.len(), mtime_ms))
    };
    let (mut size, mut mtime_ms) = stat(db)?;
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    if let Some((s, m)) = stat(Path::new(&wal)) {
        size += s;
        mtime_ms = mtime_ms.max(m);
    }
    Some((size, mtime_ms))
}

impl SummaryCache {
    fn load(&mut self, data_dir: &Path, retry_err: bool) -> Result<Option<&SubagentMap>, String> {
        let stamp = db_stamp(&data_dir.join("conversation_summaries.db"));
        let fresh = self.entries.get(data_dir).is_some_and(|(s, r)| *s == stamp && (!retry_err || r.is_ok()));
        if !fresh {
            #[cfg(test)]
            {
                self.reads += 1;
            }
            let loaded = read_subagents(data_dir).map_err(|e| e.to_string());
            self.entries.insert(data_dir.to_path_buf(), (stamp, loaded));
        }
        match &self.entries[data_dir].1 {
            Ok(opt) => Ok(opt.as_ref()),
            Err(e) => Err(e.clone()),
        }
    }

    fn for_conversation(&mut self, data_dir: &Path) -> Option<&SubagentMap> {
        self.load(data_dir, false).ok().flatten()
    }

    fn for_summary(&mut self, data_dir: &Path) -> Result<Option<&SubagentMap>, String> {
        self.load(data_dir, true)
    }
}

/// Every subagent conversation the surface's summary DB names.
/// A conversation's own read goes on without them when the summary cannot be read.
fn subagents(data_dir: &Path) -> SubagentMap {
    read_subagents(data_dir).ok().flatten().unwrap_or_default()
}

/// None without a summary DB or its table; an error when it could not be read this time.
fn read_subagents(data_dir: &Path) -> Result<Option<SubagentMap>, Box<dyn std::error::Error + Send + Sync>> {
    let db = data_dir.join("conversation_summaries.db");
    if !db.is_file() {
        return Ok(None);
    }
    let snap = Snapshot::open(&db)?;
    // asked directly: a database that cannot be read is an error here, not a missing table
    let has: bool = snap.conn().query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'conversation_summaries')", [], |r| r.get(0))?;
    if !has {
        return Ok(None);
    }
    let mut q = snap.conn().prepare("SELECT conversation_id, parent_conversation_id, agent_name FROM conversation_summaries")?;
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i);
    let rows = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?)))?;
    // a row with a field of another type names nothing; any other error ends the read
    let mut out = HashMap::new();
    for row in rows {
        let (id, parent, agent) = match row {
            Ok(r) => r,
            Err(rusqlite::Error::InvalidColumnType(..) | rusqlite::Error::FromSqlConversionFailure(..)) => continue,
            Err(e) => return Err(e.into()),
        };
        let (Some(id), Some(parent)) = (id, parent) else { continue };
        let (id, parent) = (id.trim().to_owned(), parent.trim().to_owned());
        if !id.is_empty() && !parent.is_empty() && parent != id {
            let name = agent.map(|a| a.trim().to_owned()).filter(|a| !a.is_empty()).or_else(|| Some("subagent".to_owned()));
            out.insert(id, (parent, name));
        }
    }
    Ok(Some(out))
}

fn has_table(conn: &Connection, name: &str) -> bool {
    conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |_| Ok(()))
        .optional()
        .ok()
        .flatten()
        .is_some()
}

struct Step {
    ts_ms: Option<i64>,
    status: i64,
    failed: bool,
    call: Option<(Option<String>, String)>,
}

pub fn parse_file(path: &Path) -> std::io::Result<ParseOutput> {
    read(path, None, &Value::Null).map_err(std::io::Error::other)
}

pub fn parse_file_with_cache(path: &Path, cache: &mut SummaryCache) -> std::io::Result<ParseOutput> {
    read(path, Some(cache), &Value::Null).map_err(std::io::Error::other)
}

pub fn parse_file_with_state(path: &Path, cache: Option<&mut SummaryCache>, state: &Value) -> std::io::Result<ParseOutput> {
    read(path, cache, state).map_err(std::io::Error::other)
}

/// The summary DB written after a subagent's own conversation: its links alone, so a parent named
/// later reaches rows already stored without reading every conversation again.
/// A read that fails (the database is locked or busy) is an error, so the file is read again next
/// time rather than taken as naming no one.
pub fn parse_summary(path: &Path) -> std::io::Result<ParseOutput> {
    read_summary(path, None, &Value::Null)
}

pub fn parse_summary_with_cache(path: &Path, cache: &mut SummaryCache) -> std::io::Result<ParseOutput> {
    read_summary(path, Some(cache), &Value::Null)
}

pub fn parse_summary_with_state(path: &Path, cache: Option<&mut SummaryCache>, state: &Value) -> std::io::Result<ParseOutput> {
    read_summary(path, cache, state)
}

const DIGEST_KEY: &str = "digest";
/// Bump whenever `output_digest` or the Antigravity parser changes any emitted field so stored
/// checkpoints re-write updated columns without needing a separate DB migration.
const DIGEST_VERSION: u32 = 1;

fn hash_str(h: &mut Sha256, s: &str) {
    h.update((s.len() as u64).to_le_bytes());
    h.update(s.as_bytes());
}

fn hash_opt_str(h: &mut Sha256, s: Option<&str>) {
    match s {
        Some(v) => {
            h.update([1u8]);
            hash_str(h, v);
        }
        None => h.update([0u8]),
    }
}

fn hash_opt_i64(h: &mut Sha256, v: Option<i64>) {
    match v {
        Some(n) => {
            h.update([1u8]);
            h.update(n.to_le_bytes());
        }
        None => h.update([0u8]),
    }
}

fn hash_links(h: &mut Sha256, links: &[SubagentLink]) {
    h.update((links.len() as u64).to_le_bytes());
    for l in links {
        hash_str(h, &l.events);
        hash_str(h, &l.calls);
        hash_str(h, &l.thread);
        hash_str(h, &l.session);
        hash_opt_str(h, l.agent.as_deref());
    }
}

/// Stable SHA-256 digest of every record an Antigravity parse writes to SQLite. When the live
/// database changes only non-usage state (e.g. UI/WAL metadata), matching the previous digest lets
/// ingestion skip redundant SQLite upserts and avoid spurious `data-changed` broadcasts.
fn output_digest(out: &ParseOutput) -> String {
    let mut h = Sha256::new();
    h.update(DIGEST_VERSION.to_le_bytes());
    h.update((out.events.len() as u64).to_le_bytes());
    for e in &out.events {
        hash_str(&mut h, &e.key);
        h.update(e.ts_ms.to_le_bytes());
        hash_str(&mut h, e.tool.as_str());
        hash_opt_str(&mut h, e.client.as_deref());
        hash_str(&mut h, &e.model);
        hash_opt_str(&mut h, e.project_path.as_deref());
        hash_opt_str(&mut h, e.session_id.as_deref());
        for n in [
            e.tokens.input,
            e.tokens.cache_read,
            e.tokens.cache_write,
            e.tokens.cache_write_1h,
            e.tokens.output,
            e.tokens.reasoning,
            e.request_input,
        ] {
            h.update(n.to_le_bytes());
        }
        h.update(e.web_search_requests.to_le_bytes());
        hash_opt_str(&mut h, e.speed.as_deref());
        hash_opt_str(&mut h, e.service_tier.as_deref());
        hash_opt_str(&mut h, e.inference_geo.as_deref());
        hash_opt_str(&mut h, e.request_id.as_deref());
        hash_str(&mut h, e.accuracy.as_str());
        hash_str(&mut h, &e.source);
        hash_opt_str(&mut h, e.branch.as_deref());
        hash_opt_str(&mut h, e.agent.as_deref());
        hash_opt_str(&mut h, e.thread_id.as_deref());
        hash_opt_i64(&mut h, e.limit_reset);
        hash_opt_str(&mut h, e.creator.as_deref());
        hash_opt_str(&mut h, e.turn.as_deref());
    }
    h.update((out.tool_calls.len() as u64).to_le_bytes());
    for c in &out.tool_calls {
        hash_str(&mut h, &c.key);
        h.update(c.ts_ms.to_le_bytes());
        hash_str(&mut h, c.tool.as_str());
        hash_opt_str(&mut h, c.session_id.as_deref());
        hash_opt_str(&mut h, c.project_path.as_deref());
        hash_opt_str(&mut h, c.agent.as_deref());
        hash_str(&mut h, &c.name);
        h.update([match c.failed {
            None => 0u8,
            Some(false) => 1u8,
            Some(true) => 2u8,
        }]);
        hash_opt_str(&mut h, c.turn.as_deref());
        hash_opt_str(&mut h, c.request.as_deref());
    }
    hash_links(&mut h, &out.links);
    h.update((out.stale_events.len() as u64).to_le_bytes());
    for k in &out.stale_events {
        hash_str(&mut h, k);
    }
    let bytes = h.finalize();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn apply_digest(out: &mut ParseOutput, prev_state: &Value) {
    let digest = output_digest(out);
    let unchanged = prev_state.get("_hold_until").is_none()
        && prev_state.get(DIGEST_KEY).and_then(Value::as_str) == Some(digest.as_str());
    out.state = serde_json::json!({ DIGEST_KEY: digest });
    if unchanged {
        out.events.clear();
        out.tool_calls.clear();
        out.links.clear();
        out.stale_events.clear();
    }
}

fn read_summary(path: &Path, cache: Option<&mut SummaryCache>, prev_state: &Value) -> std::io::Result<ParseOutput> {
    let mut out = ParseOutput::default();
    let data_dir = path.parent().unwrap_or(Path::new(""));
    let links_from = |found: &SubagentMap| {
        let mut links: Vec<SubagentLink> = found
            .iter()
            .map(|(conversation, (parent, agent))| SubagentLink {
                events: format!("ag:{conversation}:"),
                calls: format!("agt:{conversation}:"),
                thread: conversation.clone(),
                session: parent.clone(),
                agent: agent.clone(),
            })
            .collect();
        links.sort_by(|a, b| a.thread.cmp(&b.thread).then(a.session.cmp(&b.session)).then(a.agent.cmp(&b.agent)));
        links
    };
    match cache {
        Some(c) => match c.for_summary(data_dir).map_err(std::io::Error::other)? {
            Some(found) => out.links = links_from(found),
            None => out.warn("antigravity_summary_unknown"),
        },
        None => match read_subagents(data_dir).map_err(std::io::Error::other)? {
            Some(found) => out.links = links_from(&found),
            None => out.warn("antigravity_summary_unknown"),
        },
    }
    apply_digest(&mut out, prev_state);
    Ok(out)
}

fn read(path: &Path, cache: Option<&mut SummaryCache>, prev_state: &Value) -> Result<ParseOutput, Box<dyn std::error::Error + Send + Sync>> {
    let mut out = ParseOutput::default();
    let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let data_dir = path.parent().and_then(Path::parent).unwrap_or(Path::new(""));
    let client = client_for(data_dir);
    let snap = Snapshot::open(path)?;
    let conn = snap.conn();
    if !has_table(conn, "gen_metadata") || !has_table(conn, "steps") {
        out.warn("not_antigravity_db");
        return Ok(out);
    }

    let (mut project, mut branch, mut created_ms) = (None, None, None);
    if has_table(conn, "trajectory_metadata_blob") {
        let blob: Option<Vec<u8>> =
            conn.query_row("SELECT data FROM trajectory_metadata_blob WHERE id = 'main'", [], |r| r.get(0)).optional()?.flatten();
        if let Some(b) = blob {
            let ws = msg(&b, 1);
            project = ws.and_then(|w| text(w, 1)).or_else(|| text(&b, 7)).and_then(|u| file_uri_to_path(&u));
            branch = ws.and_then(|w| text(w, 4));
            created_ms = msg(&b, 2).and_then(timestamp_ms);
        }
    }
    // T3 Code writes titles and commit messages from a throwaway folder it deletes right after
    project = project.filter(|p| !p.rsplit(['/', '\\']).next().is_some_and(|n| n.starts_with("t3-antigravity-text-")));
    // only this conversation's own subagent parent is resolved here; `parse_summary` links
    // cross-conversation subagents once per scan pass instead of repeating O(N*M) updates
    let mut session = id.clone();
    let (mut thread, mut agent) = (None, None);
    let own_link = match cache {
        Some(c) => c.for_conversation(data_dir).and_then(|m| m.get(&id)).cloned(),
        None => subagents(data_dir).remove(&id),
    };
    if let Some((parent, name)) = own_link {
        (session, thread, agent) = (parent.clone(), Some(id.clone()), name.clone());
        out.links.push(SubagentLink { events: format!("ag:{id}:"), calls: format!("agt:{id}:"), thread: id.clone(), session: parent, agent: name });
    }

    let mut steps: HashMap<i64, Step> = HashMap::new();
    // steps holding a request's usage
    let mut step_usages: Vec<(i64, Vec<u8>)> = Vec::new();
    {
        let mut q = conn.prepare("SELECT idx, status, metadata, error_details IS NOT NULL AND length(error_details) > 0 FROM steps")?;
        let rows = q.query_map([], |r| {
            Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<Vec<u8>>>(2)?, r.get::<_, Option<bool>>(3)?))
        })?;
        for row in rows {
            // a damaged step is skipped; the rest of the conversation is still read
            let Some((Some(idx), status, meta, has_error)) = skip_mistyped(row, &mut out, "step")? else { continue };
            let (status, has_error) = (status.unwrap_or_default(), has_error.unwrap_or_default());
            let meta = meta.unwrap_or_default();
            let call = msg(&meta, 4).and_then(|c| Some((text(c, 1), text(c, 2)?)));
            let failed = has_error || STEP_FAILED.contains(&status);
            steps.insert(idx, Step { ts_ms: msg(&meta, 1).and_then(timestamp_ms), status, failed, call });
            if msg(&meta, 9).is_some() {
                step_usages.push((idx, meta));
            }
        }
    }

    let mut requests: Vec<Request> = Vec::new();
    let mut names = Names::default();
    // request ids the generations hold, and whether any generation recorded usage
    let mut called: HashSet<(u64, String)> = HashSet::new();
    let mut generations = false;
    let mut q = conn.prepare("SELECT idx, data FROM gen_metadata ORDER BY idx")?;
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<Vec<u8>>>(1)?)))?;
    for row in rows {
        let Some((idx, data)) = skip_mistyped(row, &mut out, "generation")? else {
            out.lines_total += 1;
            continue;
        };
        out.lines_total += 1;
        let Some(g) = data.as_deref().and_then(|d| msg(d, 1)) else { continue };
        let calls: Vec<&[u8]> = msgs(g, 17).filter_map(|c| msg(c, 2)).collect();
        called.extend(msg(g, 4).into_iter().chain(calls.iter().copied()).flat_map(request_ids));
        let Some(usage) = msg(g, 4) else { continue };
        generations = true;
        let model = Model::of(usage, int(g, 3), text(g, 19), text(g, 21));
        names.learn(&model);
        let Some((tokens, request_input)) = request_tokens(usage, &calls) else {
            out.warn(format!("antigravity_implausible_tokens:{idx}"));
            continue;
        };
        if tokens.total() == 0 {
            continue;
        }
        let last_step = msgs(g, 20)
            .find(|kv| text(kv, 1).as_deref() == Some("last_step_index"))
            .and_then(|kv| text(kv, 2))
            .and_then(|v| v.parse::<i64>().ok());
        let step_ts = |i: i64| steps.get(&i).and_then(|s| s.ts_ms);
        let ts_ms = last_step.and_then(|l| l.checked_add(1).and_then(step_ts).or_else(|| step_ts(l))).or(created_ms);
        let Some(ts_ms) = ts_ms else {
            out.warn(format!("antigravity_no_timestamp:{idx}"));
            continue;
        };
        requests.push(Request { key: format!("ag:{id}:{idx}"), ts_ms, tokens, request_input, model });
    }

    for (idx, meta) in &step_usages {
        out.lines_total += 1;
        let key = format!("ag:{id}:s{idx}");
        let usage = msg(meta, 9).unwrap_or_default();
        let m24 = msg(meta, 24).unwrap_or_default();
        let model = Model::of(usage, int(m24, 1), text(m24, 12), text(m24, 8));
        names.learn(&model);
        let calls: Vec<&[u8]> = msgs(meta, 28).filter_map(|c| msg(c, 2)).collect();
        let ids: Vec<(u64, String)> = std::iter::once(usage).chain(calls.iter().copied()).flat_map(request_ids).collect();
        // the same request is in gen_metadata when one of its ids is; without ids, when any
        // generation recorded usage
        let repeated = if ids.is_empty() { generations } else { ids.iter().any(|i| called.contains(i)) };
        let read = if repeated { None } else { request_tokens(usage, &calls) };
        if !repeated && read.is_none() {
            out.warn(format!("antigravity_implausible_tokens:s{idx}"));
        }
        let ts_ms = msg(meta, 8).and_then(timestamp_ms).or_else(|| steps.get(idx).and_then(|s| s.ts_ms)).or(created_ms);
        match (read.filter(|(t, _)| t.total() > 0), ts_ms) {
            (Some((tokens, request_input)), Some(ts_ms)) => requests.push(Request { key, ts_ms, tokens, request_input, model }),
            (read, _) => {
                if read.is_some() {
                    out.warn(format!("antigravity_no_timestamp:s{idx}"));
                }
                // counted by an earlier read, before its generation was written
                out.stale_events.push(key);
            }
        }
    }

    let prefix = format!("ag:{id}:");
    for r in requests {
        let Request { key, ts_ms, tokens, request_input, model: m } = r;
        let Some(model) = m.id.or_else(|| m.code.and_then(|c| names.get(c)).map(str::to_owned)).or(m.label) else {
            out.warn(format!("antigravity_no_model:{}", &key[prefix.len()..]));
            out.stale_events.push(key);
            continue;
        };
        out.lines_recognised += 1;
        out.events.push(UsageEvent {
            key,
            ts_ms,
            tool: Tool::Antigravity,
            client: Some(client.clone()),
            model,
            project_path: project.clone(),
            session_id: Some(session.clone()),
            tokens,
            request_input,
            web_search_requests: 0,
            speed: None,
            service_tier: None,
            inference_geo: None,
            request_id: None,
            accuracy: Accuracy::Exact,
            source: SOURCE.into(),
            branch: branch.clone(),
            agent: agent.clone(),
            thread_id: thread.clone(),
            limit_reset: None,
            creator: None,
            turn: None,
            effort: None,
        });
    }

    let mut calls: Vec<(&i64, &Step)> = steps.iter().filter(|(_, s)| s.call.is_some()).collect();
    calls.sort_by_key(|(i, _)| **i);
    for (idx, s) in calls {
        let Some((call_id, name)) = &s.call else { continue };
        let Some(ts_ms) = s.ts_ms.or(created_ms) else { continue };
        let failed = if s.failed { Some(true) } else { (s.status == STEP_DONE).then_some(false) };
        out.tool_calls.push(ToolCall {
            key: match call_id {
                Some(c) => format!("agt:{id}:{c}"),
                None => format!("agt:{id}:s{idx}"),
            },
            ts_ms,
            tool: Tool::Antigravity,
            session_id: Some(session.clone()),
            project_path: project.clone(),
            agent: agent.clone(),
            name: name.clone(),
            failed,
            turn: None,
            request: None,
        });
    }
    out.next_offset = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    apply_digest(&mut out, prev_state);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_become_local_paths() {
        assert_eq!(file_uri_to_path("file:///c%3A/Users/Efe/Desktop/app").as_deref(), Some(r"c:\Users\Efe\Desktop\app"));
        assert_eq!(file_uri_to_path("file:///c:/xampp/htdocs/fuar/").as_deref(), Some(r"c:\xampp\htdocs\fuar"));
        assert_eq!(file_uri_to_path("file:///home/u/%C3%A7al%C4%B1%C5%9Fma").as_deref(), Some("/home/u/çalışma"));
        assert_eq!(file_uri_to_path("file:///Users/u/My%20App").as_deref(), Some("/Users/u/My App"));
        assert_eq!(file_uri_to_path("file://server/share/x").as_deref(), Some("//server/share/x"));
        assert_eq!(file_uri_to_path("file:///c%3A/").as_deref(), Some(r"c:\"));
        assert_eq!(file_uri_to_path("https://x"), None);
        assert_eq!(file_uri_to_path("file:///bad%"), Some("/bad%".into()));
    }

    #[test]
    fn malformed_protobuf_stops_without_panicking() {
        for bad in [&[0xff_u8][..], &[0x0a, 0x05, 1], &[0x08], &[0x0b], &[0x00, 0x01], &[0x80; 12]] {
            assert!(fields(bad).count() <= 1);
        }
        assert_eq!(int(&[0x08, 0x96, 0x01], 1), Some(150));
    }

    #[test]
    fn each_copy_gets_its_own_private_folder_that_goes_away() {
        let src = tempfile::tempdir().unwrap();
        let db = src.path().join("x.db");
        Connection::open(&db).unwrap().execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        let (a, b) = (Snapshot::open(&db).unwrap(), Snapshot::open(&db).unwrap());
        let dir = a.dir.as_ref().unwrap().path().to_owned();
        assert_ne!(dir, b.dir.as_ref().unwrap().path());
        assert!(dir.file_name().unwrap().to_string_lossy().starts_with(SNAPSHOT_PREFIX));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(a.conn().query_row("SELECT x FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        drop(a);
        assert!(!dir.exists());
    }

    fn varint(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push((v as u8) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn int_field(field: u64, v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        varint(field << 3, &mut out);
        varint(v, &mut out);
        out
    }

    #[test]
    fn huge_but_well_formed_numbers_are_rejected_not_overflowed() {
        assert_eq!(timestamp_ms(&int_field(1, i64::MAX as u64)), None);
        assert_eq!(timestamp_ms(&int_field(1, u64::MAX)), None);
        assert_eq!(timestamp_ms(&[int_field(1, 1_791_192_252), int_field(2, 250_000_000)].concat()), Some(1_791_192_252_250));
        assert!(usage_tokens(&int_field(9, u64::MAX)).is_none());
        let t = usage_tokens(&[int_field(2, 10), int_field(9, 3), int_field(10, 4)].concat()).unwrap();
        assert_eq!((t.input, t.output, t.reasoning), (10, 7, 3));
        let max = Tokens { input: u64::MAX, output: u64::MAX, ..Default::default() };
        assert_eq!(max.total(), u64::MAX);
    }

    #[test]
    fn labels_become_model_ids() {
        for (label, id) in [
            ("Gemini 4 Neon (XHigh)", Some("gemini-4-neon-xhigh")),
            ("Gemini Neon (XHigh)", Some("gemini-4-neon-xhigh")),
            ("Gemini Neon (High)", Some("gemini-4-neon-high")),
            ("Gemini Carbon (Medium)", Some("gemini-4-carbon-medium")),
            ("Gemini 3.5 Flash (Extra Low)", Some("gemini-3.5-flash-extra-low")),
            ("Claude 4.6 Opus (Thinking)", Some("claude-opus-4-6-thinking")),
            ("Claude Sonnet 4.6", Some("claude-sonnet-4-6")),
            ("GPT-OSS 120B (Medium)", Some("gpt-oss-120b-medium")),
            ("Gemini 3 Flash Agent", None),
            ("Auto", None),
            ("", None),
        ] {
            assert_eq!(label_model(label).as_deref(), id, "{label}");
        }
    }

    #[test]
    fn surface_comes_from_the_data_folder() {
        assert_eq!(client_for(Path::new("/h/.gemini/antigravity")), "antigravity");
        assert_eq!(client_for(Path::new("/h/.gemini/antigravity-ide")), "antigravity_ide");
        assert_eq!(client_for(Path::new("/h/.gemini/antigravity-cli")), "antigravity_cli");
        assert_eq!(client_for(Path::new("/h/.k2/userdata/providers/antigravity/abc/antigravity-acp")), "k2-code");
        assert_eq!(client_for(Path::new("/h/.k2/dev/providers/antigravity/abc/antigravity-acp")), "k2-code");
        assert_eq!(client_for(Path::new("/h/.t3/userdata/providers/antigravity/abc/antigravity-acp")), "t3-code");
        assert_eq!(client_for(Path::new("/h/custom-k2/userdata/providers/antigravity/abc/antigravity-acp")), "k2-code");
        assert_eq!(client_for(Path::new("/h/K2 Code/userdata/providers/antigravity/abc/antigravity-acp")), "k2-code");
        assert_eq!(client_for(Path::new("/h/k2code/dev/providers/antigravity/abc/antigravity-acp")), "k2-code");
        assert_eq!(client_for(Path::new("/h/t3 home/userdata/providers/antigravity/abc/antigravity-acp")), "t3-code");
        assert_eq!(client_for(Path::new("/h/work2/userdata/providers/antigravity/abc/antigravity-acp")), "t3-code");
    }

    #[test]
    fn summary_cache_reads_once_per_data_dir_and_conversations_emit_no_cross_links() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("antigravity-cli");
        let convs = data_dir.join("conversations");
        std::fs::create_dir_all(&convs).unwrap();
        let make_conv = |id: &str| {
            let p = convs.join(format!("{id}.db"));
            Connection::open(&p)
                .unwrap()
                .execute_batch("CREATE TABLE steps (idx integer, status integer, metadata blob, error_details blob); CREATE TABLE gen_metadata (idx integer, data blob);")
                .unwrap();
            p
        };
        let main_a = make_conv("main-a");
        let main_b = make_conv("main-b");
        let sub_1 = make_conv("sub-1");
        let sub_2 = make_conv("sub-2");
        let summary_path = data_dir.join("conversation_summaries.db");
        Connection::open(&summary_path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id text, parent_conversation_id text, agent_name text);
                 INSERT INTO conversation_summaries VALUES ('sub-1', 'main-a', 'research'), ('sub-2', 'main-b', 'coder');",
            )
            .unwrap();

        let mut cache = SummaryCache::default();
        let out_a = parse_file_with_cache(&main_a, &mut cache).unwrap();
        let out_b = parse_file_with_cache(&main_b, &mut cache).unwrap();
        let out_s1 = parse_file_with_cache(&sub_1, &mut cache).unwrap();
        let out_s2 = parse_file_with_cache(&sub_2, &mut cache).unwrap();
        let out_sum = parse_summary_with_cache(&summary_path, &mut cache).unwrap();

        assert_eq!(cache.reads, 1, "summary DB is snapshotted once across all conversations and the summary pass");
        assert!(out_a.links.is_empty() && out_b.links.is_empty(), "main conversations emit no cross-conversation links");
        assert_eq!(out_s1.links.len(), 1);
        assert_eq!((out_s1.links[0].thread.as_str(), out_s1.links[0].session.as_str()), ("sub-1", "main-a"));
        assert_eq!(out_s2.links.len(), 1);
        assert_eq!((out_s2.links[0].thread.as_str(), out_s2.links[0].session.as_str()), ("sub-2", "main-b"));
        assert_eq!(out_sum.links.len(), 2, "the summary pass emits every subagent link once");
    }
}
