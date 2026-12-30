//! Claude Code transcript parser (`<config>/projects/**/*.jsonl`), also used for Cowork sessions.
//!
//! Format notes (observed, Claude Code 2.1.x):
//! * Every `type: "assistant"` line carries `message.usage`. A single API response is written
//!   once per content block, so the same `message.id` appears several times; intermediate
//!   streaming copies can carry smaller output counts or zeroed top-level usage while
//!   `usage.iterations[]` holds the real values. We therefore take the field-wise maximum
//!   of the top-level usage and the sum of the response's own iterations, and the store merges
//!   duplicates with max. Advisor iterations are separate events priced as their own model.
//! * `effort` on an assistant line is the level its request was sent with; a model that takes none
//!   has no value.
//! * Resumed/forked sessions copy earlier messages into a new file → de-dup must be global.
//! * `model: "<synthetic>"` lines are client-side error placeholders with zero usage.
//! * `quotaLimits` appears on a line when a plan limit rejected the request.
//! * Transcripts live in `projects/<encoded launch dir>/`, where the launch directory has every
//!   non-alphanumeric character replaced by `-`. Subagent transcripts
//!   (`projects/<dir>/<session>/subagents/*.jsonl`) start in whatever directory the agent was in,
//!   so the project is anchored to the launch directory that folder name encodes.
//! * Lines inside a git repository carry `gitBranch`. Subagent lines are `isSidechain: true`
//!   with the agent's id (`agentId`) and type (`attributionAgent`, newer versions).
//! * Tool calls are `tool_use` content blocks (one block per line); the outcome is the matching
//!   `tool_result` block (`is_error`) in a later user line. Only names and outcomes are kept.
//! * Every `type: "user"` line carries `promptId`: the prompt, the tool results that follow it and
//!   the subagents it starts share one, in the subagents' own files too. Responses carry none and
//!   belong to the user line before them. `origin.kind` or `turnOrigin` says what began the turn
//!   (`human`, `task-notification`, `peer`, …); older versions wrote neither.
//! * Claude desktop can write earlier lines of a file again, with their `uuid` and time but the
//!   id of a later prompt: a prompt line the file already held begins no turn.
//! * A conversation resumed under a new id or forked starts its file with the earlier one's lines,
//!   which keep the earlier `sessionId`.

use super::{effort_name, str_at, u64_at, i64_at, JsonlReader, ParseOutput};
use crate::model::{parse_ts_ms, Accuracy, LimitSnapshot, LimitStop, Provider, Tokens, Tool, ToolCall, Turn, UsageEvent, MAX_EPOCH_SECS};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::path::Path;

pub struct ClaudeCtx<'a> {
    /// Overrides the `entrypoint` client label (used for Cowork sessions).
    pub client_override: Option<&'a str>,
    /// K2/T3 Code host client when a transcript lives in a managed Claude home.
    pub managed_client: Option<&'a str>,
    pub source: &'a str,
}

/// How many of a file's latest prompt lines are remembered between reads.
const PROMPTS_KEPT: usize = 5_000;

/// 64-bit digest of a prompt's UUID, keeping checkpoint state compact while avoiding collisions.
fn prompt_digest(uuid: &str) -> u64 {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(uuid.as_bytes());
    u64::from_le_bytes(hash[..8].try_into().expect("sha256 is 32 bytes"))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_digests(digests: &VecDeque<u64>) -> String {
    let mut raw = Vec::with_capacity(digests.len() * 8);
    for &d in digests {
        raw.extend_from_slice(&d.to_le_bytes());
    }
    let mut out = String::with_capacity((raw.len() * 4).div_ceil(3));
    for chunk in raw.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(B64[(n & 63) as usize] as char);
        }
    }
    out
}

fn b64_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some(u32::from(b - b'A')),
        b'a'..=b'z' => Some(u32::from(b - b'a' + 26)),
        b'0'..=b'9' => Some(u32::from(b - b'0' + 52)),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_digests(s: &str) -> VecDeque<u64> {
    let bytes = s.as_bytes();
    let mut raw = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            break;
        }
        let (Some(a), Some(b)) = (b64_val(chunk[0]), b64_val(chunk[1])) else { return VecDeque::new() };
        raw.push(((a << 2) | (b >> 4)) as u8);
        if let Some(&c) = chunk.get(2).filter(|&&c| c != b'=') {
            let Some(c) = b64_val(c) else { return VecDeque::new() };
            raw.push((((b & 0xf) << 4) | (c >> 2)) as u8);
            if let Some(&d) = chunk.get(3).filter(|&&d| d != b'=') {
                let Some(d) = b64_val(d) else { return VecDeque::new() };
                raw.push((((c & 0x3) << 6) | d) as u8);
            }
        }
    }
    raw.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect()
}

/// Bounded O(1) ring/set of seen prompt digests, serialized as one compact base64 string.
struct PromptRing {
    order: VecDeque<u64>,
    seen: HashSet<u64>,
}

impl PromptRing {
    fn from_state(v: Option<&Value>) -> PromptRing {
        let mut ring = PromptRing { order: VecDeque::new(), seen: HashSet::new() };
        match v {
            Some(Value::String(s)) => {
                for d in decode_digests(s) {
                    ring.insert_digest(d);
                }
            }
            // checkpoints saved by an earlier version held raw UUID strings
            Some(Value::Array(arr)) => {
                for u in arr.iter().filter_map(Value::as_str) {
                    ring.insert(u);
                }
            }
            _ => {}
        }
        ring
    }

    fn contains(&self, uuid: &str) -> bool {
        self.seen.contains(&prompt_digest(uuid))
    }

    fn insert(&mut self, uuid: &str) -> bool {
        self.insert_digest(prompt_digest(uuid))
    }

    fn insert_digest(&mut self, d: u64) -> bool {
        if !self.seen.insert(d) {
            return false;
        }
        self.order.push_back(d);
        while self.order.len() > PROMPTS_KEPT {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }

    fn to_value(&self) -> Value {
        if self.order.is_empty() { Value::Null } else { Value::String(encode_digests(&self.order)) }
    }
}

/// The conversation a main transcript is named after; `None` for a subagent's file.
fn own_session(path: &Path) -> Option<String> {
    let in_subagents = path
        .parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .take_while(|d| !d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("projects")))
        .any(|d| d.file_name().is_some_and(|n| n == "subagents"));
    path.file_stem().filter(|_| !in_subagents).map(|s| s.to_string_lossy().into_owned()).filter(|s| crate::model::is_uuid(s))
}

/// `C:\Users\me\app` → `C--Users-me-app` (Claude Code's project folder naming).
pub fn encode_dir(p: &str) -> String {
    p.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The folder after the last `projects`: the config root itself may sit under a `Projects` folder.
fn project_folder(path: &Path) -> Option<String> {
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let at = parts.iter().rposition(|c| c.eq_ignore_ascii_case("projects"))?;
    parts.get(at + 1).cloned()
}

/// Claude Code writes a conversation's title again near the end of its transcript as it goes on;
/// a long tool result in between can push it further back.
const TITLE_REACH: u64 = 1024 * 1024;
const TITLE_MAX: usize = 100;

/// The name a conversation has in Claude Code or the Claude app: the one given to it over the one
/// made for it, read from the end of its transcript and never stored. `None` when that end holds no
/// title, `Some(None)` when the conversation's name was taken away.
pub fn conversation_title(path: &Path) -> Option<Option<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    // a byte more, to see whether the first line starts where the reach does
    let from = f.metadata().ok()?.len().saturating_sub(TITLE_REACH + 1);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.take(TITLE_REACH + 1).read_to_end(&mut buf).ok()?;
    let start = if from == 0 { 0 } else { buf.iter().position(|b| *b == b'\n').map_or(buf.len(), |i| i + 1) };
    let own = path.file_stem().and_then(|s| s.to_str());
    let (mut given, mut made) = (None, None);
    for line in buf[start..].split(|b| *b == b'\n').filter(|l| l.windows(7).any(|w| w == b"-title\"")) {
        let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
        // a forked conversation's transcript starts with the lines of the one it came from
        if v.get("sessionId").and_then(Value::as_str).is_some_and(|s| Some(s) != own) {
            continue;
        }
        let named = |key| Some(v.get(key).and_then(Value::as_str).map(tidy_title).filter(|t| !t.is_empty()));
        match v.get("type").and_then(Value::as_str) {
            Some("custom-title") => given = named("customTitle"),
            Some("ai-title") => made = named("aiTitle"),
            _ => {}
        }
    }
    if given.is_none() && made.is_none() {
        return None;
    }
    Some(given.flatten().or(made.flatten()))
}

fn tidy_title(s: &str) -> String {
    // control characters go before the spaces are joined, so none leaves a double space behind
    let printable: String = s.chars().filter(|c| !c.is_control() || c.is_whitespace()).collect();
    let clean = printable.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= TITLE_MAX {
        return clean;
    }
    format!("{}…", clean.chars().take(TITLE_MAX - 1).collect::<String>().trim_end())
}

/// The directory a session was launched in: the deepest ancestor of `cwd` (itself included)
/// whose encoding is the transcript's project folder name. Falls back to `cwd`.
fn launch_dir(cwd: &str, folder: Option<&str>) -> String {
    if let Some(folder) = folder {
        for a in Path::new(cwd).ancestors() {
            let s = a.to_string_lossy();
            let s = s.trim_end_matches(['\\', '/']);
            if !s.is_empty() && encode_dir(s).eq_ignore_ascii_case(folder) {
                return s.to_owned();
            }
        }
    }
    cwd.to_owned()
}

pub fn parse_file(path: &Path, offset: u64, state: &Value, ctx: &ClaudeCtx) -> std::io::Result<ParseOutput> {
    let managed = ctx.managed_client.or_else(|| crate::discovery::managed_host_client(path, "claudeAgent", "home"));
    let ctx = ClaudeCtx { managed_client: managed, ..*ctx };
    let folder = project_folder(path);
    let mut lines = JsonlReader::open(path, offset)?;
    let mut out = ParseOutput::default();
    // The session's first working directory is its project; later lines can carry
    // sub-directories the agent cd'd into, which would split one project into many.
    let mut root_cwd = str_at(state, "root_cwd").map(str::to_owned);
    let mut turn = str_at(state, "turn").map(str::to_owned);
    // the prompt lines read so far, decoded lazily only if this read sees a prompt line
    let mut prompts: Option<PromptRing> = None;
    let mut prompts_dirty = false;
    let own = own_session(path);
    // the turn this log's copied lines were last in: it began in another conversation's log
    let mut copied_turn = str_at(state, "copied_turn").map(str::to_owned);
    let mut carried = false;
    let mut typed = 0u64;
    let mut undated = 0u64;
    for line in lines.by_ref() {
        out.lines_total += 1;
        let Some(v) = &line.value else {
            out.warn(format!("invalid_json_at:{}", line.offset));
            continue;
        };
        if v.get("type").is_some() {
            typed += 1;
        }
        if carries_records(v) && str_at(v, "timestamp").and_then(parse_ts_ms).is_none() {
            undated += 1;
        }
        if root_cwd.is_none() {
            root_cwd = str_at(v, "cwd").filter(|s| !s.is_empty()).map(|c| launch_dir(c, folder.as_deref()));
        }
        let copied = str_at(v, "sessionId").is_some_and(|s| !s.is_empty() && own.as_deref().is_some_and(|o| o != s));
        match turn_of(v) {
            Some((id, start)) => {
                if copied {
                    copied_turn = Some(id.clone());
                }
                if let Some(mut start) = start {
                    start.own = copied_turn.as_deref() != Some(id.as_str());
                    let again = match str_at(v, "uuid") {
                        Some(u) => {
                            let ring = prompts.get_or_insert_with(|| PromptRing::from_state(state.get("prompts")));
                            if ring.contains(u) {
                                true
                            } else {
                                ring.insert(u);
                                prompts_dirty = true;
                                false
                            }
                        }
                        None => false,
                    };
                    if !again {
                        out.turns.push(start);
                    }
                }
                turn = Some(id);
            }
            // a prompt that names no turn still ends the one before it
            None if unnamed_prompt(v) => turn = None,
            None => {}
        }
        if copied && !carried && matches!(str_at(v, "type"), Some("user" | "assistant")) && v.get("isSidechain").and_then(Value::as_bool) != Some(true) {
            carried = true;
            out.carried.extend(own.clone().map(|o| (Tool::ClaudeCode, o)));
        }
        let mut recognised = false;
        // each Cowork session runs in its own scratch folder; group them as one project
        let project = if ctx.client_override == Some("cowork") { Some("Cowork".to_owned()) } else { root_cwd.clone() };
        for mut ev in usage_events(v, &ctx) {
            if project.is_some() {
                ev.project_path = project.clone();
            }
            ev.turn = turn.clone();
            out.events.push(ev);
            recognised = true;
        }
        for mut call in tool_calls(v) {
            if project.is_some() {
                call.project_path = project.clone();
            }
            call.turn = turn.clone();
            out.tool_calls.push(call);
        }
        out.tool_results.extend(tool_results(v));
        if let Some(ls) = quota_limit(v, &ctx) {
            out.stops.extend(limit_stop(v, &ls));
            out.limits.push(ls);
            recognised = true;
        }
        if recognised {
            out.lines_recognised += 1;
        }
        if out.round_full() {
            break;
        }
    }
    if out.lines_total >= 20 && typed == 0 {
        out.warn("unrecognised_no_type");
    }
    out.warn_undated(undated);
    let prompts_value = if prompts_dirty {
        prompts.as_ref().map(PromptRing::to_value).unwrap_or(Value::Null)
    } else {
        match state.get("prompts") {
            Some(Value::String(s)) if !s.is_empty() => Value::String(s.clone()),
            Some(Value::Array(a)) if !a.is_empty() => PromptRing::from_state(Some(&Value::Array(a.clone()))).to_value(),
            _ => Value::Null,
        }
    };
    let mut next_state = serde_json::Map::new();
    next_state.insert("root_cwd".into(), json!(root_cwd));
    next_state.insert("turn".into(), json!(turn));
    next_state.insert("copied_turn".into(), json!(copied_turn));
    if !prompts_value.is_null() {
        next_state.insert("prompts".into(), prompts_value);
    }
    out.state = Value::Object(next_state);
    out.next_offset = lines.finish()?;
    Ok(out)
}

fn usage_tokens(u: &Value) -> Tokens {
    let cache_1h = u.get("cache_creation").map(|c| u64_at(c, "ephemeral_1h_input_tokens")).unwrap_or(0);
    let reasoning = u.get("output_tokens_details").map(|d| u64_at(d, "thinking_tokens")).unwrap_or(0);
    Tokens {
        input: u64_at(u, "input_tokens"),
        cache_read: u64_at(u, "cache_read_input_tokens"),
        cache_write: u64_at(u, "cache_creation_input_tokens"),
        cache_write_1h: cache_1h,
        output: u64_at(u, "output_tokens"),
        reasoning,
    }
}

fn prompt_size(t: &Tokens) -> u64 {
    t.input.saturating_add(t.cache_read).saturating_add(t.cache_write)
}

fn consulted_model(it: &Value) -> Option<&str> {
    (str_at(it, "type") == Some("advisor_message")).then(|| str_at(it, "model").unwrap_or("unknown"))
}

/// SQL that is true for an advisor's event, keyed `<request key>:<model>` below; a request's own
/// key (`cc:<message id>`, `ccr:<request id>`, `ccu:<uuid>`) holds no `:` after its prefix.
pub(crate) const ADVISOR_SQL: &str = "(key GLOB 'cc:*:*' OR key GLOB 'ccr:*:*' OR key GLOB 'ccu:*:*')";

/// A line whose records need its time: a response's usage and tool calls, or a limit hit.
fn carries_records(v: &Value) -> bool {
    let usage = str_at(v, "type") == Some("assistant") && v.get("message").and_then(|m| m.get("usage")).is_some_and(Value::is_object);
    usage || v.get("quotaLimits").is_some_and(Value::is_object)
}

/// A Claude model under its Bedrock or Vertex name becomes Anthropic's id, so it is priced and
/// grouped as one model; every other id is kept as written.
fn model_id(model: &str) -> String {
    super::opencode::cloud_claude_id(model).unwrap_or_else(|| model.to_owned())
}

/// The key of the request a response line belongs to: its message id, else its request id, else
/// the line's own id.
fn request_key(v: &Value, msg: &Value) -> Option<String> {
    if let Some(id) = str_at(msg, "id") {
        Some(format!("cc:{id}"))
    } else if let Some(rid) = str_at(v, "requestId") {
        Some(format!("ccr:{rid}"))
    } else {
        str_at(v, "uuid").map(|uuid| format!("ccu:{uuid}"))
    }
}

/// Derives the client slug for a Claude Code event: Cowork override wins, K2/T3 spellings
/// normalize to `k2-code` / `t3-code`, and logs in a K2/T3 managed Claude home attribute missing,
/// `sdk-*`, or `.k2`-hosted `t3-code` entrypoints to their host.
fn client_of(v: &Value, ctx: &ClaudeCtx) -> Option<String> {
    if let Some(over) = ctx.client_override {
        return Some(over.to_owned());
    }
    let normalized = str_at(v, "entrypoint").map(str::trim).filter(|s| !s.is_empty()).map(|s| match s.to_ascii_lowercase().as_str() {
        "k2 code" | "k2-code" | "k2_code" => "k2-code".to_owned(),
        "t3 code" | "t3-code" | "t3_code" => "t3-code".to_owned(),
        _ => s.to_owned(),
    });
    if let Some(host) = ctx.managed_client {
        let replace = match normalized.as_deref() {
            None => true,
            Some(c) if c == "sdk" || c.starts_with("sdk-") => true,
            Some("t3-code") if host == "k2-code" => true,
            _ => false,
        };
        if replace {
            return Some(host.to_owned());
        }
    }
    normalized
}

/// Every iteration re-sends the conversation, so the prompt size is the largest one, not the sum.
pub(crate) fn usage_events(v: &Value, ctx: &ClaudeCtx) -> Vec<UsageEvent> {
    if str_at(v, "type") != Some("assistant") {
        return Vec::new();
    }
    let Some(msg) = v.get("message") else { return Vec::new() };
    let Some(usage) = msg.get("usage").filter(|u| u.is_object()) else { return Vec::new() };
    let raw_model = str_at(msg, "model").unwrap_or("unknown");
    if raw_model == "<synthetic>" || v.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true) {
        return Vec::new();
    }
    let model = model_id(raw_model);
    let Some(key) = request_key(v, msg) else { return Vec::new() };
    let Some(ts_ms) = str_at(v, "timestamp").and_then(parse_ts_ms) else { return Vec::new() };

    let mut tokens = usage_tokens(usage);
    let mut prompt = prompt_size(&tokens);
    let mut consulted: Vec<(&str, Tokens, u64)> = Vec::new();
    if let Some(iters) = usage.get("iterations").and_then(Value::as_array) {
        let (mut own, mut own_prompt) = (Tokens::default(), 0);
        for it in iters.iter().filter(|it| it.is_object()) {
            let t = usage_tokens(it);
            match consulted_model(it) {
                None => {
                    own.add(&t);
                    own_prompt = own_prompt.max(prompt_size(&t));
                }
                Some(m) => match consulted.iter_mut().find(|c| c.0 == m) {
                    Some(c) => {
                        c.1.add(&t);
                        c.2 = c.2.max(prompt_size(&t));
                    }
                    None => consulted.push((m, t, prompt_size(&t))),
                },
            }
        }
        // iteration objects don't carry thinking details; keep the top-level figure
        own.reasoning = tokens.reasoning;
        tokens = tokens.max(&own);
        if own_prompt > 0 {
            prompt = own_prompt;
        }
    }

    let (agent, thread_id) = subagent(v);
    let event = |key: String, model: &str, mut tokens: Tokens, request_input: u64| {
        tokens.cache_write_1h = tokens.cache_write_1h.min(tokens.cache_write);
        tokens.reasoning = tokens.reasoning.min(tokens.output);
        UsageEvent {
            key,
            ts_ms,
            tool: Tool::ClaudeCode,
            client: client_of(v, ctx),
            model: model.to_owned(),
            project_path: str_at(v, "cwd").map(str::to_owned),
            session_id: str_at(v, "sessionId").map(str::to_owned),
            request_input,
            tokens,
            web_search_requests: 0,
            speed: None,
            service_tier: str_at(usage, "service_tier").map(str::to_owned),
            inference_geo: str_at(usage, "inference_geo").map(str::to_owned),
            request_id: str_at(v, "requestId").map(str::to_owned),
            accuracy: Accuracy::Exact,
            source: ctx.source.to_owned(),
            branch: branch(v),
            agent: agent.clone(),
            thread_id: thread_id.clone(),
            limit_reset: None,
            creator: None,
            turn: None,
            effort: None,
        }
    };
    let searches = usage.get("server_tool_use").map(|s| u64_at(s, "web_search_requests")).unwrap_or(0);
    // a count past u32 means a damaged line; the whole record is dropped like an impossible token count
    let Ok(web_search_requests) = u32::try_from(searches) else {
        log::warn!("Claude record skipped: implausible web search count");
        return Vec::new();
    };
    let mut out = vec![UsageEvent {
        web_search_requests,
        speed: str_at(usage, "speed").map(str::to_owned),
        // an advisor's own effort is not logged
        effort: effort_name(str_at(v, "effort")),
        ..event(key.clone(), &model, tokens, prompt)
    }];
    // the key keeps the name as logged, so a record read before stays one record
    out.extend(consulted.into_iter().map(|(m, t, p)| event(format!("{key}:{m}"), &model_id(m), t, p)));
    out
}

/// `gitBranch` as written on every line inside a repository (empty outside one).
fn branch(v: &Value) -> Option<String> {
    str_at(v, "gitBranch").map(str::trim).filter(|b| !b.is_empty()).map(str::to_owned)
}

/// Subagent lines are marked `isSidechain` and carry the agent's id and, in newer versions,
/// its type (`attributionAgent`). Returns (agent type, agent id).
fn subagent(v: &Value) -> (Option<String>, Option<String>) {
    if v.get("isSidechain").and_then(Value::as_bool) != Some(true) {
        return (None, None);
    }
    let kind = str_at(v, "attributionAgent").map(str::trim).filter(|s| !s.is_empty()).unwrap_or("subagent");
    (Some(kind.to_owned()), str_at(v, "agentId").map(str::to_owned))
}

/// Tool calls in an assistant line: their names only, keyed by the tool-use id so copies of
/// a message (streaming duplicates, resumed sessions) count once.
fn tool_calls(v: &Value) -> Vec<ToolCall> {
    if str_at(v, "type") != Some("assistant") {
        return Vec::new();
    }
    let Some(blocks) = v.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else { return Vec::new() };
    let Some(ts_ms) = str_at(v, "timestamp").and_then(parse_ts_ms) else { return Vec::new() };
    let (agent, _) = subagent(v);
    let request = v.get("message").and_then(|m| request_key(v, m));
    blocks
        .iter()
        .filter(|b| matches!(str_at(b, "type"), Some("tool_use" | "server_tool_use")))
        .filter_map(|b| {
            let (id, name) = (str_at(b, "id")?, str_at(b, "name")?.trim());
            (!name.is_empty()).then(|| ToolCall {
                key: format!("cct:{id}"),
                ts_ms,
                tool: Tool::ClaudeCode,
                session_id: str_at(v, "sessionId").map(str::to_owned),
                project_path: str_at(v, "cwd").map(str::to_owned),
                agent: agent.clone(),
                name: name.to_owned(),
                failed: None,
                turn: None,
                request: request.clone(),
            })
        })
        .collect()
}

fn has_tool_result(v: &Value) -> bool {
    let blocks = v.get("message").and_then(|m| m.get("content")).and_then(Value::as_array);
    blocks.is_some_and(|b| b.iter().any(|b| str_at(b, "type") == Some("tool_result")))
}

/// The turn a user line belongs to. A line of the main conversation that is not a tool result
/// also gives the turn's record: the earliest one stored is when and how the turn began.
fn turn_of(v: &Value) -> Option<(String, Option<Turn>)> {
    if str_at(v, "type") != Some("user") {
        return None;
    }
    let id = format!("cc:{}", str_at(v, "promptId").filter(|p| !p.is_empty())?);
    let flag = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
    // a compaction's summary is written into the turn it happens in, dated when the summary
    // was made, which can be long before: it is no line the turn began with
    if flag("isSidechain") || flag("isCompactSummary") || has_tool_result(v) {
        return Some((id, None));
    }
    let named = str_at(v, "turnOrigin").or_else(|| v.get("origin").and_then(|o| str_at(o, "kind")));
    let origin = match named.map(|o| o.replace('-', "_")).as_deref() {
        Some(o @ ("human" | "task_notification" | "peer" | "scheduled" | "sdk")) => o.to_owned(),
        // versions that named no origin wrote the user's own prompt as a plain line
        None if !flag("isMeta") => "human".to_owned(),
        _ => "other".to_owned(),
    };
    let start = str_at(v, "timestamp").and_then(parse_ts_ms).map(|ts_ms| Turn {
        id: id.clone(),
        tool: Tool::ClaudeCode,
        session_id: str_at(v, "sessionId").map(str::to_owned),
        ts_ms,
        origin,
        own: true,
    });
    Some((id, start))
}

/// A prompt of the main conversation whose line carries no `promptId`: what follows it belongs
/// to no turn the log names. Tool results, notes and compaction summaries are no prompts.
fn unnamed_prompt(v: &Value) -> bool {
    let flag = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
    str_at(v, "type") == Some("user") && !flag("isSidechain") && !flag("isMeta") && !flag("isCompactSummary") && !has_tool_result(v)
}

fn tool_results(v: &Value) -> Vec<(String, bool)> {
    if str_at(v, "type") != Some("user") {
        return Vec::new();
    }
    let Some(blocks) = v.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else { return Vec::new() };
    blocks
        .iter()
        .filter(|b| str_at(b, "type") == Some("tool_result"))
        .filter_map(|b| {
            let id = str_at(b, "tool_use_id")?;
            Some((format!("cct:{id}"), b.get("is_error").and_then(Value::as_bool).unwrap_or(false)))
        })
        .collect()
}

fn quota_limit(v: &Value, ctx: &ClaudeCtx) -> Option<LimitSnapshot> {
    let q = v.get("quotaLimits").filter(|q| q.is_object())?;
    let status = str_at(q, "status").map(str::to_owned);
    let window = str_at(q, "rateLimitType").unwrap_or("unknown").to_owned();
    let ts_ms = str_at(v, "timestamp").and_then(parse_ts_ms)?;
    Some(LimitSnapshot {
        ts_ms,
        provider: Provider::Anthropic,
        tool: Tool::ClaudeCode,
        account: None,
        limit_id: String::new(),
        window,
        used_pct: if status.as_deref() == Some("rejected") { Some(100.0) } else { None },
        resets_at: i64_at(q, "resetsAt"),
        status,
        plan: None,
        source: ctx.source.to_owned(),
        accuracy: Accuracy::Exact,
    })
}

/// The conversation a rejected request stopped, when the line names it and the window's reset.
fn limit_stop(v: &Value, reading: &LimitSnapshot) -> Option<LimitStop> {
    let session = str_at(v, "sessionId").filter(|s| !s.is_empty())?;
    let resets_at = reading.resets_at.filter(|r| (1..=MAX_EPOCH_SECS).contains(r))?;
    (reading.status.as_deref() == Some("rejected")).then(|| LimitStop { session_id: session.to_owned(), ts_ms: reading.ts_ms, window: reading.window.clone(), resets_at })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_folder_follows_the_last_projects_folder() {
        let p = Path::new("/x/Projects/cfg/projects/-p-app/sess/subagents/agent-a.jsonl");
        assert_eq!(project_folder(p).as_deref(), Some("-p-app"));
        assert_eq!(project_folder(Path::new("/home/u/.claude/projects/-p-app/s.jsonl")).as_deref(), Some("-p-app"));
    }

    #[test]
    fn a_conversation_is_named_by_the_title_it_was_given_over_the_one_made_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let write = |lines: &[Value], pad: usize| {
            let mut text = format!("{}\n", "x".repeat(pad));
            for l in lines {
                text.push_str(&format!("{l}\n"));
            }
            std::fs::write(&path, text).unwrap();
        };
        let made = |t: &str| json!({"type": "ai-title", "aiTitle": t, "sessionId": "s"});
        let given = |t: &str| json!({"type": "custom-title", "customTitle": t, "sessionId": "s"});
        let user = json!({"type": "user", "message": {"content": "a \"-title\" in a prompt"}});
        let name = || conversation_title(&path).flatten();

        write(&[made("Fix the login"), user.clone()], 0);
        assert_eq!(name().as_deref(), Some("Fix the login"));
        write(&[given("Release notes"), made("Fix the login"), given("Release  notes\n1.7.4")], 0);
        assert_eq!(name().as_deref(), Some("Release notes 1.7.4"), "the latest name given, on one line");
        write(&[given("\u{7} Fix \u{7} the\u{1b}  bug \u{7}")], 0);
        assert_eq!(name().as_deref(), Some("Fix the bug"), "control characters leave no extra space");
        write(&[given("Release notes"), given(" ")], 0);
        assert_eq!(conversation_title(&path), Some(None), "a name taken away");
        write(std::slice::from_ref(&user), 0);
        assert_eq!(conversation_title(&path), None, "no title at the end");
        write(&[json!({"type": "custom-title", "customTitle": "Parent", "sessionId": "p"}), made("Fork")], 0);
        assert_eq!(name().as_deref(), Some("Fork"), "a fork's copy of its parent's name");
        write(&[given("Old"), user.clone()], 2 * TITLE_REACH as usize);
        assert_eq!(name().as_deref(), Some("Old"));
        let far = format!("{}\n{}\n", given("Gone"), "y".repeat(TITLE_REACH as usize));
        std::fs::write(&path, far).unwrap();
        assert_eq!(conversation_title(&path), None, "only the end is read");
        let line = given("Edge").to_string();
        let edge = format!("x\n{line}\n{}\n", "y".repeat(TITLE_REACH as usize - line.len() - 2));
        std::fs::write(&path, edge).unwrap();
        assert_eq!(name().as_deref(), Some("Edge"), "a line that starts where the reach does");
        write(&[given(&"long ".repeat(40))], 0);
        assert_eq!(name().unwrap().chars().count(), TITLE_MAX);
        assert_eq!(conversation_title(&dir.path().join("none.jsonl")), None);
    }

    #[test]
    fn a_huge_count_does_not_overflow_the_prompt_size() {
        let ev = events(json!({"input_tokens": u64::MAX, "cache_read_input_tokens": 1, "output_tokens": 1}));
        assert_eq!(ev[0].request_input, u64::MAX);
    }

    #[test]
    fn a_quota_field_that_is_not_an_object_is_no_reading() {
        let ctx = ClaudeCtx { client_override: None, managed_client: None, source: "test" };
        for q in [Value::Null, json!("rejected"), json!([])] {
            assert!(quota_limit(&json!({"timestamp": "2026-09-01T08:00:00.000Z", "quotaLimits": q}), &ctx).is_none());
        }
        let ok = json!({"timestamp": "2026-09-01T08:00:00.000Z", "quotaLimits": {"status": "rejected", "rateLimitType": "five_hour"}});
        assert_eq!(quota_limit(&ok, &ctx).unwrap().used_pct, Some(100.0));
    }

    fn line(usage: Value) -> Value {
        json!({"type": "assistant", "sessionId": "s", "requestId": "req_1", "timestamp": "2026-09-01T08:00:00.000Z",
               "message": {"id": "msg_1", "model": "claude-sonnet-5", "usage": usage}})
    }

    fn events(usage: Value) -> Vec<UsageEvent> {
        usage_events(&line(usage), &ClaudeCtx { client_override: None, managed_client: None, source: "test" })
    }

    #[test]
    fn a_web_search_count_past_u32_drops_the_record_instead_of_wrapping() {
        let ev = |n: u64| events(json!({"input_tokens": 1, "output_tokens": 1, "server_tool_use": {"web_search_requests": n}}));
        assert_eq!(ev(3)[0].web_search_requests, 3);
        assert_eq!(ev(u32::MAX as u64)[0].web_search_requests, u32::MAX);
        assert!(ev(u32::MAX as u64 + 2).is_empty());
    }

    #[test]
    fn advisor_iterations_are_a_separate_event_of_their_own_model() {
        // the documented shape: top-level totals hold the executor iterations only
        let ev = events(json!({
            "input_tokens": 1760, "cache_read_input_tokens": 412, "cache_creation_input_tokens": 0, "output_tokens": 531,
            "server_tool_use": {"web_search_requests": 1},
            "iterations": [
                {"type": "message", "input_tokens": 412, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0, "output_tokens": 89},
                {"type": "advisor_message", "model": "claude-opus-5", "input_tokens": 823, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0, "output_tokens": 1612},
                {"type": "advisor_message", "model": "claude-opus-5", "input_tokens": 900, "cache_read_input_tokens": 800, "cache_creation_input_tokens": 0, "output_tokens": 400},
                {"type": "message", "input_tokens": 1348, "cache_read_input_tokens": 412, "cache_creation_input_tokens": 0, "output_tokens": 442},
                "not an iteration"
            ]
        }));
        assert_eq!(ev.len(), 2);
        let (exec, adv) = (&ev[0], &ev[1]);
        assert_eq!((exec.key.as_str(), exec.model.as_str()), ("cc:msg_1", "claude-sonnet-5"));
        assert_eq!(exec.tokens, Tokens { input: 1760, cache_read: 412, output: 531, ..Default::default() });
        assert_eq!(exec.request_input, 1348 + 412, "the largest single prompt, not the sum");
        assert_eq!(exec.web_search_requests, 1);
        assert_eq!((adv.key.as_str(), adv.model.as_str()), ("cc:msg_1:claude-opus-5", "claude-opus-5"));
        assert_eq!(adv.tokens, Tokens { input: 1723, cache_read: 800, output: 2012, ..Default::default() });
        assert_eq!((adv.request_input, adv.web_search_requests), (1700, 0));
        assert_eq!((adv.session_id.as_deref(), adv.request_id.as_deref()), (Some("s"), Some("req_1")));
    }

    #[test]
    fn executor_only_iterations_keep_one_event_and_the_largest_prompt() {
        // two 120K prompts: neither request was over 200K
        let it = json!({"type": "message", "input_tokens": 1000, "cache_read_input_tokens": 119_000, "cache_creation_input_tokens": 0, "output_tokens": 10});
        let ev = events(json!({"input_tokens": 0, "output_tokens": 0, "iterations": [it.clone(), it]}));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].tokens, Tokens { input: 2000, cache_read: 238_000, output: 20, ..Default::default() });
        assert_eq!(ev[0].request_input, 120_000);
        // without iterations the top-level usage is the single prompt
        let ev = events(json!({"input_tokens": 5, "cache_read_input_tokens": 2000, "cache_creation_input_tokens": 1000, "output_tokens": 10}));
        assert_eq!((ev.len(), ev[0].request_input), (1, 3005));
    }

    #[test]
    fn the_archive_tells_an_advisor_event_apart_by_its_key() {
        let usage = json!({"input_tokens": 10, "output_tokens": 5, "iterations": [
            {"type": "message", "input_tokens": 10, "output_tokens": 5},
            {"type": "advisor_message", "model": "us.anthropic.claude-opus-5-v1:0", "input_tokens": 30, "output_tokens": 2}
        ]});
        // keyed by message id, by request id, and by the line's own id
        let lines = [
            json!({"type": "assistant", "sessionId": "s", "requestId": "req_1", "timestamp": "2026-09-01T08:00:00.000Z", "message": {"id": "msg_1", "model": "claude-sonnet-5", "usage": usage}}),
            json!({"type": "assistant", "sessionId": "s", "requestId": "req_2", "timestamp": "2026-09-01T08:01:00.000Z", "message": {"model": "claude-sonnet-5", "usage": usage}}),
            json!({"type": "assistant", "sessionId": "s", "uuid": "u-3", "timestamp": "2026-09-01T08:02:00.000Z", "message": {"model": "claude-sonnet-5", "usage": usage}}),
        ];
        let ctx = ClaudeCtx { client_override: None, managed_client: None, source: "test" };
        let events: Vec<UsageEvent> = lines.iter().flat_map(|l| usage_events(l, &ctx)).collect();
        let keys: Vec<&str> = events.iter().map(|e| e.key.as_str()).collect();
        let advisor = "us.anthropic.claude-opus-5-v1:0";
        assert_eq!(keys, ["cc:msg_1".to_owned(), format!("cc:msg_1:{advisor}"), "ccr:req_2".into(), format!("ccr:req_2:{advisor}"), "ccu:u-3".into(), format!("ccu:u-3:{advisor}")]);
        let mut store = crate::store::Store::open_in_memory().unwrap();
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&events).unwrap();
        tx.commit().unwrap();
        let rows: Vec<(String, bool)> = store.events_between(0, i64::MAX).unwrap().into_iter().map(|e| (e.model, e.advisor)).collect();
        let (sonnet, opus) = (("claude-sonnet-5".to_owned(), false), ("claude-opus-5".to_owned(), true));
        assert_eq!(rows, [sonnet.clone(), opus.clone(), sonnet.clone(), opus.clone(), sonnet, opus], "the advisor's own model, under Anthropic's name");
    }

    #[test]
    fn only_bedrock_and_vertex_names_of_a_claude_model_are_spelt_anew() {
        // Anthropic's ids, placeholders and other vendors' models behind an Anthropic-style endpoint
        for id in [
            "claude-opus-4-5-20251101",
            "claude-sonnet-4-5-20250929",
            "claude-haiku-4-5-20251001",
            "claude-3-5-haiku-20241022",
            "claude-3-7-sonnet-latest",
            "claude-opus-4-6",
            "claude-opus-4-6[1m]",
            "claude-sonnet-5-5",
            "claude-fable-5-1",
            "unknown",
            "glm-4.6",
            "glm-5.1",
            "kimi-k2.5",
            "kimi-k2-0905-preview",
            "deepseek-chat",
            "deepseek-v3.2",
            "qwen3-coder-plus",
            "MiniMax-M2.1",
            "gpt-5.4",
            "gemini-3.7-flash",
            "anthropic/claude-sonnet-4.5",
            "z-ai/glm-4.6",
            "mistral.devstral-2-v1:0",
            "gpt-5@2026",
        ] {
            assert_eq!(model_id(id), id, "{id}");
        }
        for (cloud, id) in [
            ("anthropic.claude-sonnet-4-5-20250929-v1:0", "claude-sonnet-4-5-20250929"),
            ("us.anthropic.claude-opus-4-1-20250805-v1:0", "claude-opus-4-1-20250805"),
            ("global.anthropic.claude-haiku-4-5-20251001-v1:0", "claude-haiku-4-5-20251001"),
            ("eu.anthropic.claude-opus-5", "claude-opus-5"),
            ("arn:aws:bedrock:us-east-1:123456789012:inference-profile/us.anthropic.claude-sonnet-4-5-20250929-v1:0", "claude-sonnet-4-5-20250929"),
            ("claude-sonnet-4-5@20250929", "claude-sonnet-4-5-20250929"),
            ("claude-opus-5@default", "claude-opus-5"),
        ] {
            assert_eq!(model_id(cloud), id, "{cloud}");
        }
        let ev = usage_events(
            &json!({"type": "assistant", "sessionId": "s", "timestamp": "2026-09-01T08:00:00.000Z", "message": {"id": "msg_1", "model": "claude-sonnet-4-5@20250929", "usage": {"input_tokens": 1, "output_tokens": 1}}}),
            &ClaudeCtx { client_override: None, managed_client: None, source: "test" },
        );
        assert_eq!((ev[0].key.as_str(), ev[0].model.as_str()), ("cc:msg_1", "claude-sonnet-4-5-20250929"));
    }

    #[test]
    fn lines_whose_time_cannot_be_read_are_counted_in_one_warning() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.jsonl");
        let lines = [
            json!({"type": "assistant", "sessionId": "s", "timestamp": "2026-09-01T08:00:00.000Z", "message": {"id": "msg_1", "model": "claude-sonnet-5", "usage": {"input_tokens": 1, "output_tokens": 1}}}),
            json!({"type": "assistant", "sessionId": "s", "timestamp": "01/09/2026 08:01", "message": {"id": "msg_2", "model": "claude-sonnet-5", "usage": {"input_tokens": 1, "output_tokens": 1}}}),
            json!({"type": "assistant", "sessionId": "s", "message": {"id": "msg_3", "model": "claude-sonnet-5", "usage": {"input_tokens": 1, "output_tokens": 1}}}),
            json!({"type": "system", "quotaLimits": {"status": "rejected", "rateLimitType": "five_hour"}}),
            // nothing to count on these
            json!({"type": "user", "sessionId": "s", "message": {"content": "hi"}}),
            json!({"type": "summary", "summary": "x"}),
        ];
        std::fs::write(&p, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let out = parse_file(&p, 0, &Value::Null, &ClaudeCtx { client_override: None, managed_client: None, source: "test" }).unwrap();
        assert_eq!((out.events.len(), out.limits.len()), (1, 0));
        assert_eq!(out.warning_count, 3);
        assert_eq!(out.warnings, ["undated_lines:3"]);
    }

    #[test]
    fn an_advisor_iteration_without_a_model_is_left_unpriced() {
        let ev = events(json!({
            "input_tokens": 10, "output_tokens": 5,
            "iterations": [{"type": "message", "input_tokens": 10, "output_tokens": 5}, {"type": "advisor_message", "input_tokens": 300, "output_tokens": 50}]
        }));
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].tokens.input, 10);
        assert_eq!((ev[1].model.as_str(), ev[1].tokens.input), ("unknown", 300));
    }

    #[test]
    fn workflow_subagent_logs_are_not_mistaken_for_main_sessions() {
        let uuid = "0199aaaa-0000-4000-8000-000000000001";
        assert_eq!(
            own_session(Path::new(&format!("/h/.claude/projects/-p/{uuid}.jsonl"))).as_deref(),
            Some(uuid)
        );
        assert_eq!(
            own_session(Path::new(&format!("/h/.claude/projects/-p/sess/subagents/{uuid}.jsonl"))),
            None
        );
        assert_eq!(
            own_session(Path::new(&format!("/h/.claude/projects/-p/sess/subagents/workflows/run-1/{uuid}.jsonl"))),
            None
        );
        assert_eq!(
            own_session(Path::new(&format!("/subagents/cfg/projects/-p/{uuid}.jsonl"))).as_deref(),
            Some(uuid),
            "only folders between projects and the file count as subagents"
        );
    }

    #[test]
    fn managed_k2_and_t3_claude_homes_attribute_sdk_missing_and_t3_entrypoints_consistently() {
        let dir = tempfile::tempdir().unwrap();
        let make = |rel: &str, entries: &[Option<&str>]| {
            let p = rel.split('/').fold(dir.path().to_path_buf(), |acc, s| acc.join(s));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let mut text = String::new();
            for (i, ep) in entries.iter().enumerate() {
                let mut v = json!({
                    "type": "assistant", "sessionId": "s", "timestamp": "2026-09-01T08:00:00.000Z",
                    "message": {"id": format!("msg_{i}"), "model": "claude-sonnet-5", "usage": {"input_tokens": 5, "output_tokens": 5}}
                });
                if let Some(e) = ep {
                    v["entrypoint"] = json!(e);
                }
                text.push_str(&format!("{v}\n"));
            }
            std::fs::write(&p, text).unwrap();
            let out = parse_file(&p, 0, &Value::Null, &ClaudeCtx { client_override: None, managed_client: None, source: "test" }).unwrap();
            out.events.into_iter().map(|e| e.client).collect::<Vec<_>>()
        };

        assert_eq!(
            make(".k2/userdata/providers/claudeAgent/c1/home/projects/-p/s.jsonl", &[None, Some("sdk-ts"), Some("sdk-cli"), Some("t3-code"), Some("K2 Code"), Some("cli")]),
            [Some("k2-code".into()), Some("k2-code".into()), Some("k2-code".into()), Some("k2-code".into()), Some("k2-code".into()), Some("cli".into())]
        );
        assert_eq!(
            make(".t3/userdata/providers/claudeAgent/c2/home/projects/-p/s.jsonl", &[None, Some("sdk-ts"), Some("t3-code")]),
            [Some("t3-code".into()), Some("t3-code".into()), Some("t3-code".into())]
        );
        assert_eq!(
            make(".claude/projects/-p/s.jsonl", &[None, Some("sdk-ts"), Some("t3-code"), Some("K2 Code")]),
            [None, Some("sdk-ts".into()), Some("t3-code".into()), Some("k2-code".into())]
        );
    }

    #[test]
    fn prompt_ring_round_trips_migrates_legacy_arrays_and_evicts_oldest() {
        for n in [0usize, 1, 2, 3, 7, 16] {
            let mut ring = PromptRing::from_state(None);
            for i in 0..n {
                assert!(ring.insert(&format!("00000000-0000-4000-8000-{i:012}")));
            }
            let encoded = ring.to_value();
            let decoded = PromptRing::from_state(Some(&encoded));
            assert_eq!(decoded.order.len(), n);
            for i in 0..n {
                assert!(decoded.contains(&format!("00000000-0000-4000-8000-{i:012}")));
            }
            assert!(!decoded.contains("unseen-uuid"));
        }
        // legacy raw UUID string array is decoded and deduplicated identically
        let legacy = json!(["u-1", "u-2", "u-1"]);
        let migrated = PromptRing::from_state(Some(&legacy));
        assert_eq!(migrated.order.len(), 2);
        assert!(migrated.contains("u-1") && migrated.contains("u-2") && !migrated.contains("u-3"));
        assert!(migrated.to_value().is_string(), "migrates to one compact string");

        // bounded FIFO eviction at PROMPTS_KEPT
        let mut ring = PromptRing::from_state(None);
        for i in 0..PROMPTS_KEPT + 5 {
            ring.insert(&format!("p-{i}"));
        }
        assert_eq!(ring.order.len(), PROMPTS_KEPT);
        assert!(!ring.contains("p-0") && !ring.contains("p-4"));
        assert!(ring.contains("p-5") && ring.contains(&format!("p-{}", PROMPTS_KEPT + 4)));
        let serialized = serde_json::to_string(&ring.to_value()).unwrap();
        assert!(serialized.len() < 60_000, "compact digest string instead of ~200 KB of raw UUIDs: {} bytes", serialized.len());
    }
}
