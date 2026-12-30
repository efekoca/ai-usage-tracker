//! Codex rollout parser (`<CODEX_HOME>/{sessions,archived_sessions}/YYYY/MM/DD/rollout-*.jsonl`).
//! Used by both the Codex CLI and the Codex desktop app. Newer Codex compresses a finished
//! rollout into `rollout-*.jsonl.zst`; its lines and keys are the same.
//!
//! Format notes:
//! * `session_meta.payload`: `id`, `cwd`, `originator`, `git.branch`, `source`, `parent_thread_id`,
//!   `forked_from_id`, `session_id` (the root thread). Subagent rollouts have
//!   `source: {"subagent": …}`; their requests count toward the root session.
//! * Only the first `session_meta` belongs to the file. A fork or a subagent started with forked
//!   context first copies the source thread's history (its `session_meta`, `token_count`,
//!   `item_completed`, …) in one burst with new timestamps. `thread_settings_applied` names the
//!   thread that owns what follows (Codex ≥ 0.152); older logs end a copy at the first pause.
//! * `thread_settings_applied.thread_settings.service_tier` comes before each turn's requests:
//!   `priority` is the tier Codex's model list names Fast, priced as `fast`; `default` is
//!   Standard. Logs without it have no tier and are priced at Standard.
//! * `turn_context.effort` is the turn's reasoning effort; `thread_settings.reasoning_effort` says
//!   the same where a log has no `turn_context` yet.
//! * `token_count`: `info.last_token_usage` (this request) and `info.total_token_usage`
//!   (cumulative). `input_tokens` includes cached input, `output_tokens` includes reasoning.
//! * De-dup keys come from content, so copied history, rewritten and moved files all map to the
//!   same rows: `cx:<fork root>:t<cumulative totals>` for usage, `cxt:i<call id>` for actions.
//!   Versions before 0.2.5 keyed rows by byte offset; a file read from its start reports those
//!   keys as stale so they are replaced in the same transaction.
//! * `rate_limits`: `primary`/`secondary` `{used_percent, window_minutes, resets_at}`,
//!   `plan_type`, `limit_id`. Windows are classified by `window_minutes`, not by slot. Older
//!   Codex wrote `resets_in_seconds` (from the line's time) instead of `resets_at`, and before
//!   that flat `primary_used_percent`, `primary_window_minutes` and the same for `secondary`.
//! * `task_started` opens a turn and `task_complete` or `turn_aborted` closes it; every request and
//!   action lies between them. `root_turn_id` is the turn of the main thread that set it off, so a
//!   subagent's work counts toward the prompt that started it. `started_at` (epoch seconds) stays
//!   the same in a copy, unlike the line's own time.
//! * `session_meta.creator_account_id` (Codex ≥ 0.157) is the account selected when the thread
//!   started. It is never updated: a resumed thread or a desktop account switch goes on under
//!   another account, so it only vouches for the first requests (see `State::vouch_for`).

use super::{effort_name, f64_at, i64_at, str_at, u64_at, JsonlReader, ParseOutput};
use crate::accounts::{MAIN_LIMIT, SAME_WINDOW_S};
use crate::model::{account_digest, parse_ts_ms, window_name, Accuracy, LimitSnapshot, LimitStop, Provider, Tokens, Tool, ToolCall, Turn, UsageEvent, MAX_EPOCH_SECS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const SOURCE: &str = "codex_rollout";

/// Copied history is written in one burst; a line this long after the previous one comes from
/// the file's own thread.
const COPY_BURST_MS: i64 = 1_000;
/// A thread whose first request comes later than this after it started may have been resumed
/// or switched to another account in between.
const FRESH_MS: i64 = 15 * 60_000;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    own: Option<String>,
    owner: Option<String>,
    threads: BTreeMap<String, Thread>,
    model: Option<String>,
    last_total: Option<String>,
    last_line_ms: Option<i64>,
    /// The session id the offset keys of versions before 0.2.5 used.
    legacy: Option<String>,
    /// The owner was named by the log itself (`thread_settings_applied`, `item_completed`).
    marked: bool,
    /// The last thread whose `session_meta` had no `forked_from_id`: older Codex starts a copy
    /// with the source's own `session_meta`, which names the source.
    unsourced: Option<String>,
    /// A read from the start stopped after a round; the next round still replays.
    replaying: bool,
    /// Digest of the account that started the file's own thread, while its requests still
    /// show they were sent by it.
    vouch: Option<String>,
    started_ms: Option<i64>,
    /// The limit window of the first requests the creator vouches for.
    vouch_reset: Option<i64>,
    /// A request of the file's own thread was seen.
    asked: bool,
    /// The open turn ([`Turn::id`]).
    turn: Option<String>,
    /// The fullest window of the last main reading and its reset, for the turn the limit ends.
    fullest: Option<(String, i64)>,
    /// A response or a turn was seen in the file.
    began: bool,
    /// The file starts from a compacted history (a guardian review going on from the one before):
    /// until its first response or turn, a count repeats the last request of that history.
    carried: bool,
    /// The service tier of the last `thread_settings_applied`.
    tier: Option<String>,
    /// The reasoning effort of the last `turn_context`.
    effort: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Thread {
    cwd: Option<String>,
    originator: Option<String>,
    branch: Option<String>,
    agent: Option<String>,
    parent: Option<String>,
    root: Option<String>,
    forked_from: Option<String>,
}

struct Who {
    thread: String,
    session: String,
    agent: Option<String>,
    cwd: Option<String>,
    branch: Option<String>,
    originator: Option<String>,
}

impl State {
    fn own_id(&self, path: &Path) -> String {
        self.own.clone().or_else(|| session_id_from_filename(path)).unwrap_or_default()
    }

    fn owner_id(&self, path: &Path) -> String {
        self.owner.clone().unwrap_or_else(|| self.own_id(path))
    }

    fn in_copy(&self, path: &Path) -> bool {
        self.owner.as_ref().is_some_and(|o| *o != self.own_id(path))
    }

    /// Only the file's own thread or one whose `session_meta` was copied here can own lines;
    /// `/review` forwards a child's items with the child's id into the parent's log.
    fn take_owner(&mut self, id: &str, path: &Path) {
        if id == self.own_id(path) || self.threads.contains_key(id) {
            self.owner = Some(id.to_owned());
            self.marked = true;
        }
    }

    /// A marked owner keeps its own id, so sibling forks stay apart; otherwise the fork root,
    /// which every copy of the line agrees on even when the copy hides where it ended.
    fn key_thread(&self, id: &str) -> String {
        if self.marked { id.to_owned() } else { self.fork_root(id) }
    }

    /// The first thread of the fork chain: a request keeps this key in every copy of its history.
    fn fork_root(&self, id: &str) -> String {
        let mut cur = id.to_owned();
        for _ in 0..64 {
            match self.threads.get(&cur).and_then(|t| t.forked_from.clone()) {
                Some(next) if next != cur => cur = next,
                _ => break,
            }
        }
        cur
    }

    /// The creator vouches only for requests sent soon after the thread started, while they
    /// stay in the same limit window: a switch to another account changes it.
    fn vouch_for(&mut self, ts_ms: i64, reset: Option<i64>) {
        if self.vouch.is_none() {
            return;
        }
        if !self.asked {
            self.asked = true;
            if self.started_ms.is_none_or(|s| ts_ms - s > FRESH_MS) {
                self.vouch = None;
                return;
            }
        }
        match (reset, self.vouch_reset) {
            (Some(r), None) => self.vouch_reset = Some(r),
            (Some(r), Some(v)) if r.abs_diff(v) > SAME_WINDOW_S.unsigned_abs() => self.vouch = None,
            _ => {}
        }
    }

    /// A request that reports no window is vouched for only while the thread is fresh: later
    /// the account may have changed without a sign.
    fn vouched(&self, ts_ms: i64, reset: Option<i64>) -> Option<String> {
        let fresh = self.started_ms.is_some_and(|s| ts_ms - s <= FRESH_MS);
        self.vouch.clone().filter(|_| reset.is_some() || fresh)
    }

    fn who(&self, path: &Path) -> Who {
        let own = self.own_id(path);
        let id = self.owner_id(path);
        let base = self.threads.get(&own).cloned().unwrap_or_default();
        let t = self.threads.get(&id).cloned().unwrap_or_default();
        let session = match &t.agent {
            Some(_) => t.root.clone().filter(|r| *r != id).or(t.parent.clone()).unwrap_or_else(|| id.clone()),
            None => id.clone(),
        };
        Who {
            session,
            agent: t.agent,
            cwd: t.cwd.or(base.cwd),
            branch: t.branch.or(base.branch),
            originator: client_of(t.originator.or(base.originator).as_deref(), path),
            thread: id,
        }
    }
}

pub fn parse_file(path: &Path, offset: u64, state: &Value) -> std::io::Result<ParseOutput> {
    let mut st: State = serde_json::from_value(state.clone()).unwrap_or_default();
    if st.legacy.is_none() {
        st.legacy = session_id_from_filename(path).or_else(|| rollout_stem(path).map(str::to_owned));
    }
    let replay = offset == 0 || st.replaying;
    let mut lines = JsonlReader::open(path, offset)?;
    let mut out = ParseOutput::default();
    let mut typed = 0u64;
    let mut undated = 0u64;
    let mut stopped = false;

    for line in lines.by_ref() {
        out.lines_total += 1;
        let Some(v) = &line.value else {
            out.warn(format!("invalid_json_at:{}", line.offset));
            continue;
        };
        let Some(kind) = str_at(v, "type") else { continue };
        typed += 1;
        let p = v.get("payload").unwrap_or(&Value::Null);
        let ts_ms = str_at(v, "timestamp").and_then(parse_ts_ms);
        if let (Some(t), Some(l)) = (ts_ms, st.last_line_ms)
            && t - l >= COPY_BURST_MS
            && st.in_copy(path)
        {
            st.owner = None;
            st.marked = false;
        }
        match (kind, str_at(p, "type")) {
            ("session_meta", _) => {
                if let Some(id) = str_at(p, "id") {
                    let t = thread_of(p);
                    if let Some(src) = st.unsourced.take().filter(|s| s != id)
                        && let Some(prev) = st.threads.get_mut(&src)
                    {
                        prev.forked_from = Some(id.to_owned());
                    }
                    if t.forked_from.is_none() && t.agent.is_none() {
                        st.unsourced = Some(id.to_owned());
                    }
                    let forked = t.forked_from.is_some() && t.agent.is_none();
                    st.threads.entry(id.to_owned()).or_insert(t);
                    if st.own.is_none() {
                        if forked {
                            out.carried.push((Tool::Codex, id.to_owned()));
                        }
                        st.own = Some(id.to_owned());
                        st.vouch = str_at(p, "creator_account_id").filter(|a| !a.is_empty()).map(account_digest);
                        st.started_ms = str_at(p, "timestamp").and_then(parse_ts_ms).or(ts_ms);
                    }
                    st.owner = Some(id.to_owned());
                    st.marked = false;
                    st.legacy = Some(id.to_owned());
                }
                out.lines_recognised += 1;
            }
            ("turn_context", _) => {
                if let Some(m) = str_at(p, "model") {
                    st.model = Some(m.to_owned());
                }
                st.effort = effort_name(str_at(p, "effort"));
                if let Some(c) = str_at(p, "cwd") {
                    let id = st.owner_id(path);
                    st.threads.entry(id).or_default().cwd = Some(c.to_owned());
                }
                out.lines_recognised += 1;
            }
            ("compacted", _) => {
                if !st.began {
                    st.carried = true;
                }
            }
            ("response_item", _) => {
                st.began = true;
                st.carried = false;
            }
            ("event_msg", Some("task_started")) => {
                st.began = true;
                st.carried = false;
                let own = str_at(p, "turn_id").filter(|t| !t.is_empty());
                let who = st.who(path);
                // a subagent's task is part of the turn that set it off; a version that does not
                // name that turn leaves the task in none
                let root = str_at(p, "root_turn_id").filter(|t| !t.is_empty()).or(own.filter(|_| who.agent.is_none()));
                st.turn = root.map(|r| format!("cx:{r}"));
                let began = i64_at(p, "started_at").filter(|s| (1..=MAX_EPOCH_SECS).contains(s)).map(|s| s * 1000).or(ts_ms);
                // the log of the thread whose own turn is the root records it: the main thread's, or
                // a subagent's that Codex groups as a turn of its own (a guardian resumed by itself)
                if let (Some(id), Some(ts_ms), true) = (st.turn.clone(), began, root == own) {
                    let trigger = p.get("turn_attribution").and_then(|a| str_at(a, "turn_trigger"));
                    let origin = if matches!(trigger, None | Some("composer" | "edit_user_message")) { "human" } else { "other" };
                    out.turns.push(Turn { id, tool: Tool::Codex, session_id: Some(who.session), ts_ms, origin: origin.to_owned(), own: true });
                }
                out.lines_recognised += 1;
            }
            ("event_msg", Some("task_complete" | "turn_aborted")) => {
                st.turn = None;
                let limit = p.get("error").and_then(|e| str_at(e, "codex_error_info")) == Some("usage_limit_exceeded");
                if let (true, Some(ts_ms), Some((window, resets_at)), false) = (limit, ts_ms, st.fullest.clone(), st.in_copy(path)) {
                    out.stops.push(LimitStop { session_id: st.who(path).session, ts_ms, window, resets_at });
                }
            }
            ("event_msg", Some("thread_settings_applied")) => {
                if let Some(id) = str_at(p, "thread_id") {
                    st.take_owner(id, path);
                }
                let settings = p.get("thread_settings");
                if st.model.is_none()
                    && let Some(m) = settings.and_then(|s| str_at(s, "model"))
                {
                    st.model = Some(m.to_owned());
                }
                if st.effort.is_none() {
                    st.effort = settings.and_then(|s| effort_name(str_at(s, "reasoning_effort")));
                }
                st.tier = settings.and_then(|s| str_at(s, "service_tier")).filter(|t| !t.is_empty()).map(str::to_owned);
            }
            ("event_msg", Some("token_count")) => {
                if replay {
                    out.stale_events.push(format!("cx:{}:{}", st.legacy.as_deref().unwrap_or_default(), line.offset));
                }
                let mut recognised = false;
                let rl = p.get("rate_limits").filter(|r| r.is_object());
                if ts_ms.is_none() && (rl.is_some() || p.get("info").is_some_and(|i| !i.is_null())) {
                    undated += 1;
                }
                let reset = rl.zip(ts_ms).and_then(|(rl, ts)| longest_reset(rl, ts));
                if let Some(ts_ms) = ts_ms
                    && !st.in_copy(path)
                {
                    st.vouch_for(ts_ms, reset);
                }
                if let (Some(info), Some(ts_ms)) = (p.get("info").filter(|i| !i.is_null()), ts_ms) {
                    let total = info.get("total_token_usage").filter(|t| t.is_object()).map(totals_key);
                    if total.is_some() && total == st.last_total {
                        recognised = true;
                    } else if let Some(last) = info.get("last_token_usage") {
                        st.last_total = total.clone();
                        if !st.carried && u64_at(last, "input_tokens").saturating_add(u64_at(last, "output_tokens")) > 0 {
                            let who = st.who(path);
                            let key = match total {
                                Some(t) => format!("cx:{}:t{t}", st.key_thread(&who.thread)),
                                None => format!("cx:{}:o{}", who.thread, line.offset),
                            };
                            let creator = if st.in_copy(path) {
                                out.copies.push((out.events.len(), st.legacy.clone().unwrap_or_default()));
                                None
                            } else {
                                st.vouched(ts_ms, reset)
                            };
                            let mut e = event(&who, &st, key, ts_ms, last);
                            e.limit_reset = reset;
                            e.creator = creator;
                            out.events.push(e);
                        }
                        recognised = true;
                    }
                }
                if let (Some(rl), Some(ts_ms)) = (rl, ts_ms) {
                    if !st.in_copy(path) {
                        rate_limits(rl, ts_ms, &mut out.limits);
                        // a reading of another limit (`premium`) has no windows and changes nothing
                        if let Some((w, _, r)) = main_windows(rl, ts_ms).into_iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                            st.fullest = Some((w, r));
                        }
                    } else if replay {
                        rate_limits(rl, ts_ms, &mut out.stale_limits);
                    }
                    recognised = true;
                }
                if recognised {
                    out.lines_recognised += 1;
                }
            }
            ("event_msg", Some("item_completed")) => {
                if replay {
                    out.stale_tool_calls.push(format!("cxt:{}:{}", st.legacy.as_deref().unwrap_or_default(), line.offset));
                }
                if let Some(id) = str_at(p, "thread_id") {
                    st.take_owner(id, path);
                }
                let completed = i64_at(p, "completed_at_ms").filter(|&ms| ms > 0).or(ts_ms);
                if let Some(item) = p.get("item")
                    && let Some(mut call) = action(&st.who(path), line.offset, completed.unwrap_or_default(), item)
                {
                    call.turn = st.turn.clone();
                    if completed.is_some() {
                        out.tool_calls.push(call);
                        out.lines_recognised += 1;
                    } else {
                        undated += 1;
                    }
                }
            }
            _ => {}
        }
        if ts_ms.is_some() {
            st.last_line_ms = ts_ms;
        }
        if out.round_full() {
            stopped = true;
            break;
        }
    }
    st.replaying = replay && stopped;
    if out.lines_total >= 20 && typed == 0 {
        out.warn("unrecognised_no_type");
    }
    out.warn_undated(undated);
    lines.warn_damage(&mut out);
    out.state = serde_json::to_value(&st).unwrap_or(Value::Null);
    out.next_offset = lines.finish()?;
    Ok(out)
}

fn normalize_originator(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "k2 code" | "k2-code" | "k2_code" => "k2-code".into(),
        "t3 code" | "t3-code" | "t3_code" => "t3-code".into(),
        _ => trimmed.to_owned(),
    }
}

fn is_generic_originator(client: &str) -> bool {
    matches!(
        client.to_ascii_lowercase().as_str(),
        "codex" | "codex_cli_rs" | "codex_exec" | "codex_app_server" | "codex-app-server"
    )
}

/// Normalizes K2/T3 originators and infers `k2-code` / `t3-code` when a rollout lives inside a
/// K2/T3 managed Codex shadow home with a missing or generic originator.
fn client_of(originator: Option<&str>, path: &Path) -> Option<String> {
    let normalized = originator.map(str::trim).filter(|s| !s.is_empty()).map(normalize_originator);
    if let Some(host) = crate::discovery::managed_host_client(path, "codex", "shadow") {
        let replace = match normalized.as_deref() {
            None => true,
            Some(c) if is_generic_originator(c) => true,
            Some("t3-code") if host == "k2-code" => true,
            _ => false,
        };
        if replace {
            return Some(host.to_owned());
        }
    }
    normalized
}

fn thread_of(p: &Value) -> Thread {
    let id = |k: &str| str_at(p, k).filter(|s| !s.is_empty()).map(str::to_owned);
    Thread {
        cwd: id("cwd"),
        originator: id("originator"),
        branch: p.get("git").and_then(|g| str_at(g, "branch")).map(str::trim).filter(|b| !b.is_empty()).map(str::to_owned),
        agent: p.get("source").and_then(subagent_label),
        parent: id("parent_thread_id"),
        root: id("session_id"),
        forked_from: id("forked_from_id"),
    }
}

/// The cumulative totals: identical in a thread's own log and in any copy of it.
fn totals_key(t: &Value) -> String {
    format!(
        "{}-{}-{}-{}-{}",
        u64_at(t, "input_tokens"),
        u64_at(t, "cached_input_tokens"),
        u64_at(t, "cache_write_input_tokens"),
        u64_at(t, "output_tokens"),
        u64_at(t, "reasoning_output_tokens")
    )
}

fn event(who: &Who, st: &State, key: String, ts_ms: i64, last: &Value) -> UsageEvent {
    let input_all = u64_at(last, "input_tokens");
    let cached = u64_at(last, "cached_input_tokens");
    let cache_write = u64_at(last, "cache_write_input_tokens");
    let output = u64_at(last, "output_tokens");
    let reasoning = u64_at(last, "reasoning_output_tokens").min(output);
    UsageEvent {
        key,
        ts_ms,
        tool: Tool::Codex,
        client: who.originator.clone(),
        model: st.model.clone().unwrap_or_else(|| "unknown".into()),
        project_path: who.cwd.clone(),
        session_id: Some(who.session.clone()),
        tokens: Tokens {
            input: input_all.saturating_sub(cached).saturating_sub(cache_write),
            cache_read: cached,
            cache_write,
            cache_write_1h: 0,
            output,
            reasoning,
        },
        request_input: input_all,
        web_search_requests: 0,
        speed: (st.tier.as_deref() == Some("priority")).then(|| "fast".into()),
        service_tier: st.tier.clone(),
        inference_geo: None,
        request_id: None,
        accuracy: Accuracy::Exact,
        source: SOURCE.into(),
        branch: who.branch.clone(),
        agent: who.agent.clone(),
        thread_id: who.agent.is_some().then(|| who.thread.clone()),
        limit_reset: None,
        creator: None,
        turn: st.turn.clone(),
        effort: st.effort.clone(),
    }
}

/// `{"subagent": "review"}`, `{"subagent": {"other": "guardian"}}`,
/// `{"subagent": {"thread_spawn": {…, "agent_role": "explorer"}}}` → the subagent's type.
/// A plain source (`"cli"`, `"vscode"`, …) is the main agent.
fn subagent_label(source: &Value) -> Option<String> {
    let sub = source.get("subagent")?;
    let label = match sub {
        Value::String(s) => s.clone(),
        Value::Object(o) => match (o.get("other"), o.get("thread_spawn")) {
            (Some(Value::String(s)), _) => s.clone(),
            (_, Some(spawn)) => str_at(spawn, "agent_role").unwrap_or("thread_spawn").to_owned(),
            _ => o.keys().next().cloned().unwrap_or_default(),
        },
        _ => String::new(),
    };
    let label = label.trim();
    Some(if label.is_empty() { "subagent".to_owned() } else { label.to_owned() })
}

/// One completed action (command, file change, MCP tool call, web search, …) by name and
/// outcome. Messages, reasoning and compaction items are not actions and are skipped.
fn action(who: &Who, offset: u64, ts_ms: i64, item: &Value) -> Option<ToolCall> {
    let status = str_at(item, "status");
    let (name, failed) = match str_at(item, "type")? {
        // a non-zero exit code counts as an error, as Claude Code reports it for its shell
        "CommandExecution" => ("shell".to_owned(), Some(status == Some("failed") || i64_at(item, "exit_code").is_some_and(|c| c != 0))),
        "FileChange" => ("apply_patch".to_owned(), Some(matches!(status, Some("failed" | "declined")))),
        "McpToolCall" => {
            let server = str_at(item, "server").unwrap_or("unknown");
            let tool = str_at(item, "tool").unwrap_or("unknown");
            let is_error = item.get("result").and_then(|r| r.get("isError")).and_then(Value::as_bool) == Some(true);
            (format!("mcp__{server}__{tool}"), Some(status == Some("failed") || is_error))
        }
        "WebSearch" => ("web_search".to_owned(), None),
        "Extension" => (str_at(item, "kind").map(|k| k.replace('.', "_")).unwrap_or_else(|| "extension".into()), None),
        "ImageView" => ("view_image".to_owned(), None),
        _ => return None,
    };
    let key = match str_at(item, "id") {
        Some(id) => format!("cxt:i{id}"),
        None => format!("cxt:{}:o{offset}", who.thread),
    };
    Some(ToolCall {
        key,
        ts_ms,
        tool: Tool::Codex,
        session_id: Some(who.session.clone()),
        project_path: who.cwd.clone(),
        agent: who.agent.clone(),
        name,
        failed,
        turn: None,
        request: None,
    })
}

/// One window of a reading: (minutes, used %, reset in epoch seconds).
fn window(rl: &Value, slot: &str, ts_ms: i64) -> Option<(i64, Option<f64>, Option<i64>)> {
    match rl.get(slot).filter(|w| w.is_object()) {
        Some(w) => {
            let reset = i64_at(w, "resets_at").or_else(|| i64_at(w, "resets_in_seconds").map(|s| (ts_ms / 1000).saturating_add(s)));
            Some((i64_at(w, "window_minutes")?, f64_at(w, "used_percent"), reset))
        }
        None => Some((i64_at(rl, &format!("{slot}_window_minutes"))?, f64_at(rl, &format!("{slot}_used_percent")), None)),
    }
}

/// The readings of the file's own thread from `offset`, a line's start, by the rules of a whole
/// read: `own` is that thread, and `copying` starts the read inside history copied from another
/// one, which then lasts until the log hands the lines back as a whole read would.
pub(crate) fn own_limits(path: &Path, offset: u64, own: Option<&str>, copying: bool) -> std::io::Result<Vec<LimitSnapshot>> {
    // no thread has this id, so the lines are another's until the log says otherwise
    let st = State { own: own.map(str::to_owned), owner: copying.then(|| "?".to_owned()), ..Default::default() };
    let (mut state, mut offset, mut out) = (serde_json::to_value(&st).unwrap_or(Value::Null), offset, Vec::new());
    loop {
        let round = parse_file(path, offset, &state)?;
        let more = round.round_full() && round.next_offset > offset;
        out.extend(round.limits);
        if !more {
            return Ok(out);
        }
        (state, offset) = (round.state, round.next_offset);
    }
}

/// The main limit's windows in a reading: (name, used %, reset in epoch seconds).
pub(crate) fn main_windows(rl: &Value, ts_ms: i64) -> Vec<(String, f64, i64)> {
    if str_at(rl, "limit_id").is_some_and(|l| l != MAIN_LIMIT) {
        return Vec::new();
    }
    ["primary", "secondary"]
        .iter()
        .filter_map(|slot| window(rl, slot, ts_ms))
        .filter_map(|(minutes, pct, reset)| Some((window_name(minutes)?, pct?, reset?)))
        .collect()
}

/// When the longest window of the main limit resets: the window a request counted toward.
fn longest_reset(rl: &Value, ts_ms: i64) -> Option<i64> {
    if str_at(rl, "limit_id").is_some_and(|l| l != MAIN_LIMIT) {
        return None;
    }
    ["primary", "secondary"]
        .iter()
        .filter_map(|slot| window(rl, slot, ts_ms))
        .filter_map(|(minutes, _, reset)| Some((minutes, reset?)))
        .max_by_key(|(minutes, _)| *minutes)
        .map(|(_, reset)| reset)
}

fn rate_limits(rl: &Value, ts_ms: i64, out: &mut Vec<LimitSnapshot>) {
    let plan = str_at(rl, "plan_type").map(str::to_owned);
    let limit_id = str_at(rl, "limit_id").unwrap_or("codex").to_owned();
    for slot in ["primary", "secondary"] {
        let Some((minutes, used_pct, resets_at)) = window(rl, slot, ts_ms) else { continue };
        let Some(window) = window_name(minutes) else { continue };
        out.push(LimitSnapshot {
            ts_ms,
            provider: Provider::OpenAI,
            tool: Tool::Codex,
            account: None,
            limit_id: limit_id.clone(),
            window,
            used_pct,
            resets_at,
            status: str_at(rl, "rate_limit_reached_type").map(|s| format!("reached:{s}")),
            plan: plan.clone(),
            source: SOURCE.into(),
            accuracy: Accuracy::Exact,
        });
    }
}

/// The file name without `.jsonl` or `.jsonl.zst`.
fn rollout_stem(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let name = name.strip_suffix(".zst").unwrap_or(name);
    Some(name.strip_suffix(".jsonl").unwrap_or(name))
}

/// `rollout-2026-06-21T11-36-07-<uuid>.jsonl` → `<uuid>` (fallback before `session_meta` is seen).
fn session_id_from_filename(path: &Path) -> Option<String> {
    let rest = rollout_stem(path)?.strip_prefix("rollout-")?;
    // timestamp is 19 chars: YYYY-MM-DDTHH-MM-SS
    rest.get(20..).filter(|s| s.len() >= 32).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_is_taken_from_rollout_filename() {
        let p = Path::new("rollout-2026-06-21T11-36-07-019ee952-a384-76a3-bc8c-63d9865696b7.jsonl");
        assert_eq!(session_id_from_filename(p).as_deref(), Some("019ee952-a384-76a3-bc8c-63d9865696b7"));
        let packed = Path::new("rollout-2026-06-21T11-36-07-019ee952-a384-76a3-bc8c-63d9865696b7.jsonl.zst");
        assert_eq!(session_id_from_filename(packed).as_deref(), Some("019ee952-a384-76a3-bc8c-63d9865696b7"));
        assert_eq!(session_id_from_filename(Path::new("other.jsonl")), None);
    }

    #[test]
    fn older_reading_shapes_are_read_like_the_current_one() {
        let ts = 1_789_000_000_000;
        let read = |rl: Value| {
            let mut out = Vec::new();
            rate_limits(&rl, ts, &mut out);
            (out.iter().map(|l| (l.window.clone(), l.used_pct, l.resets_at)).collect::<Vec<_>>(), longest_reset(&rl, ts))
        };
        let current = serde_json::json!({"primary": {"used_percent": 12.5, "window_minutes": 300, "resets_at": 1_789_003_600}, "secondary": {"used_percent": 40.0, "window_minutes": 10080, "resets_at": 1_789_300_000}});
        assert_eq!(read(current), (vec![("five_hour".into(), Some(12.5), Some(1_789_003_600)), ("seven_day".into(), Some(40.0), Some(1_789_300_000))], Some(1_789_300_000)));
        let relative = serde_json::json!({"primary": {"used_percent": 12.5, "window_minutes": 300, "resets_in_seconds": 3600}, "secondary": {"used_percent": 40.0, "window_minutes": 10080, "resets_in_seconds": 300_000}});
        assert_eq!(read(relative), (vec![("five_hour".into(), Some(12.5), Some(1_789_003_600)), ("seven_day".into(), Some(40.0), Some(1_789_300_000))], Some(1_789_300_000)));
        let flat = serde_json::json!({"primary_used_percent": 12.5, "secondary_used_percent": 40.0, "primary_to_secondary_ratio_percent": 20.0, "primary_window_minutes": 300, "secondary_window_minutes": 10080});
        assert_eq!(read(flat), (vec![("five_hour".into(), Some(12.5), None), ("seven_day".into(), Some(40.0), None)], None));
        assert_eq!(read(serde_json::json!({"primary": null, "secondary": {"used_percent": 1.0}})), (vec![], None));
    }

    #[test]
    fn records_whose_time_cannot_be_read_are_counted_in_one_warning() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let id = "0199aaaa-bbbb-7ccc-8ddd-eeeeffff0009";
        let p = dir.path().join(format!("rollout-2026-09-01T10-00-00-{id}.jsonl"));
        let usage = |total: u64| json!({"total_token_usage": {"input_tokens": total, "output_tokens": 10}, "last_token_usage": {"input_tokens": 100, "output_tokens": 10}});
        let lines = [
            json!({"timestamp": "2026-09-01T10:00:00.000Z", "type": "session_meta", "payload": {"id": id, "cwd": "/w"}}),
            json!({"timestamp": "2026-09-01T10:00:01.000Z", "type": "event_msg", "payload": {"type": "token_count", "info": usage(100), "rate_limits": null}}),
            json!({"type": "event_msg", "payload": {"type": "token_count", "info": usage(200), "rate_limits": {"primary": {"used_percent": 5.0, "window_minutes": 300, "resets_at": 1_789_000_000}}}}),
            json!({"timestamp": "never", "type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "CommandExecution", "id": "call_1", "status": "completed", "exit_code": 0}}}),
            // no action, so nothing is lost
            json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "AgentMessage", "id": "m1"}}}),
        ];
        std::fs::write(&p, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let out = parse_file(&p, 0, &Value::Null).unwrap();
        assert_eq!((out.events.len(), out.limits.len(), out.tool_calls.len()), (1, 0, 0));
        assert_eq!((out.warning_count, out.warnings.as_slice()), (2, &["undated_lines:2".to_owned()][..]));
    }

    #[test]
    fn a_turn_the_usage_limit_ends_is_a_stop_of_the_fullest_main_window_even_in_a_later_read() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let id = "0199aaaa-bbbb-7ccc-8ddd-eeeeffff0010";
        let p = dir.path().join(format!("rollout-2026-11-09T11-36-42-{id}.jsonl"));
        let main = json!({"limit_id": "codex", "primary": {"used_percent": 100.0, "window_minutes": 300, "resets_at": 1_794_228_269}, "secondary": {"used_percent": 41.0, "window_minutes": 10080, "resets_at": 1_794_650_450}, "rate_limit_reached_type": null});
        let first = [
            json!({"timestamp": "2026-11-09T09:50:00.000Z", "type": "session_meta", "payload": {"id": id, "cwd": "/w"}}),
            json!({"timestamp": "2026-11-09T09:53:16.000Z", "type": "event_msg", "payload": {"type": "token_count", "info": null, "rate_limits": main}}),
            // another limit's reading right after it has no windows
            json!({"timestamp": "2026-11-09T09:53:16.100Z", "type": "event_msg", "payload": {"type": "token_count", "info": null, "rate_limits": {"limit_id": "premium", "primary": null, "secondary": null}}}),
        ];
        let body = |lines: &[serde_json::Value]| lines.iter().map(|l| format!("{l}\n")).collect::<String>();
        std::fs::write(&p, body(&first)).unwrap();
        let out = parse_file(&p, 0, &Value::Null).unwrap();
        assert!(out.stops.is_empty());
        let end = [
            json!({"timestamp": "2026-11-09T09:53:16.655Z", "type": "event_msg", "payload": {"type": "task_complete", "error": {"message": "You've hit your usage limit.", "codex_error_info": "usage_limit_exceeded"}}}),
            json!({"timestamp": "2026-11-09T09:54:00.000Z", "type": "event_msg", "payload": {"type": "task_complete", "error": null}}),
        ];
        let offset = std::fs::metadata(&p).unwrap().len();
        std::fs::write(&p, body(&first) + &body(&end)).unwrap();
        let out = parse_file(&p, offset, &out.state).unwrap();
        assert_eq!(out.stops, [LimitStop { session_id: id.into(), ts_ms: parse_ts_ms("2026-11-09T09:53:16.655Z").unwrap(), window: "five_hour".into(), resets_at: 1_794_228_269 }]);
    }

    #[test]
    fn a_damaged_reset_time_ends_the_vouch_without_overflowing() {
        let mut st = State { vouch: Some("a".into()), started_ms: Some(0), ..Default::default() };
        st.vouch_for(1, Some(i64::MAX));
        st.vouch_for(2, Some(i64::MIN));
        assert_eq!(st.vouch, None);
    }

    #[test]
    fn k2_and_t3_codex_originators_are_normalized_and_inferred_for_shadow_homes() {
        let regular = Path::new("/h/.codex/sessions/2026/12/20/rollout-x.jsonl");
        let k2_shadow = Path::new("/h/.k2/userdata/providers/codex/c1/shadow/sessions/2026/12/20/rollout-x.jsonl");
        let t3_shadow = Path::new("/h/.t3/dev/providers/codex/c2/shadow/sessions/2026/12/20/rollout-x.jsonl");

        assert_eq!(client_of(Some("K2 Code"), regular).as_deref(), Some("k2-code"));
        assert_eq!(client_of(Some("T3 Code"), regular).as_deref(), Some("t3-code"));
        assert_eq!(client_of(Some("codex_cli_rs"), regular).as_deref(), Some("codex_cli_rs"));
        assert_eq!(client_of(None, regular), None);

        assert_eq!(client_of(None, k2_shadow).as_deref(), Some("k2-code"));
        assert_eq!(client_of(Some("codex_cli_rs"), k2_shadow).as_deref(), Some("k2-code"));
        assert_eq!(client_of(Some("codex_exec"), k2_shadow).as_deref(), Some("k2-code"));
        assert_eq!(client_of(Some("T3 Code"), k2_shadow).as_deref(), Some("k2-code"));
        assert_eq!(client_of(Some("Codex Desktop"), k2_shadow).as_deref(), Some("Codex Desktop"));

        assert_eq!(client_of(None, t3_shadow).as_deref(), Some("t3-code"));
        assert_eq!(client_of(Some("codex_cli_rs"), t3_shadow).as_deref(), Some("t3-code"));
        assert_eq!(client_of(Some("K2 Code"), t3_shadow).as_deref(), Some("k2-code"));
    }
}
