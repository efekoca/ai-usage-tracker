//! Normalised usage records. Never holds prompt or response content, only metadata and counts.

use serde::{Deserialize, Serialize};

/// The product that produced the usage. Cowork sessions are Claude Code under the hood,
/// so they share `ClaudeCode` and are told apart by [`UsageEvent::client`]; the Antigravity
/// app, IDE and CLI likewise share `Antigravity`. OpenCode runs models of many providers and
/// keeps the provider it used as its client (`anthropic`, `openrouter`, `github-copilot`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    ClaudeCode,
    Codex,
    ClaudeDesktop,
    Antigravity,
    // one word, as `as_str` writes it; 0.6.0 sent `open_code`
    #[serde(rename = "opencode", alias = "open_code")]
    OpenCode,
}

impl Tool {
    pub const ALL: [Tool; 5] = [Tool::ClaudeCode, Tool::Codex, Tool::ClaudeDesktop, Tool::Antigravity, Tool::OpenCode];

    pub fn as_str(self) -> &'static str {
        match self {
            Tool::ClaudeCode => "claude_code",
            Tool::Codex => "codex",
            Tool::ClaudeDesktop => "claude_desktop",
            Tool::Antigravity => "antigravity",
            Tool::OpenCode => "opencode",
        }
    }
    pub fn parse(s: &str) -> Option<Tool> {
        match s {
            "claude_code" => Some(Tool::ClaudeCode),
            "codex" => Some(Tool::Codex),
            "claude_desktop" => Some(Tool::ClaudeDesktop),
            "antigravity" => Some(Tool::Antigravity),
            "opencode" => Some(Tool::OpenCode),
            _ => None,
        }
    }
    /// Whose plan the usage counts toward. `None` for OpenCode: its records do not say whether
    /// a request went through a subscription or an API key.
    pub fn provider(self) -> Option<Provider> {
        match self {
            Tool::ClaudeCode | Tool::ClaudeDesktop => Some(Provider::Anthropic),
            Tool::Codex => Some(Provider::OpenAI),
            Tool::Antigravity => Some(Provider::Google),
            Tool::OpenCode => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Anthropic,
    #[serde(rename = "openai")]
    OpenAI,
    Google,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAI => "openai",
            Provider::Google => "google",
        }
    }
    pub fn parse(s: &str) -> Option<Provider> {
        match s {
            "anthropic" => Some(Provider::Anthropic),
            "openai" => Some(Provider::OpenAI),
            "google" => Some(Provider::Google),
            _ => None,
        }
    }
}

/// How trustworthy a number is. Shown to the user next to every figure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accuracy {
    /// Written by the tool itself into its own log.
    Exact,
    /// Derived or computed by us (e.g. a user-defined threshold, a share of a window).
    Estimated,
    /// Recorded by this app's own opt-in live capture.
    Captured,
}

impl Accuracy {
    pub fn as_str(self) -> &'static str {
        match self {
            Accuracy::Exact => "exact",
            Accuracy::Estimated => "estimated",
            Accuracy::Captured => "captured",
        }
    }
    /// An unrecognised value is never trusted as exact.
    pub fn parse(s: &str) -> Accuracy {
        match s {
            "exact" => Accuracy::Exact,
            "captured" => Accuracy::Captured,
            _ => Accuracy::Estimated,
        }
    }
}

/// Token counts normalised so that the categories never overlap:
/// `input` is *uncached* prompt input only, `cache_read`/`cache_write` are separate,
/// and `output` includes reasoning/thinking (which is billed as output by both providers).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub cache_read: u64,
    /// All cache-write tokens, regardless of TTL.
    pub cache_write: u64,
    /// Subset of `cache_write` written with a 1-hour TTL (Anthropic only).
    pub cache_write_1h: u64,
    pub output: u64,
    /// Subset of `output` spent on reasoning/thinking, when the tool reports it.
    pub reasoning: u64,
}

impl Tokens {
    // saturating, so an absurd count from a damaged log cannot overflow
    pub fn total(&self) -> u64 {
        self.input.saturating_add(self.cache_read).saturating_add(self.cache_write).saturating_add(self.output)
    }
    pub fn add(&mut self, o: &Tokens) {
        self.input = self.input.saturating_add(o.input);
        self.cache_read = self.cache_read.saturating_add(o.cache_read);
        self.cache_write = self.cache_write.saturating_add(o.cache_write);
        self.cache_write_1h = self.cache_write_1h.saturating_add(o.cache_write_1h);
        self.output = self.output.saturating_add(o.output);
        self.reasoning = self.reasoning.saturating_add(o.reasoning);
    }
    /// Field-wise maximum — used to merge repeated streaming snapshots of one response.
    pub fn max(&self, o: &Tokens) -> Tokens {
        Tokens {
            input: self.input.max(o.input),
            cache_read: self.cache_read.max(o.cache_read),
            cache_write: self.cache_write.max(o.cache_write),
            cache_write_1h: self.cache_write_1h.max(o.cache_write_1h),
            output: self.output.max(o.output),
            reasoning: self.reasoning.max(o.reasoning),
        }
    }
}

/// One billable model response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageEvent {
    /// Globally unique de-duplication key (e.g. `cc:<message id>`, `cx:<session>:<offset>`).
    pub key: String,
    /// Unix epoch milliseconds, UTC.
    pub ts_ms: i64,
    pub tool: Tool,
    /// Finer-grained origin: Claude Code `entrypoint`, Codex `originator`, or `cowork`.
    pub client: Option<String>,
    pub model: String,
    /// Working directory of the session; kept locally only.
    pub project_path: Option<String>,
    pub session_id: Option<String>,
    pub tokens: Tokens,
    /// Size of the full prompt for this request (selects long-context price tiers).
    pub request_input: u64,
    pub web_search_requests: u32,
    pub speed: Option<String>,
    pub service_tier: Option<String>,
    pub inference_geo: Option<String>,
    /// Provider request id (Anthropic `req_…`) — links a captured event to its log copy.
    pub request_id: Option<String>,
    pub accuracy: Accuracy,
    /// Parser that produced the record (`claude_code_jsonl`, `codex_rollout`, …).
    pub source: String,
    /// Git branch the tool reported for this request (Claude Code: per request; Codex: at the
    /// start of the session). `None` outside a repository or when the tool does not say.
    pub branch: Option<String>,
    /// Subagent type when a subagent made the request (`general-purpose`, `guardian`, …);
    /// `None` for the main conversation.
    pub agent: Option<String>,
    /// The subagent's own conversation id. `session_id` is always the parent session, so a
    /// subagent's requests count toward the session that started it.
    pub thread_id: Option<String>,
    /// Codex: when the longest limit window reported with this request resets (epoch seconds).
    /// Every account has its own windows, so this tells accounts apart (see `accounts`).
    pub limit_reset: Option<i64>,
    /// Codex: [`account_digest`] of the account that started the session, set only on requests
    /// sent right after it started and before its limit window changed. Claude: the
    /// [`claude_account`] its telemetry event names.
    pub creator: Option<String>,
    /// The turn the request belongs to ([`Turn::id`]), when the log says.
    pub turn: Option<String>,
    /// The reasoning effort the request was sent with, as the tool names it (`medium`, `max`, …).
    pub effort: Option<String>,
}

/// One prompt and everything it set off, as the tool's own log groups it (Claude Code's
/// `promptId`, Codex's root turn). Only when it began and what began it; never the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// `cc:<prompt id>` or `cx:<root turn id>`.
    pub id: String,
    pub tool: Tool,
    pub session_id: Option<String>,
    pub ts_ms: i64,
    /// `human`, `task_notification`, `peer`, `scheduled`, `sdk` or `other`.
    pub origin: String,
    /// Whether the conversation's own log gave this record; `false` for a part of it copied
    /// into another conversation's log.
    pub own: bool,
}

/// A plan limit turning a conversation's request down, as Claude Code writes it into that
/// conversation's own log: which conversation, which window, and when the window starts again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitStop {
    pub session_id: String,
    pub ts_ms: i64,
    /// `five_hour`, `seven_day`, …
    pub window: String,
    /// Unix epoch seconds.
    pub resets_at: i64,
}

/// One tool call or tool action, by name only (never its input or output).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// Globally unique de-duplication key (`cct:<tool_use id>`, `cxt:<thread>:<offset>`).
    pub key: String,
    pub ts_ms: i64,
    pub tool: Tool,
    pub session_id: Option<String>,
    pub project_path: Option<String>,
    pub agent: Option<String>,
    /// Tool name as the tool reports it (`Bash`, `Edit`, `mcp__<server>__<tool>`, `shell`, …).
    pub name: String,
    /// Whether the call returned an error, when the log says (`None` = not known yet).
    pub failed: Option<bool>,
    /// The turn the call was made in ([`Turn::id`]), when the log says.
    pub turn: Option<String>,
    /// The request that made the call ([`UsageEvent::key`]), when the log says.
    pub request: Option<String>,
}

/// A point-in-time reading of a plan limit window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitSnapshot {
    pub ts_ms: i64,
    pub provider: Provider,
    pub tool: Tool,
    pub account: Option<String>,
    /// Provider-specific limit family (Codex `limit_id`), empty when not applicable.
    pub limit_id: String,
    /// `five_hour`, `seven_day`, or `<n>m` for unrecognised durations.
    pub window: String,
    /// 0–100, `None` when only a status is known.
    pub used_pct: Option<f64>,
    /// Unix epoch seconds.
    pub resets_at: Option<i64>,
    /// `allowed`, `allowed_warning`, `rejected`, … when reported.
    pub status: Option<String>,
    pub plan: Option<String>,
    pub source: String,
    pub accuracy: Accuracy,
}

/// Account ids are kept only as this one-way digest: enough to tell accounts apart.
pub fn account_digest(id: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(id.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// A Claude account: the digest of its plan's organisation id, which every Claude source names
/// (in one spelling, so case and spaces do not split one account in two).
pub fn claude_account(org: &str) -> String {
    account_digest(&org.trim().to_ascii_lowercase())
}

/// A digest made by [`account_digest`].
pub fn is_account_digest(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The `8-4-4-4-12` hex form Anthropic gives account and organisation ids.
pub fn is_uuid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5 && parts.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// What Claude Code reports to the status line about a conversation's prompt cache misses so
/// far (`prompt_cache`, 2.1.251 and later; causes from 2.1.260). The bridge writes one each time
/// the counts change, so two in a row tell what happened in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheMissReport {
    pub session_id: String,
    pub ts_ms: i64,
    /// When the latest miss happened, as Claude Code reports it.
    pub last_miss_ms: Option<i64>,
    pub requests: u64,
    /// Requests that re-processed content the cache already held, compaction aside.
    pub misses: u64,
    /// Rebuilds after a compaction or a clearing of old tool results, which Claude Code expects.
    pub rebuilds: u64,
    /// Tokens the misses wrote to the cache again.
    pub recached_tokens: u64,
    /// How many misses had each cause, by Claude Code's own name for it.
    pub causes: Vec<(String, u64)>,
}

/// Evidence that a session ran on an account (a digest): the Claude desktop app lists each
/// Code-tab session under the account it ran it with.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionAccount {
    pub tool: Tool,
    pub session_id: String,
    pub account: String,
}

/// The latest time accepted from any source: the year 3000, in epoch seconds.
pub const MAX_EPOCH_SECS: i64 = 32_503_680_000;

/// How far ahead of the clock a reading may be dated (clock drift between processes and machines).
pub const MAX_CLOCK_SKEW_MS: i64 = 86_400_000;

impl LimitSnapshot {
    /// A reading dated before 1970 or ahead of the clock, or with an impossible window, is damaged:
    /// stored, it would outrank every real reading as the newest one.
    pub fn is_damaged(&self, now_ms: i64) -> bool {
        let window = self.window.strip_suffix('m').and_then(|n| n.parse::<i64>().ok());
        let pct = self.used_pct.is_some_and(|p| !(0.0..=1000.0).contains(&p));
        !(0..=now_ms.saturating_add(MAX_CLOCK_SKEW_MS)).contains(&self.ts_ms) || window.is_some_and(|m| !(1..=MAX_WINDOW_MINUTES).contains(&m)) || pct
    }

    /// The reset time in milliseconds; `None` for a time outside 1970–3000 (a damaged record).
    pub fn resets_at_ms(&self) -> Option<i64> {
        self.resets_at.filter(|r| (0..=MAX_EPOCH_SECS).contains(r)).map(|r| r * 1000)
    }

    /// A window shown again after it reset, which says nothing about the time it was taken.
    pub fn shown_after_reset(&self) -> bool {
        self.resets_at_ms().is_some_and(|r| r + SHOWN_AFTER_RESET_MS < self.ts_ms)
    }
}

/// A Claude Code status line can show a window's last values again after it reset, stamped with
/// the time they were shown; a reading taken this long after its own reset is one of those.
pub(crate) const SHOWN_AFTER_RESET_MS: i64 = 2 * 60_000;

/// The longest limit window accepted: a year. Anything else is a damaged reading.
pub const MAX_WINDOW_MINUTES: i64 = 366 * 1440;

/// `None` for a duration no limit window has (zero, negative or over a year).
pub fn window_name(minutes: i64) -> Option<String> {
    Some(match minutes {
        300 => "five_hour".into(),
        1440 => "one_day".into(),
        10080 => "seven_day".into(),
        43200 => "thirty_day".into(), // seen on the ChatGPT Go plan
        m if (1..=MAX_WINDOW_MINUTES).contains(&m) => format!("{m}m"),
        _ => return None,
    })
}

pub fn parse_ts_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_and_providers_reach_the_ui_under_the_names_the_archive_uses() {
        for t in Tool::ALL {
            // a new tool fails to compile here until it is listed above
            match t {
                Tool::ClaudeCode | Tool::Codex | Tool::ClaudeDesktop | Tool::Antigravity | Tool::OpenCode => {}
            }
            let json = serde_json::to_string(&t).unwrap();
            assert_eq!(json, format!("\"{}\"", t.as_str()));
            assert_eq!(serde_json::from_str::<Tool>(&json).unwrap(), t);
            assert_eq!(Tool::parse(t.as_str()), Some(t));
        }
        assert_eq!(serde_json::from_str::<Tool>("\"open_code\"").unwrap(), Tool::OpenCode, "what 0.6.0 sent");
        for p in [Provider::Anthropic, Provider::OpenAI, Provider::Google] {
            match p {
                Provider::Anthropic | Provider::OpenAI | Provider::Google => {}
            }
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{}\"", p.as_str()));
            assert_eq!(Provider::parse(p.as_str()), Some(p));
        }
    }

    #[test]
    fn unknown_accuracy_is_not_exact() {
        for a in [Accuracy::Exact, Accuracy::Estimated, Accuracy::Captured] {
            assert_eq!(Accuracy::parse(a.as_str()), a);
        }
        assert_eq!(Accuracy::parse("EXACT"), Accuracy::Estimated);
        assert_eq!(Accuracy::parse(""), Accuracy::Estimated);
    }
}
