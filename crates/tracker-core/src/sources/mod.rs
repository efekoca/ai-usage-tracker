//! Source parsers. Each parser is tolerant: unknown fields are ignored, malformed lines are
//! counted as warnings and skipped, and nothing ever panics on unexpected input.

pub mod antigravity;
pub mod claude_code;
pub mod claude_plan;
pub mod claude_sessions;
pub mod codex;
pub mod cowork_audit;
pub mod opencode;

use crate::model::{CacheMissReport, LimitSnapshot, LimitStop, SessionAccount, ToolCall, Turn, UsageEvent};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParserKind {
    ClaudeCodeJsonl,
    CoworkJsonl,
    CoworkAudit,
    ClaudePlanHistory,
    /// One Code-tab session in Claude desktop's session list.
    ClaudeDesktopSession,
    CodexRollout,
    /// This app's own Claude Code status-line capture file.
    StatuslineCapture,
    AntigravityDb,
    /// A surface's `conversation_summaries.db`, read only for which conversation is whose subagent.
    AntigravitySummary,
    OpenCodeDb,
}

impl ParserKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ParserKind::ClaudeCodeJsonl => "claude_code_jsonl",
            ParserKind::CoworkJsonl => "cowork_jsonl",
            ParserKind::CoworkAudit => "cowork_audit",
            ParserKind::ClaudePlanHistory => "claude_plan_history",
            ParserKind::ClaudeDesktopSession => claude_sessions::SOURCE,
            ParserKind::CodexRollout => "codex_rollout",
            ParserKind::StatuslineCapture => "statusline_capture",
            ParserKind::AntigravityDb => antigravity::SOURCE,
            ParserKind::AntigravitySummary => "antigravity_summary",
            ParserKind::OpenCodeDb => opencode::SOURCE,
        }
    }
    /// Whole-file documents (JSON, SQLite) are re-read completely when they change;
    /// JSONL files are read incrementally from a byte offset.
    pub fn is_incremental(self) -> bool {
        !matches!(self, ParserKind::ClaudePlanHistory | ParserKind::ClaudeDesktopSession | ParserKind::AntigravityDb | ParserKind::AntigravitySummary | ParserKind::OpenCodeDb)
    }
    /// SQLite databases whose new rows land in a `-wal` file next to them first.
    pub fn has_wal(self) -> bool {
        matches!(self, ParserKind::AntigravityDb | ParserKind::AntigravitySummary | ParserKind::OpenCodeDb)
    }
    /// Claude's logs, readings and session lists, whose accounts are resolved together.
    pub fn is_claude(self) -> bool {
        matches!(
            self,
            ParserKind::ClaudeCodeJsonl | ParserKind::CoworkJsonl | ParserKind::CoworkAudit | ParserKind::ClaudePlanHistory | ParserKind::ClaudeDesktopSession | ParserKind::StatuslineCapture
        )
    }
    /// A whole-document parser that still carries its state to the next read of the same file.
    pub fn keeps_state(self) -> bool {
        matches!(self, ParserKind::OpenCodeDb | ParserKind::AntigravityDb | ParserKind::AntigravitySummary)
    }
}

#[derive(Debug, Default)]
pub struct ParseOutput {
    pub events: Vec<UsageEvent>,
    pub limits: Vec<LimitSnapshot>,
    pub tool_calls: Vec<ToolCall>,
    /// Outcomes that arrive after their call (`(call key, failed)`); applied to stored calls.
    pub tool_results: Vec<(String, bool)>,
    /// Sessions the source ties to an account.
    pub sessions: Vec<SessionAccount>,
    /// What Claude Code reported about conversations' cache misses.
    pub cache_misses: Vec<CacheMissReport>,
    /// Turns the file saw begin.
    pub turns: Vec<Turn>,
    /// Requests a plan limit turned down, each with its conversation.
    pub stops: Vec<LimitStop>,
    /// Conversations that began with another one's history (resumed under a new id, or forked):
    /// their first request of their own is no fresh start.
    pub carried: Vec<(crate::model::Tool, String)>,
    /// Human-readable, content-free warnings (line numbers / offsets only), at most
    /// `MAX_WARNING_DETAILS`; the last one is always the latest. Added with `warn`.
    pub warnings: Vec<String>,
    pub warning_count: usize,
    /// Byte offset up to which the file has been fully consumed.
    pub next_offset: u64,
    /// Parser-specific state carried to the next incremental read.
    pub state: Value,
    pub lines_total: u64,
    pub lines_recognised: u64,
    /// Keys an older version stored for this file's records; replaced when the file is re-read.
    pub stale_events: Vec<String>,
    pub stale_tool_calls: Vec<String>,
    /// Readings an older version stored from copied history, as it stored them.
    pub stale_limits: Vec<LimitSnapshot>,
    /// Events copied from another thread's log: (index in `events`, that thread). The original
    /// may be stored under an older key while its own log is gone.
    pub copies: Vec<(usize, String)>,
    /// Other conversations the source names as subagents; ones stored before that was known
    /// join the session that started them.
    pub links: Vec<SubagentLink>,
}

/// A subagent conversation whose records are keyed `<events>…` and `<calls>…` (prefixes ending in
/// `:`), and the session that started it.
#[derive(Debug, Clone, PartialEq)]
pub struct SubagentLink {
    pub events: String,
    pub calls: String,
    pub thread: String,
    pub session: String,
    pub agent: Option<String>,
}

/// One complete JSONL line with the byte offset at which it starts.
pub struct Line {
    pub offset: u64,
    pub value: Option<Value>,
}

/// Longer lines are skipped without their content ever being held in memory.
pub const MAX_LINE: usize = 64 << 20;

/// A file of damaged lines must not hold one message per line in memory.
pub const MAX_WARNING_DETAILS: usize = 100;
/// Records per read: a longer file is read in rounds, each stored with its own checkpoint.
pub const CHUNK_RECORDS: usize = 10_000;
static ROUND_RECORDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(CHUNK_RECORDS);

/// Tests run every ingest scenario with tiny rounds to prove they store the same result.
#[doc(hidden)]
pub fn set_round_records(n: usize) {
    ROUND_RECORDS.store(n.max(1), std::sync::atomic::Ordering::Relaxed);
}

impl ParseOutput {
    pub fn warn(&mut self, w: impl Into<String>) {
        self.warning_count += 1;
        if self.warnings.len() < MAX_WARNING_DETAILS {
            self.warnings.push(w.into());
        } else if let Some(last) = self.warnings.last_mut() {
            *last = w.into();
        }
    }

    /// Lines whose records were left out for want of a readable time: each counts, one message
    /// says so, since a changed time format would otherwise lose usage without a sign.
    pub fn warn_undated(&mut self, lines: u64) {
        if lines > 0 {
            self.warn(format!("undated_lines:{lines}"));
            self.warning_count += lines as usize - 1;
        }
    }

    /// The parser stops after the line that fills a round; the next round resumes from there.
    pub fn round_full(&self) -> bool {
        // old keys to clear count too: a log of repeated readings stores almost no events
        let stale = self.stale_events.len() + self.stale_tool_calls.len() + self.stale_limits.len();
        self.events.len() + self.limits.len() + self.tool_calls.len() + self.tool_results.len() + self.cache_misses.len() + stale
            >= ROUND_RECORDS.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Codex compresses a finished rollout into `<name>.jsonl.zst`.
pub fn is_compressed(path: &Path) -> bool {
    path.extension().is_some_and(|x| x == "zst")
}

/// Reads a JSONL file from a byte offset one line at a time, so only one line is in memory.
/// A trailing line without `\n` may still be being written, unless it is already whole JSON.
/// A compressed file is read through its decompressed bytes, which the offsets count.
pub struct JsonlReader {
    r: Box<dyn BufRead>,
    pos: u64,
    buf: Vec<u8>,
    error: Option<std::io::Error>,
    done: bool,
    packed: bool,
    damaged_at: Option<u64>,
}

impl JsonlReader {
    pub fn open(path: &Path, offset: u64) -> std::io::Result<JsonlReader> {
        let mut f = File::open(path)?;
        let r: Box<dyn BufRead> = if is_compressed(path) {
            let mut r = BufReader::with_capacity(1 << 16, Unfinished(zstd::stream::read::Decoder::new(f)?));
            std::io::copy(&mut r.by_ref().take(offset), &mut std::io::sink())?;
            Box::new(r)
        } else {
            f.seek(SeekFrom::Start(offset))?;
            Box::new(BufReader::with_capacity(1 << 16, f))
        };
        Ok(JsonlReader { r, pos: offset, buf: Vec::with_capacity(4096), error: None, done: false, packed: is_compressed(path), damaged_at: None })
    }

    /// The offset up to which the file has been consumed, or the read error that stopped it.
    pub fn finish(self) -> std::io::Result<u64> {
        self.error.map_or(Ok(self.pos), Err)
    }

    /// Compressed data damaged partway is read up to the damage, like a file cut short, and
    /// said so; call once the lines are read.
    pub fn warn_damage(&self, out: &mut ParseOutput) {
        if let Some(at) = self.damaged_at {
            out.warn(format!("damaged_compressed:{at}"));
        }
    }

    /// Reads up to and including the next `\n`; returns the byte count and whether the line
    /// was too long to keep (its bytes are consumed but dropped).
    fn read_line(&mut self) -> std::io::Result<(usize, bool)> {
        self.buf.clear();
        let (mut n, mut over) = (0, false);
        loop {
            let chunk = self.r.fill_buf()?;
            if chunk.is_empty() {
                return Ok((n, over));
            }
            let (take, end) = match chunk.iter().position(|&b| b == b'\n') {
                Some(i) => (i + 1, true),
                None => (chunk.len(), false),
            };
            if !over && self.buf.len() + take <= MAX_LINE {
                self.buf.extend_from_slice(&chunk[..take]);
            } else {
                over = true;
                self.buf.clear();
            }
            self.r.consume(take);
            n += take;
            if end {
                if over {
                    self.buf.push(b'\n');
                }
                return Ok((n, over));
            }
        }
    }
}

impl Iterator for JsonlReader {
    type Item = Line;

    fn next(&mut self) -> Option<Line> {
        while !self.done {
            let (n, over) = match self.read_line() {
                Ok(r) => r,
                // zstd reports a damaged frame as `Other`; the file's own I/O errors have kinds of their own
                Err(e) if self.packed && e.kind() == std::io::ErrorKind::Other => {
                    self.damaged_at = Some(self.pos);
                    break;
                }
                Err(e) => {
                    self.error = Some(e);
                    break;
                }
            };
            if n == 0 {
                break;
            }
            let mut slice: &[u8] = &self.buf;
            if self.pos == 0 && slice.starts_with(&[0xEF, 0xBB, 0xBF]) {
                slice = &slice[3..];
            }
            let trimmed = trim_ascii(slice);
            let value: Option<Value> = if trimmed.is_empty() || over { None } else { serde_json::from_slice(trimmed).ok() };
            if self.buf.last() != Some(&b'\n') && !value.as_ref().is_some_and(Value::is_object) {
                break;
            }
            let offset = self.pos;
            self.pos += n as u64;
            if over || !trimmed.is_empty() {
                return Some(Line { offset, value });
            }
        }
        self.done = true;
        None
    }
}

/// A compressed file still being written ends inside a frame: what it holds so far is read.
struct Unfinished<R>(R);

impl<R: Read> Read for Unfinished<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buf) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(0),
            r => r,
        }
    }
}

fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s {
        if first.is_ascii_whitespace() { s = rest } else { break }
    }
    while let [rest @ .., last] = s {
        if last.is_ascii_whitespace() { s = rest } else { break }
    }
    s
}

pub(crate) fn u64_at(v: &Value, key: &str) -> u64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)).unwrap_or(0),
        _ => 0,
    }
}

/// Longer than any level's name; a value past it comes from a damaged line.
pub(crate) const MAX_EFFORT_LEN: usize = 32;

/// A reasoning effort as the tool names it, in lower case.
pub(crate) fn effort_name(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim).filter(|s| !s.is_empty() && s.len() <= MAX_EFFORT_LEN).map(str::to_ascii_lowercase)
}

pub(crate) fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub(crate) fn f64_at(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

pub(crate) fn i64_at(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_oversized_line_is_skipped_and_the_lines_after_it_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.jsonl");
        let mut text = String::from("{\"a\":1}\n{\"big\":\"");
        text.push_str(&"x".repeat(MAX_LINE));
        text.push_str("\"}\n{\"b\":2}\n{\"c\":");
        std::fs::write(&p, &text).unwrap();
        let mut r = JsonlReader::open(&p, 0).unwrap();
        let lines: Vec<Line> = r.by_ref().collect();
        let values: Vec<Option<Value>> = lines.iter().map(|l| l.value.clone()).collect();
        assert_eq!(values, [Some(serde_json::json!({"a": 1})), None, Some(serde_json::json!({"b": 2}))]);
        assert_eq!(lines[2].offset as usize, text.rfind("{\"b\"").unwrap());
        // the unfinished last line is left for the next read
        assert_eq!(r.finish().unwrap() as usize, text.rfind("{\"c\"").unwrap());
    }

    #[test]
    fn a_compressed_file_is_read_by_its_decompressed_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("r.jsonl.zst");
        // written in two frames, as a writer that appends compresses each part on its own
        let mut packed = zstd::encode_all(&b"{\"a\":1}\n{\"b\":2}\n"[..], 3).unwrap();
        packed.extend(zstd::encode_all(&b"{\"c\":3}\n"[..], 3).unwrap());
        std::fs::write(&p, &packed).unwrap();
        let mut r = JsonlReader::open(&p, 8).unwrap();
        let lines: Vec<(u64, Option<Value>)> = r.by_ref().map(|l| (l.offset, l.value)).collect();
        assert_eq!(lines, [(8, Some(serde_json::json!({"b": 2}))), (16, Some(serde_json::json!({"c": 3})))]);
        assert_eq!(r.finish().unwrap(), 24);
    }

    #[test]
    fn a_compressed_file_damaged_partway_gives_what_comes_before_the_damage() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("r.jsonl.zst");
        let mut packed = zstd::encode_all(&b"{\"a\":1}\n{\"b\":2}\n"[..], 3).unwrap();
        packed.extend([0xab; 16]);
        packed.extend(zstd::encode_all(&b"{\"c\":3}\n"[..], 3).unwrap());
        std::fs::write(&p, &packed).unwrap();
        let mut r = JsonlReader::open(&p, 0).unwrap();
        let values: Vec<Option<Value>> = r.by_ref().map(|l| l.value).collect();
        assert_eq!(values, [Some(serde_json::json!({"a": 1})), Some(serde_json::json!({"b": 2}))]);
        let mut out = ParseOutput::default();
        r.warn_damage(&mut out);
        assert_eq!(out.warnings, ["damaged_compressed:16"]);
        assert_eq!(r.finish().unwrap(), 16);
    }

    #[test]
    fn crlf_endings_a_byte_order_mark_and_a_line_longer_than_the_read_buffer_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("w.jsonl");
        let long = format!("{{\"long\":\"{}\"}}", "x".repeat(200 << 10));
        let text = format!("\u{feff}{{\"a\":1}}\r\n{long}\r\n{{\"b\":2}}\r\n");
        std::fs::write(&p, &text).unwrap();
        let mut r = JsonlReader::open(&p, 0).unwrap();
        let lines: Vec<(u64, Option<Value>)> = r.by_ref().map(|l| (l.offset, l.value)).collect();
        let long: Value = serde_json::from_str(&long).unwrap();
        assert_eq!(lines, [(0, Some(serde_json::json!({"a": 1}))), (12, Some(long)), (text.len() as u64 - 9, Some(serde_json::json!({"b": 2})))]);
        assert_eq!(r.finish().unwrap(), text.len() as u64);
    }

    #[test]
    fn a_compressed_file_still_being_written_gives_what_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("r.jsonl.zst");
        let mut packed = zstd::encode_all(&b"{\"a\":1}\n"[..], 3).unwrap();
        let second = zstd::encode_all(&b"{\"b\":2}\n"[..], 3).unwrap();
        packed.extend_from_slice(&second[..second.len() / 2]);
        std::fs::write(&p, &packed).unwrap();
        let mut r = JsonlReader::open(&p, 0).unwrap();
        let values: Vec<Option<Value>> = r.by_ref().map(|l| l.value).collect();
        assert_eq!(values, [Some(serde_json::json!({"a": 1}))]);
        assert_eq!(r.finish().unwrap(), 8);
    }
}
