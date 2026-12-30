//! Local SQLite archive (`%LOCALAPPDATA%\AIUsageTracker\tracker.db`). Records stay here even
//! after the source tools delete or rotate their logs. No content columns exist by design.

use crate::model::{Accuracy, CacheMissReport, LimitSnapshot, LimitStop, Provider, SessionAccount, Tokens, Tool, ToolCall, Turn, UsageEvent, MAX_CLOCK_SKEW_MS, MAX_EPOCH_SECS, MAX_WINDOW_MINUTES};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub type Result<T> = std::result::Result<T, rusqlite::Error>;

/// An archive a newer build migrated: this build does not know all its tables, and a write could
/// leave them out of step.
#[derive(Debug)]
pub struct NewerArchive;

impl std::fmt::Display for NewerArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the archive was saved by a newer version of the app")
    }
}

impl std::error::Error for NewerArchive {}

pub fn is_newer_archive(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::ToSqlConversionFailure(inner) if inner.is::<NewerArchive>())
}

const MIGRATIONS: &[&str] = &[
    r#"
    CREATE TABLE project (
        id      INTEGER PRIMARY KEY,
        path    TEXT NOT NULL UNIQUE,
        name    TEXT NOT NULL,
        hidden  INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE usage_event (
        key            TEXT PRIMARY KEY,
        ts_ms          INTEGER NOT NULL,
        tool           TEXT NOT NULL,
        client         TEXT,
        model          TEXT NOT NULL,
        project_id     INTEGER REFERENCES project(id),
        session_id     TEXT,
        input          INTEGER NOT NULL DEFAULT 0,
        cache_read     INTEGER NOT NULL DEFAULT 0,
        cache_write    INTEGER NOT NULL DEFAULT 0,
        cache_write_1h INTEGER NOT NULL DEFAULT 0,
        output         INTEGER NOT NULL DEFAULT 0,
        reasoning      INTEGER NOT NULL DEFAULT 0,
        request_input  INTEGER NOT NULL DEFAULT 0,
        web_search     INTEGER NOT NULL DEFAULT 0,
        speed          TEXT,
        service_tier   TEXT,
        inference_geo  TEXT,
        accuracy       TEXT NOT NULL,
        source         TEXT NOT NULL
    );
    CREATE INDEX usage_event_ts ON usage_event(ts_ms);
    CREATE TABLE limit_snapshot (
        id        INTEGER PRIMARY KEY,
        ts_ms     INTEGER NOT NULL,
        provider  TEXT NOT NULL,
        tool      TEXT NOT NULL,
        account   TEXT NOT NULL DEFAULT '',
        limit_id  TEXT NOT NULL DEFAULT '',
        window    TEXT NOT NULL,
        used_pct  REAL,
        resets_at INTEGER,
        status    TEXT,
        plan      TEXT,
        source    TEXT NOT NULL,
        accuracy  TEXT NOT NULL,
        UNIQUE(source, account, limit_id, window, ts_ms)
    );
    CREATE INDEX limit_snapshot_ts ON limit_snapshot(ts_ms);
    CREATE TABLE file_checkpoint (
        path         TEXT PRIMARY KEY,
        file_id      TEXT NOT NULL,
        parser       TEXT NOT NULL,
        size         INTEGER NOT NULL,
        mtime_ms     INTEGER NOT NULL,
        offset       INTEGER NOT NULL,
        state        TEXT,
        warnings     INTEGER NOT NULL DEFAULT 0,
        last_warning TEXT,
        updated_ms   INTEGER NOT NULL
    );
    CREATE TABLE setting (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    "#,
    // v2: request ids link captured events to their log copies; re-read Claude transcripts.
    r#"
    ALTER TABLE usage_event ADD COLUMN request_id TEXT;
    CREATE INDEX usage_event_req ON usage_event(request_id);
    CREATE INDEX usage_event_session ON usage_event(session_id);
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl');
    "#,
    // v3: projects keyed by the session's first directory; re-read Claude transcripts.
    r#"
    ALTER TABLE project ADD COLUMN display_path TEXT;
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl');
    "#,
    // v4: Cowork grouped into one project; re-read Codex for the original path spelling.
    r#"
    DELETE FROM file_checkpoint WHERE parser IN ('codex_rollout', 'cowork_jsonl');
    "#,
    // v5: re-read Claude logs to keep pricing modifiers from any copy and audit utilization.
    r#"
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'cowork_audit');
    "#,
    // v6: subagent transcripts belong to their session's launch directory; re-read Claude Code.
    r#"
    DELETE FROM file_checkpoint WHERE parser = 'claude_code_jsonl';
    "#,
    // v7: branch, subagent and tool calls (names only, never input or output); re-read logs.
    r#"
    ALTER TABLE usage_event ADD COLUMN branch TEXT;
    ALTER TABLE usage_event ADD COLUMN agent TEXT;
    ALTER TABLE usage_event ADD COLUMN thread_id TEXT;
    CREATE TABLE tool_call (
        key        TEXT PRIMARY KEY,
        ts_ms      INTEGER NOT NULL,
        tool       TEXT NOT NULL,
        session_id TEXT,
        project_id INTEGER REFERENCES project(id),
        agent      TEXT,
        name       TEXT NOT NULL,
        failed     INTEGER
    );
    CREATE INDEX tool_call_ts ON tool_call(ts_ms);
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'codex_rollout');
    "#,
    // v8: an older build that opens a v7 database re-reads the logs without filling the v7
    // columns and saves its checkpoints again; read once more so they are filled.
    r#"
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'codex_rollout');
    "#,
    // v9: Codex keys come from content, so copied fork history merges with its source.
    r#"
    INSERT INTO setting(key, value) VALUES('repair.codex_keys', '1') ON CONFLICT(key) DO UPDATE SET value = '1';
    DELETE FROM file_checkpoint WHERE parser = 'codex_rollout';
    "#,
    // v10: 0.2.4's Codex keys are replaced by fork-root keys; offset keys are replaced per file.
    r#"
    DELETE FROM usage_event WHERE tool = 'codex' AND source = 'codex_rollout' AND key GLOB 'cx:*:t*';
    DELETE FROM tool_call WHERE tool = 'codex' AND key GLOB 'cxt:*:i*';
    DELETE FROM setting WHERE key = 'repair.codex_keys';
    DELETE FROM file_checkpoint WHERE parser = 'codex_rollout';
    "#,
    // v11: an older import accepted web search counts past u32, which no real log holds; the
    // row may also carry a real log's tokens (merged by key), so only the count is dropped
    "UPDATE usage_event SET web_search = 0 WHERE web_search < 0 OR web_search > 4294967295;",
    // v12: Codex accounts. Each request's limit window and vouched creator are read from the
    // logs; `owner` is what `accounts::resolve` derives from them and is never imported.
    r#"
    ALTER TABLE usage_event ADD COLUMN limit_reset INTEGER;
    ALTER TABLE usage_event ADD COLUMN creator TEXT;
    ALTER TABLE usage_event ADD COLUMN owner TEXT;
    ALTER TABLE limit_snapshot ADD COLUMN owner TEXT;
    DELETE FROM file_checkpoint WHERE parser = 'codex_rollout';
    "#,
    // v13: Claude accounts. Claude's logs name no account, so the evidence is kept apart: the
    // sessions the Claude desktop app lists under an account, which account a Claude config
    // folder was signed in to while the app watched it, and the folder each session's log lies
    // in. The desktop history's organisation ids become digests at start-up (`digest_desktop_orgs`).
    r#"
    CREATE TABLE IF NOT EXISTS account_session (
        tool       TEXT NOT NULL,
        session_id TEXT NOT NULL,
        account    TEXT NOT NULL,
        PRIMARY KEY (tool, session_id, account)
    );
    CREATE TABLE IF NOT EXISTS signin_span (
        root    TEXT NOT NULL,
        account TEXT,
        from_ms INTEGER NOT NULL,
        to_ms   INTEGER NOT NULL,
        PRIMARY KEY (root, from_ms)
    );
    CREATE TABLE IF NOT EXISTS session_root (
        tool       TEXT NOT NULL,
        session_id TEXT NOT NULL,
        root       TEXT NOT NULL,
        PRIMARY KEY (tool, session_id)
    );
    CREATE INDEX IF NOT EXISTS usage_event_tool_owner ON usage_event(tool, owner);
    "#,
    // v14: the Claude desktop app names its session folders after account ids; files under them
    // are kept under digests (`discovery::file_key`), so they are read again under that name
    r#"
    DELETE FROM file_checkpoint WHERE parser IN ('claude_desktop_session', 'cowork_jsonl', 'cowork_audit')
        AND (path LIKE '%claude-code-sessions%' OR path LIKE '%local-agent-mode-sessions%');
    "#,
    // v15: each report of a conversation's prompt cache misses Claude Code gives its status line,
    // with the causes so far as JSON; keyed by its time and counts, so a log read again adds nothing
    r#"
    CREATE TABLE IF NOT EXISTS cache_miss_report (
        session_id   TEXT NOT NULL,
        misses       INTEGER NOT NULL,
        rebuilds     INTEGER NOT NULL,
        ts_ms        INTEGER NOT NULL,
        requests     INTEGER NOT NULL,
        recached     INTEGER NOT NULL,
        last_miss_ms INTEGER,
        causes       TEXT NOT NULL,
        PRIMARY KEY (session_id, ts_ms, misses, rebuilds)
    );
    CREATE INDEX IF NOT EXISTS cache_miss_report_ts ON cache_miss_report(ts_ms);
    "#,
    // v16: turns. Each request and tool call names the prompt that set it off, and `turn` keeps
    // when that prompt came and what kind it was, never its text; re-read the logs that say so.
    r#"
    ALTER TABLE usage_event ADD COLUMN turn TEXT;
    ALTER TABLE tool_call ADD COLUMN turn TEXT;
    CREATE TABLE IF NOT EXISTS turn (
        id         TEXT PRIMARY KEY,
        tool       TEXT NOT NULL,
        session_id TEXT,
        ts_ms      INTEGER NOT NULL,
        origin     TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS turn_ts ON turn(ts_ms);
    CREATE INDEX IF NOT EXISTS turn_session ON turn(session_id);
    CREATE INDEX IF NOT EXISTS usage_event_turn ON usage_event(turn);
    CREATE INDEX IF NOT EXISTS tool_call_turn ON tool_call(turn);
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'codex_rollout');
    "#,
    // v17: which conversation a plan limit stopped, as its own log says; a reading alone names
    // no conversation, and two accounts can be stopped at the same moment. And which request
    // made each tool call, so a filter that keeps the request keeps its calls. And which
    // conversations began with another one's history.
    r#"
    ALTER TABLE tool_call ADD COLUMN request TEXT;
    CREATE TABLE IF NOT EXISTS session_carried (
        tool       TEXT NOT NULL,
        session_id TEXT NOT NULL,
        PRIMARY KEY (tool, session_id)
    );
    CREATE TABLE IF NOT EXISTS limit_stop (
        session_id TEXT NOT NULL,
        ts_ms      INTEGER NOT NULL,
        window     TEXT NOT NULL,
        resets_at  INTEGER NOT NULL,
        PRIMARY KEY (session_id, ts_ms, window)
    );
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'codex_rollout');
    "#,
    // v18: the status-line file is read again, for reports a build before this one passed over
    "DELETE FROM file_checkpoint WHERE parser = 'statusline_capture';",
    // v19: turns are built again from the logs alone. A build at v16 to v18 could derive a turn
    // wrongly, and a read keeps a turn once it is known, so what such a build stored is dropped
    // whole and every log read again; a request whose log is gone is then in no turn, as nothing
    // is left to check what was stored for it against.
    r#"
    UPDATE usage_event SET turn = NULL WHERE turn IS NOT NULL;
    UPDATE tool_call SET turn = NULL, request = NULL WHERE turn IS NOT NULL OR request IS NOT NULL;
    DELETE FROM turn;
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'codex_rollout');
    "#,
    // v20: a turn's record says whether the conversation's own log gave it, so a part copied into
    // another log cannot move the start; what was stored without that is built again.
    r#"
    DROP TABLE IF EXISTS turn;
    CREATE TABLE turn (
        id         TEXT PRIMARY KEY,
        tool       TEXT NOT NULL,
        session_id TEXT,
        ts_ms      INTEGER NOT NULL,
        origin     TEXT NOT NULL,
        own        INTEGER NOT NULL,
        origin_key INTEGER NOT NULL
    );
    CREATE INDEX turn_ts ON turn(ts_ms);
    CREATE INDEX turn_session ON turn(session_id);
    UPDATE usage_event SET turn = NULL WHERE turn IS NOT NULL;
    UPDATE tool_call SET turn = NULL, request = NULL WHERE turn IS NOT NULL OR request IS NOT NULL;
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'codex_rollout');
    "#,
    // v21: Codex's service tier is read from its logs, so requests sent at Fast are priced as such.
    "DELETE FROM file_checkpoint WHERE parser = 'codex_rollout';",
    // v22: Antigravity requests that only a conversation's steps record are counted, so every
    // conversation is read again.
    "DELETE FROM file_checkpoint WHERE parser = 'antigravity_db';",
    // v23: K2 Code and T3 Code share one client slug across Claude, Codex and Antigravity; re-read
    // K2/T3 managed logs and Claude workflow subagent logs so client and session_root sync cleanly.
    r#"
    UPDATE usage_event SET client = 'k2-code' WHERE client = 'K2 Code';
    UPDATE usage_event SET client = 't3-code' WHERE client = 'T3 Code';
    DELETE FROM file_checkpoint
     WHERE (parser = 'claude_code_jsonl'
            AND (path LIKE '%/providers/claudeAgent/%' OR path LIKE '%\providers\claudeAgent\%'
                 OR path LIKE '%/subagents/workflows/%' OR path LIKE '%\subagents\workflows\%'))
        OR (parser = 'codex_rollout'
            AND (path LIKE '%/providers/codex/%' OR path LIKE '%\providers\codex\%'))
        OR (parser = 'antigravity_db'
            AND (path LIKE '%/providers/antigravity/%' OR path LIKE '%\providers\antigravity\%'));
    "#,
    // v24: the reasoning effort of each request, read from the logs that are still there
    r#"
    ALTER TABLE usage_event ADD COLUMN effort TEXT;
    DELETE FROM file_checkpoint WHERE parser IN ('claude_code_jsonl', 'cowork_jsonl', 'codex_rollout');
    "#,
];

/// Covering indexes for latest-limit, account-owner and per-pool reading lookups. Created with
/// `IF NOT EXISTS` outside `MIGRATIONS` so `user_version` stays compatible with older builds and
/// backups while still upgrading existing archives on open.
fn ensure_indexes(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS limit_snapshot_group
             ON limit_snapshot(provider, owner, tool, account, limit_id, window, source, ts_ms, resets_at, plan);
         CREATE INDEX IF NOT EXISTS limit_snapshot_pool
             ON limit_snapshot(provider, limit_id, window, ts_ms, owner, used_pct, resets_at);
         CREATE INDEX IF NOT EXISTS limit_snapshot_source_ts
             ON limit_snapshot(source, ts_ms);
         CREATE INDEX IF NOT EXISTS limit_snapshot_provider_owner_ts
             ON limit_snapshot(provider, owner, ts_ms, tool, limit_id, window, used_pct, resets_at);",
    )
}

/// Highest `project.id` ever assigned before pruning, so pruned project ids are never reused for
/// unrelated future projects (keeping settings such as per-project budgets bound to their project).
const PROJECT_HIGH_WATER: &str = "project.high_water_id";

fn project_high_water(conn: &Connection) -> Result<i64> {
    let raw: Option<String> = conn.query_row("SELECT value FROM setting WHERE key = ?1", [PROJECT_HIGH_WATER], |r| r.get(0)).optional()?;
    Ok(raw.and_then(|s| s.parse::<i64>().ok()).filter(|&n| n > 0).unwrap_or(0))
}

fn next_project_base(conn: &Connection) -> Result<i64> {
    let cur: i64 = conn.query_row("SELECT COALESCE(MAX(id), 0) FROM project", [], |r| r.get(0))?;
    Ok(cur.max(project_high_water(conn)?))
}

/// How long the sign-in of a Claude config folder may go unseen and still count as unchanged: the
/// app looks every 30 seconds while it runs, so a longer gap means it was closed or asleep.
pub const SIGNIN_GAP_MS: i64 = 10 * 60_000;

/// Claude desktop's usage history names an organisation, kept as a digest like every account id;
/// rows an older version stored or a backup brings with the raw id are converted.
fn digest_desktop_orgs(conn: &Connection) -> Result<()> {
    let mut raw: Vec<String> = Vec::new();
    let mut st = conn.prepare("SELECT DISTINCT account FROM limit_snapshot WHERE source = 'claude_plan_history' AND account <> ''")?;
    for a in st.query_map([], |r| r.get::<_, String>(0))? {
        let a = a?;
        if !crate::model::is_account_digest(&a) {
            raw.push(a);
        }
    }
    if raw.is_empty() {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    for a in &raw {
        // the same moment already stored with the digest wins
        tx.execute("UPDATE OR IGNORE limit_snapshot SET account = ?2 WHERE source = 'claude_plan_history' AND account = ?1", params![a, crate::model::claude_account(a)])?;
        tx.execute("DELETE FROM limit_snapshot WHERE source = 'claude_plan_history' AND account = ?1", [a])?;
    }
    tx.commit()
}

const MAX_IMPORTED_COUNT: i64 = 1_000_000_000_000;
/// Imported times must fall between 1970 and 3000 (milliseconds; reset times are seconds).
const MAX_IMPORTED_MS: i64 = 32_503_680_000_000;

thread_local! {
    static CLOCK_SHIFT_MS: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// Moves the clock this thread's reads and writes go by, so a test can see what a later run does.
#[doc(hidden)]
pub fn shift_clock_for_tests(ms: i64) {
    CLOCK_SHIFT_MS.with(|c| c.set(ms));
}

/// The newest reading time accepted now: a little ahead of the clock for drift, never far ahead.
pub(crate) fn latest_accepted_ms() -> i64 {
    chrono::Utc::now().timestamp_millis() + CLOCK_SHIFT_MS.with(std::cell::Cell::get) + MAX_CLOCK_SKEW_MS
}

/// The Claude config folder of each session an archive's logs came from (`schema`: main or other).
fn claude_session_roots(conn: &Connection, schema: &str) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    let mut st = conn.prepare(&format!("SELECT path FROM {schema}.file_checkpoint WHERE parser = 'claude_code_jsonl' AND typeof(path) = 'text'"))?;
    for path in st.query_map([], |r| r.get::<_, String>(0))? {
        if let Some((root, session)) = crate::accounts::claude_log_session(Path::new(&path?)) {
            crate::accounts::note_root(&mut out, session, root);
        }
    }
    let mut st = conn.prepare(&format!(
        "SELECT session_id, root FROM {schema}.session_root WHERE tool = 'claude_code' AND typeof(session_id) = 'text' AND typeof(root) = 'text'"
    ))?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (session, root) = row?;
        crate::accounts::note_root(&mut out, session, root);
    }
    Ok(out)
}

/// A backup's sign-in spans describe folders of the computer that made it, which may share a
/// path with one here. Each folder comes in under a name of its own, so its spans speak only for
/// the sessions logged in it there; a session both archives read from the same folder shows the
/// backup was made here, and that folder's spans join this one's.
fn import_signins(conn: &Connection, now_ms: i64) -> Result<()> {
    use crate::accounts::IMPORTED_ROOT;
    let (ours, theirs) = (claude_session_roots(conn, "main")?, claude_session_roots(conn, "other")?);
    let mut shared: HashMap<&str, std::collections::BTreeSet<&str>> = HashMap::new();
    for (session, root) in theirs.iter().filter(|(_, r)| *r != crate::accounts::MANY_ROOTS) {
        if let Some(here) = ours.get(session) {
            shared.entry(root.as_str()).or_default().insert(here.as_str());
        }
    }
    let name = |root: &str| -> String {
        let here = shared.get(root);
        if here.is_some_and(|h| h.contains(root)) {
            return root.to_owned();
        }
        // the name an earlier import of the same backup gave the folder
        let earlier: Vec<&&str> = here.into_iter().flatten().filter(|h| h.starts_with(IMPORTED_ROOT) && h.ends_with(&format!(":{root}"))).collect();
        match earlier[..] {
            [one] => (*one).to_owned(),
            _ => format!("{IMPORTED_ROOT}{now_ms}:{root}"),
        }
    };
    let spans: Vec<(String, Option<String>, i64, i64)> = conn
        .prepare(
            "SELECT root, account, from_ms, to_ms FROM other.signin_span
             WHERE typeof(root) = 'text' AND typeof(from_ms) = 'integer' AND typeof(to_ms) = 'integer' AND 0 <= from_ms AND from_ms <= to_ms
               AND to_ms <= ?1 AND (account IS NULL OR (typeof(account) = 'text' AND length(account) = 16))",
        )?
        .query_map([latest_accepted_ms()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_>>()?;
    // a newer backup of the same folder carries the same spans grown longer
    let mut grow = conn.prepare(
        "INSERT INTO signin_span(root, account, from_ms, to_ms) VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(root, from_ms) DO UPDATE SET to_ms = max(to_ms, excluded.to_ms) WHERE account IS excluded.account",
    )?;
    let mut other = conn.prepare("INSERT OR IGNORE INTO signin_span(root, account, from_ms, to_ms) VALUES(?1, ?2, ?3, ?3)")?;
    for (root, account, from, to) in &spans {
        let root = name(root);
        // the archives name two accounts for one moment: a record of the other one, just before,
        // leaves the folder seen with both, so it names neither
        if grow.execute(params![root, account, from, to])? == 0 {
            other.execute(params![root, account, from - 1])?;
        }
    }
    let mut st = conn.prepare(
        "INSERT INTO session_root(tool, session_id, root) VALUES('claude_code', ?1, ?2)
         ON CONFLICT(tool, session_id) DO UPDATE SET root = ?3 WHERE root <> excluded.root",
    )?;
    for (session, root) in &theirs {
        // a session the backup saw in two folders stays tied by none, here too
        let root = if root == crate::accounts::MANY_ROOTS { root.clone() } else { name(root) };
        st.execute(params![session, root, crate::accounts::MANY_ROOTS])?;
    }
    Ok(())
}

/// A captured row is hidden when the same request also exists as an exact (log) row.
pub(crate) const NOT_SUPERSEDED: &str = "NOT (u.accuracy = 'captured' AND u.request_id IS NOT NULL AND EXISTS (
        SELECT 1 FROM usage_event x WHERE x.request_id = u.request_id AND x.accuracy = 'exact'))";

/// The columns `event_row` reads, in its order.
fn row_columns() -> String {
    format!(
        "ts_ms, tool, client, model, project_id, session_id, input, cache_read, cache_write,
         cache_write_1h, output, reasoning, request_input, web_search, speed, inference_geo, accuracy,
         branch, agent, thread_id, owner, {}, turn, effort",
        crate::sources::claude_code::ADVISOR_SQL
    )
}

/// A row of a tool or provider this version does not know (a newer version's, or a backup's) is
/// left out instead of being counted as another one's; it stays stored for a version that knows it.
fn event_row(r: &rusqlite::Row) -> rusqlite::Result<Option<EventRow>> {
    let tool: String = r.get(1)?;
    let Some(tool) = Tool::parse(&tool) else { return Ok(None) };
    let acc: String = r.get(16)?;
    Ok(Some(EventRow {
        ts_ms: r.get(0)?,
        tool,
        client: r.get(2)?,
        model: r.get(3)?,
        project_id: r.get(4)?,
        session_id: r.get(5)?,
        tokens: Tokens {
            input: r.get::<_, i64>(6)? as u64,
            cache_read: r.get::<_, i64>(7)? as u64,
            cache_write: r.get::<_, i64>(8)? as u64,
            cache_write_1h: r.get::<_, i64>(9)? as u64,
            output: r.get::<_, i64>(10)? as u64,
            reasoning: r.get::<_, i64>(11)? as u64,
        },
        request_input: r.get::<_, i64>(12)? as u64,
        web_search: u32::try_from(r.get::<_, i64>(13)?).unwrap_or(0),
        speed: r.get(14)?,
        inference_geo: r.get(15)?,
        accuracy: Accuracy::parse(&acc),
        branch: r.get(17)?,
        agent: r.get(18)?,
        thread_id: r.get(19)?,
        account: r.get(20)?,
        advisor: r.get(21)?,
        turn: r.get(22)?,
        effort: r.get(23)?,
    }))
}

const EVENT_COLUMNS: &str = "key, ts_ms, tool, client, model, project_id, session_id, input, cache_read, cache_write,
    cache_write_1h, output, reasoning, request_input, web_search, speed, service_tier, inference_geo, accuracy, source,
    request_id, branch, agent, thread_id, limit_reset, creator, turn, effort";

/// Merge rule for a repeated event key: field-wise maximum (streaming duplicates), earliest
/// timestamp, pricing modifiers from whichever copy carries them (the first streaming copy of a
/// Claude message has no `speed`; a Codex copy that names its tier also sets the speed that tier
/// means, Standard too), and a log-derived (exact) copy upgrades a captured one.
/// Branch, subagent, thread, turn and effort are kept once known; a row that learns it belongs to a subagent
/// thread also takes that copy's session (a Codex subagent counts toward its parent session).
/// SQLite evaluates every right-hand side against the old row, so the order does not matter.
const UPSERT_EVENT_TAIL: &str = "ON CONFLICT(key) DO UPDATE SET
    ts_ms = MIN(ts_ms, excluded.ts_ms),
    client = CASE
        WHEN client IS NULL THEN excluded.client
        WHEN excluded.client IN ('k2-code', 't3-code')
            AND (client IN ('K2 Code', 'T3 Code', 'codex_cli_rs', 'codex_exec', 'codex_app_server', 'codex-app-server', 'codex', 'sdk')
                 OR client GLOB 'sdk-*'
                 OR (client = 't3-code' AND excluded.client = 'k2-code'))
            THEN excluded.client
        ELSE client
    END,
    model = CASE WHEN model = 'unknown' THEN excluded.model ELSE model END,
    input = MAX(input, excluded.input),
    cache_read = MAX(cache_read, excluded.cache_read),
    cache_write = MAX(cache_write, excluded.cache_write),
    cache_write_1h = MAX(cache_write_1h, excluded.cache_write_1h),
    output = MAX(output, excluded.output),
    reasoning = MAX(reasoning, excluded.reasoning),
    request_input = MAX(request_input, excluded.request_input),
    web_search = MAX(web_search, excluded.web_search),
    speed = CASE WHEN excluded.tool = 'codex' AND excluded.service_tier IS NOT NULL THEN excluded.speed ELSE COALESCE(excluded.speed, speed) END,
    service_tier = COALESCE(excluded.service_tier, service_tier),
    inference_geo = COALESCE(excluded.inference_geo, inference_geo),
    project_id = COALESCE(excluded.project_id, project_id),
    request_id = COALESCE(request_id, excluded.request_id),
    accuracy = CASE WHEN excluded.accuracy = 'exact' THEN 'exact' ELSE accuracy END,
    branch = COALESCE(branch, excluded.branch),
    agent = CASE
        WHEN excluded.agent IS NOT NULL AND excluded.agent <> '' AND (agent IS NULL OR (agent = 'subagent' AND excluded.agent <> 'subagent')) THEN excluded.agent
        ELSE agent
    END,
    session_id = CASE WHEN thread_id IS NULL AND excluded.thread_id IS NOT NULL THEN excluded.session_id ELSE session_id END,
    thread_id = COALESCE(thread_id, excluded.thread_id),
    limit_reset = COALESCE(limit_reset, excluded.limit_reset),
    creator = COALESCE(creator, excluded.creator),
    turn = COALESCE(turn, excluded.turn),
    effort = COALESCE(effort, excluded.effort)";

/// The line a turn began with is its earliest; later lines of the same turn change nothing. A
/// line of the conversation's own log outranks one copied into another's, which can lack what
/// tells a line written again from the prompt. What began the turn is taken from the line with
/// the lowest `origin_key` ([`origin_key`]), in whatever order the lines are read.
const UPSERT_TURN_TAIL: &str = "ON CONFLICT(id) DO UPDATE SET
    origin = CASE WHEN excluded.origin_key < origin_key THEN excluded.origin ELSE origin END,
    origin_key = MIN(origin_key, excluded.origin_key),
    session_id = CASE WHEN excluded.own > own OR (excluded.own = own AND excluded.ts_ms < ts_ms) THEN COALESCE(excluded.session_id, session_id)
                      ELSE COALESCE(session_id, excluded.session_id) END,
    ts_ms = CASE WHEN excluded.own > own THEN excluded.ts_ms WHEN excluded.own < own THEN ts_ms ELSE MIN(ts_ms, excluded.ts_ms) END,
    own = MAX(own, excluded.own)";

/// Orders the lines of a turn by how well they say what began it: one that names it before one
/// that does not (`other`: a note written just before the prompt carries the prompt's id but no
/// origin), the conversation's own log before a copy, then the earliest.
fn origin_key(t: &Turn) -> i64 {
    let rank = i64::from(t.origin == "other") * 2 + i64::from(!t.own);
    (rank << 44) | t.ts_ms
}

pub struct Store {
    conn: Connection,
    project_cache: RefCell<HashMap<String, i64>>,
}

#[derive(Debug, Clone)]
pub struct Checkpoint {
    pub file_id: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub offset: u64,
    pub state: serde_json::Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventRow {
    pub ts_ms: i64,
    pub tool: Tool,
    pub client: Option<String>,
    pub model: String,
    pub project_id: Option<i64>,
    pub session_id: Option<String>,
    pub tokens: Tokens,
    pub request_input: u64,
    pub web_search: u32,
    pub speed: Option<String>,
    pub inference_geo: Option<String>,
    pub accuracy: Accuracy,
    pub branch: Option<String>,
    pub agent: Option<String>,
    pub thread_id: Option<String>,
    /// Codex: the account [`crate::accounts::resolve`] assigned; `None` when it is not known.
    pub account: Option<String>,
    /// Claude: the model a request consulted as its advisor. Priced as its own model, but no
    /// request of the conversation: its cache and context are the advisor's.
    pub advisor: bool,
    /// The turn the request belongs to ([`crate::model::Turn::id`]), when its log says.
    pub turn: Option<String>,
    /// The reasoning effort it was sent with, when its log says.
    pub effort: Option<String>,
}

/// A turn that began in a range, with its place among its conversation's turns.
#[derive(Debug, Clone)]
pub struct TurnRow {
    pub id: String,
    pub tool: Tool,
    pub session_id: Option<String>,
    pub ts_ms: i64,
    pub origin: String,
    /// 1 for the conversation's first turn.
    pub ordinal: u32,
}

/// A tool call made in a turn.
#[derive(Debug, Clone)]
pub struct TurnCall {
    pub turn: String,
    /// The key of the request that made it, when its log says.
    pub request: Option<String>,
    pub project_id: Option<i64>,
    pub tool: Tool,
    pub failed: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolCallRow {
    pub ts_ms: i64,
    pub tool: Tool,
    pub session_id: Option<String>,
    pub project_id: Option<i64>,
    pub agent: Option<String>,
    pub name: String,
    pub failed: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectRow {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub hidden: bool,
}

pub fn default_data_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("AIUsageTracker"))
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// Opens an archive that exists to read it only: nothing is migrated or written, so a copy of
    /// the app run from a terminal never changes what the running app holds. Check
    /// [`Store::schema_age`] before reading.
    pub fn open_read_only(path: &Path) -> Result<Store> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.set_prepared_statement_cache_capacity(64);
        Ok(Store { conn, project_cache: RefCell::default() })
    }

    /// How the archive's tables compare with this build's: an older build's (`Less`) are migrated
    /// only when the app opens it, and a newer build's (`Greater`) may hold what this one cannot read.
    pub fn schema_age(&self) -> Result<std::cmp::Ordering> {
        let version: i64 = self.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        Ok(version.cmp(&(MIGRATIONS.len() as i64)))
    }

    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.set_prepared_statement_cache_capacity(64);
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > MIGRATIONS.len() as i64 {
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(NewerArchive)));
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "journal_size_limit", 8 * 1024 * 1024)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1))?;
        }
        ensure_indexes(&conn)?;
        digest_desktop_orgs(&conn)?;
        Ok(Store { conn, project_cache: RefCell::default() })
    }

    /// Monotonic token `(PRAGMA data_version, total_changes)` that changes whenever either another
    /// connection or this connection commits any write to the archive.
    pub fn change_token(&self) -> Result<(i64, u64)> {
        let data_version: i64 = self.conn.pragma_query_value(None, "data_version", |r| r.get(0))?;
        Ok((data_version, self.conn.total_changes()))
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Takes the write lock up front: one that read first would fail at once, without waiting, when
    /// another connection wrote meanwhile.
    pub fn transaction(&mut self) -> Result<StoreTx<'_>> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Ok(StoreTx { tx, project_cache: self.project_cache.get_mut(), new_projects: HashMap::new() })
    }

    pub fn checkpoint(&self, path: &str) -> Result<Option<Checkpoint>> {
        self.conn
            .query_row(
                "SELECT file_id, size, mtime_ms, offset, state FROM file_checkpoint WHERE path = ?1",
                [path],
                |r| {
                    let state: Option<String> = r.get(4)?;
                    Ok(Checkpoint {
                        file_id: r.get(0)?,
                        size: r.get::<_, i64>(1)? as u64,
                        mtime_ms: r.get(2)?,
                        offset: r.get::<_, i64>(3)? as u64,
                        state: state.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(serde_json::Value::Null),
                    })
                },
            )
            .optional()
    }

    pub fn event_count(&self) -> Result<i64> {
        self.conn.query_row("SELECT COUNT(*) FROM usage_event", [], |r| r.get(0))
    }

    pub fn limit_count(&self) -> Result<i64> {
        self.conn.query_row("SELECT COUNT(*) FROM limit_snapshot", [], |r| r.get(0))
    }

    /// Events with `from_ms <= ts < to_ms`.
    pub fn events_between(&self, from_ms: i64, to_ms: i64) -> Result<Vec<EventRow>> {
        let mut out = Vec::new();
        self.for_each_event_between(from_ms, to_ms, |e| out.push(e))?;
        Ok(out)
    }

    /// Streams events with `from_ms <= ts < to_ms`, oldest first, without buffering every row.
    pub fn for_each_event_between(&self, from_ms: i64, to_ms: i64, mut f: impl FnMut(EventRow)) -> Result<()> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {} FROM usage_event u WHERE ts_ms >= ?1 AND ts_ms < ?2 AND {NOT_SUPERSEDED} ORDER BY ts_ms", row_columns()))?;
        let mut rows = st.query(params![from_ms, to_ms])?;
        while let Some(r) = rows.next()? {
            if let Some(e) = event_row(r)? {
                f(e);
            }
        }
        Ok(())
    }

    /// Every event of one session, of any tool, oldest first.
    pub fn session_events(&self, session_id: &str) -> Result<Vec<EventRow>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {} FROM usage_event u WHERE session_id = ?1 AND {NOT_SUPERSEDED} ORDER BY ts_ms", row_columns()))?;
        let rows = st.query_map(params![session_id], event_row)?;
        rows.filter_map(Result::transpose).collect()
    }

    /// Every miss report of the conversations with one in `from_ms <= ts < to_ms`, earlier and
    /// later ones included, each conversation's in the order they came.
    pub fn cache_miss_reports(&self, from_ms: i64, to_ms: i64) -> Result<Vec<CacheMissReport>> {
        let mut st = self.conn.prepare_cached(
            "SELECT session_id, ts_ms, last_miss_ms, requests, misses, rebuilds, recached, causes FROM cache_miss_report
             WHERE session_id IN (SELECT session_id FROM cache_miss_report WHERE ts_ms >= ?1 AND ts_ms < ?2)
             ORDER BY session_id, ts_ms, misses, rebuilds",
        )?;
        let n = |r: &rusqlite::Row, i: usize| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
        let rows = st.query_map(params![from_ms, to_ms], |r| {
            let causes: String = r.get(7)?;
            let causes: Vec<(String, u64)> = serde_json::from_str(&causes).unwrap_or_default();
            Ok(CacheMissReport { session_id: r.get(0)?, ts_ms: r.get(1)?, last_miss_ms: r.get(2)?, requests: n(r, 3)?, misses: n(r, 4)?, rebuilds: n(r, 5)?, recached_tokens: n(r, 6)?, causes })
        })?;
        rows.collect()
    }

    /// The turns that began in `from_ms <= ts < to_ms`, oldest first. One no request answered is
    /// no turn to show and takes no place in the conversation's order.
    pub fn turns_between(&self, from_ms: i64, to_ms: i64) -> Result<Vec<TurnRow>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, tool, session_id, ts_ms, origin, n FROM (
                 SELECT id, tool, session_id, ts_ms, origin,
                        CASE WHEN session_id IS NULL THEN 1 ELSE ROW_NUMBER() OVER (PARTITION BY tool, session_id ORDER BY ts_ms, id) END AS n
                 FROM turn
                 WHERE (session_id IS NULL OR session_id IN (SELECT session_id FROM turn WHERE ts_ms >= ?1 AND ts_ms < ?2))
                   AND EXISTS (SELECT 1 FROM usage_event u WHERE u.turn = turn.id)
             ) WHERE ts_ms >= ?1 AND ts_ms < ?2 ORDER BY ts_ms, id",
        )?;
        let rows = st.query_map(params![from_ms, to_ms], |r| {
            let tool: String = r.get(1)?;
            let Some(tool) = Tool::parse(&tool) else { return Ok(None) };
            Ok(Some(TurnRow { id: r.get(0)?, tool, session_id: r.get(2)?, ts_ms: r.get(3)?, origin: r.get(4)?, ordinal: r.get::<_, i64>(5)?.clamp(1, i64::from(u32::MAX)) as u32 }))
        })?;
        rows.filter_map(Result::transpose).collect()
    }

    /// Every request of the turns that began in `from_ms <= ts < to_ms`, whenever it was made,
    /// each with its key.
    pub fn turn_events(&self, from_ms: i64, to_ms: i64) -> Result<Vec<(EventRow, String)>> {
        let mut out = Vec::new();
        self.for_each_turn_event(from_ms, to_ms, |e, key| out.push((e, key)))?;
        Ok(out)
    }

    /// Streams every request of the turns that began in `from_ms <= ts < to_ms`, oldest first,
    /// without buffering every `(EventRow, String)` in a `Vec`.
    pub fn for_each_turn_event(&self, from_ms: i64, to_ms: i64, mut f: impl FnMut(EventRow, String)) -> Result<()> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {}, key FROM usage_event u WHERE turn IN (SELECT id FROM turn WHERE ts_ms >= ?1 AND ts_ms < ?2) AND {NOT_SUPERSEDED} ORDER BY ts_ms",
            row_columns()
        ))?;
        let mut rows = st.query(params![from_ms, to_ms])?;
        while let Some(r) = rows.next()? {
            if let Some(e) = event_row(r)? {
                let key: String = r.get(24)?;
                f(e, key);
            }
        }
        Ok(())
    }

    /// Every tool call of the turns that began in `from_ms <= ts < to_ms`.
    pub fn turn_calls(&self, from_ms: i64, to_ms: i64) -> Result<Vec<TurnCall>> {
        let mut st = self.conn.prepare_cached(
            "SELECT turn, project_id, tool, failed, request FROM tool_call WHERE turn IN (SELECT id FROM turn WHERE ts_ms >= ?1 AND ts_ms < ?2)",
        )?;
        let rows = st.query_map(params![from_ms, to_ms], |r| {
            let tool: String = r.get(2)?;
            let Some(tool) = Tool::parse(&tool) else { return Ok(None) };
            Ok(Some(TurnCall { turn: r.get(0)?, request: r.get(4)?, project_id: r.get(1)?, tool, failed: r.get::<_, Option<i64>>(3)?.map(|f| f != 0) }))
        })?;
        rows.filter_map(Result::transpose).collect()
    }

    /// The turns named by requests in `from_ms <= ts < to_ms` whose own record was never read (a
    /// Codex subagent whose main thread's log is gone).
    pub fn turns_without_record(&self, from_ms: i64, to_ms: i64) -> Result<std::collections::HashSet<String>> {
        let mut st = self.conn.prepare_cached(
            "SELECT DISTINCT u.turn FROM usage_event u WHERE u.ts_ms >= ?1 AND u.ts_ms < ?2 AND u.turn IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM turn t WHERE t.id = u.turn)",
        )?;
        let rows = st.query_map(params![from_ms, to_ms], |r| r.get(0))?;
        rows.collect()
    }

    /// Whether any log read so far names its turns.
    pub fn has_turns(&self) -> Result<bool> {
        self.conn.query_row("SELECT EXISTS(SELECT 1 FROM turn)", [], |r| r.get(0))
    }

    /// The conversations that began with another one's history, as `(tool, session id)`.
    pub fn carried_sessions(&self) -> Result<std::collections::HashSet<(String, String)>> {
        let mut st = self.conn.prepare_cached("SELECT tool, session_id FROM session_carried")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// The requests of one conversation a plan limit turned down in `from_ms <= ts < to_ms`.
    pub fn limit_stops(&self, session_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<LimitStop>> {
        let mut st = self.conn.prepare_cached("SELECT session_id, ts_ms, window, resets_at FROM limit_stop WHERE session_id = ?1 AND ts_ms >= ?2 AND ts_ms < ?3 ORDER BY ts_ms")?;
        let rows = st.query_map(params![session_id, from_ms, to_ms], |r| Ok(LimitStop { session_id: r.get(0)?, ts_ms: r.get(1)?, window: r.get(2)?, resets_at: r.get(3)? }))?;
        rows.collect()
    }

    /// Whether Claude Code has ever reported a cache miss here.
    pub fn has_cache_misses(&self) -> Result<bool> {
        self.conn.query_row("SELECT EXISTS(SELECT 1 FROM cache_miss_report)", [], |r| r.get(0))
    }

    /// The transcript a Claude Code conversation is logged to; the latest written if there are several.
    pub fn claude_transcript(&self, session_id: &str) -> Result<Option<PathBuf>> {
        Ok(self.claude_transcripts(session_id)?.into_iter().next())
    }

    /// Every transcript a Claude Code conversation was seen logged to, the latest written first.
    pub fn claude_transcripts(&self, session_id: &str) -> Result<Vec<PathBuf>> {
        let name = format!("{session_id}.jsonl");
        let mut st = self.conn.prepare_cached(
            "SELECT path FROM file_checkpoint WHERE parser = 'claude_code_jsonl' AND typeof(path) = 'text' AND instr(path, ?1) > 0 ORDER BY mtime_ms DESC",
        )?;
        let paths = st.query_map(params![name], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>>>()?;
        Ok(paths.into_iter().map(PathBuf::from).filter(|p| p.file_name().is_some_and(|f| f == name.as_str())).collect())
    }

    /// When a session's first request was made.
    pub fn session_started_ms(&self, session_id: &str) -> Result<Option<i64>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT MIN(ts_ms) FROM usage_event u WHERE session_id = ?1 AND {NOT_SUPERSEDED}"))?;
        st.query_row(params![session_id], |r| r.get(0))
    }

    /// What the latest main-conversation request of a session that wrote to `model`'s cache wrote,
    /// up to `to_ms`: all written tokens, and of them those kept for an hour. Each model and each
    /// account (`owner`, `None` while not known) has a cache of its own, so an unknown account
    /// borrows no known one's write. Captured telemetry is left out, as it does not tell the two
    /// lifetimes apart, and so are advisors, whose cache is their own.
    pub fn last_cache_write(&self, session_id: &str, model: &str, owner: Option<&str>, to_ms: i64) -> Result<Option<(u64, u64)>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT cache_write, cache_write_1h FROM usage_event
             WHERE session_id = ?1 AND tool = ?2 AND model = ?3 AND owner IS ?5 AND ts_ms <= ?4 AND cache_write > 0 AND agent IS NULL AND accuracy <> 'captured'
               AND NOT {}
             ORDER BY ts_ms DESC LIMIT 1",
            crate::sources::claude_code::ADVISOR_SQL
        ))?;
        st.query_row(params![session_id, Tool::ClaudeCode.as_str(), model, to_ms, owner], |r| Ok((r.get::<_, i64>(0)?.max(0) as u64, r.get::<_, i64>(1)?.max(0) as u64))).optional()
    }

    /// The projects a tool was used in since `from_ms`, the most recent first.
    pub fn projects_used_since(&self, tool: Tool, from_ms: i64) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare_cached("SELECT project_id FROM usage_event WHERE tool = ?1 AND ts_ms >= ?2 AND project_id IS NOT NULL GROUP BY project_id ORDER BY MAX(ts_ms) DESC")?;
        let rows = st.query_map(params![tool.as_str(), from_ms], |r| r.get(0))?;
        rows.collect()
    }

    /// Tool calls with `from_ms <= ts < to_ms`.
    pub fn tool_calls_between(&self, from_ms: i64, to_ms: i64) -> Result<Vec<ToolCallRow>> {
        let mut st = self.conn.prepare_cached(
            "SELECT ts_ms, tool, session_id, project_id, agent, name, failed FROM tool_call
             WHERE ts_ms >= ?1 AND ts_ms < ?2 ORDER BY ts_ms",
        )?;
        let rows = st.query_map(params![from_ms, to_ms], |r| {
            let tool: String = r.get(1)?;
            let Some(tool) = Tool::parse(&tool) else { return Ok(None) };
            Ok(Some(ToolCallRow {
                ts_ms: r.get(0)?,
                tool,
                session_id: r.get(2)?,
                project_id: r.get(3)?,
                agent: r.get(4)?,
                name: r.get(5)?,
                failed: r.get::<_, Option<i64>>(6)?.map(|f| f != 0),
            }))
        })?;
        rows.filter_map(Result::transpose).collect()
    }

    pub fn first_event_ms(&self) -> Result<Option<i64>> {
        let known: Vec<String> = Tool::ALL.iter().map(|t| format!("'{}'", t.as_str())).collect();
        // `+tool` keeps SQLite on the time index, which it walks from the start to the first match,
        // instead of reading every row through the tool index and sorting them
        let sql = format!("SELECT ts_ms FROM usage_event WHERE +tool IN ({}) ORDER BY ts_ms LIMIT 1", known.join(", "));
        self.conn.query_row(&sql, [], |r| r.get(0)).optional()
    }

    pub fn projects(&self) -> Result<Vec<ProjectRow>> {
        let mut st = self.conn.prepare("SELECT id, COALESCE(display_path, path), name, hidden FROM project ORDER BY name")?;
        let rows = st.query_map([], |r| {
            Ok(ProjectRow { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, hidden: r.get::<_, i64>(3)? != 0 })
        })?;
        rows.collect()
    }

    pub fn set_project_hidden(&self, id: i64, hidden: bool) -> Result<()> {
        self.conn.execute("UPDATE project SET hidden = ?2 WHERE id = ?1", params![id, hidden as i64])?;
        Ok(())
    }

    pub fn latest_limits(&self) -> Result<Vec<LimitSnapshot>> {
        Ok(self.latest_owned_limits()?.into_iter().map(|(s, _)| s).collect())
    }

    /// Latest snapshot per (provider, tool, account, owner, limit_id, window, source), with its owner
    /// (see [`EventRow::account`]): each source's own, so one that tells a reset time is not hidden
    /// by a newer one of another source that does not. A row dated before 1970 or ahead of the
    /// clock, stored by an older version, is passed over so it cannot stand in for a real reading,
    /// and so is one of a window that had reset before it was taken.
    pub fn latest_owned_limits(&self) -> Result<Vec<(LimitSnapshot, Option<String>)>> {
        // `+ts_ms` keeps SQLite on `limit_snapshot_group` (covering GROUP BY, no temp B-tree)
        // instead of scanning `limit_snapshot_ts` and sorting every historical reading.
        let mut st = self.conn.prepare_cached(
            "SELECT s.ts_ms, s.provider, s.tool, s.account, s.limit_id, s.window, s.used_pct, s.resets_at,
                    s.status, s.plan, s.source, s.accuracy, s.owner
             FROM limit_snapshot s
             JOIN (SELECT provider, tool, account, owner, limit_id, window, source, MAX(ts_ms) AS m
                   FROM limit_snapshot WHERE +ts_ms BETWEEN 0 AND ?1 AND NOT (resets_at IS NOT NULL AND resets_at * 1000 + ?2 < ts_ms)
                   GROUP BY provider, tool, account, owner, limit_id, window, source) g
               ON s.provider = g.provider AND s.tool = g.tool AND s.account = g.account AND s.owner IS g.owner
              AND s.limit_id = g.limit_id AND s.window = g.window AND s.source = g.source AND s.ts_ms = g.m
             WHERE NOT (s.resets_at IS NOT NULL AND s.resets_at * 1000 + ?2 < s.ts_ms)
             ORDER BY s.provider, s.window",
        )?;
        let rows = st.query_map(params![latest_accepted_ms(), crate::model::SHOWN_AFTER_RESET_MS], owned_limit)?;
        rows.filter_map(Result::transpose).collect()
    }

    pub fn limits_between(&self, from_ms: i64, to_ms: i64) -> Result<Vec<LimitSnapshot>> {
        Ok(self.owned_limits_between(from_ms, to_ms)?.into_iter().map(|(s, _)| s).collect())
    }

    pub fn owned_limits_between(&self, from_ms: i64, to_ms: i64) -> Result<Vec<(LimitSnapshot, Option<String>)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status, plan, source, accuracy, owner
             FROM limit_snapshot WHERE ts_ms >= ?1 AND ts_ms < ?2 ORDER BY ts_ms",
        )?;
        let rows = st.query_map(params![from_ms, to_ms], owned_limit)?;
        rows.filter_map(Result::transpose).collect()
    }

    /// Notes which account (a digest; `None` when signed out or not on a plan) the Claude config
    /// folder `root` is signed in to at `now_ms`: the span of the same sign-in grows, anything
    /// else starts a new span. Returns whether requests may now be tied differently: a new span
    /// started, or the span grew over a request no account was found for yet.
    pub fn note_signin(&mut self, root: &str, account: Option<&str>, now_ms: i64) -> Result<bool> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let last: Option<(i64, Option<String>, i64)> = tx
            .query_row("SELECT from_ms, account, to_ms FROM signin_span WHERE root = ?1 ORDER BY from_ms DESC LIMIT 1", [root], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        // a clock set back would make spans overlap: wait until it is past the last look again
        if last.as_ref().is_some_and(|(_, _, to)| now_ms < *to) {
            return Ok(false);
        }
        let grows = matches!(&last, Some((_, a, to)) if a.as_deref() == account && now_ms - to <= SIGNIN_GAP_MS);
        let changed = match last {
            Some((from, _, to)) if grows => {
                tx.execute("UPDATE signin_span SET to_ms = ?3 WHERE root = ?1 AND from_ms = ?2", params![root, from, now_ms])?;
                // a request logged after the last look was resolved before this look covered it
                tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM usage_event WHERE ts_ms > ?1 AND ts_ms <= ?2 AND tool = 'claude_code' AND owner IS NULL)",
                    params![to, now_ms],
                    |r| r.get(0),
                )?
            }
            _ => {
                tx.execute("INSERT OR IGNORE INTO signin_span(root, account, from_ms, to_ms) VALUES(?1, ?2, ?3, ?3)", params![root, account, now_ms])?;
                true
            }
        };
        tx.commit()?;
        Ok(changed)
    }

    /// One pool's percentages between two times, oldest first; `owner` keeps one account's. A
    /// window shown again after its reset is not part of the one that followed, nor is a reading
    /// whose own reset came by `from_ms`, the start of the window asked for.
    pub fn pool_readings(&self, provider: Provider, limit_id: &str, window: &str, owner: Option<Option<&str>>, from_ms: i64, to_ms: i64) -> Result<Vec<(i64, f64)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT ts_ms, used_pct FROM limit_snapshot
             WHERE provider = ?1 AND limit_id = ?2 AND window = ?3 AND ts_ms BETWEEN ?4 AND ?5 AND used_pct IS NOT NULL
               AND (?6 = 0 OR owner IS ?7) AND NOT (resets_at IS NOT NULL AND resets_at * 1000 + ?8 < ts_ms)
               AND (resets_at IS NULL OR resets_at * 1000 > ?4)
             ORDER BY ts_ms",
        )?;
        let rows = st.query_map(params![provider.as_str(), limit_id, window, from_ms, to_ms, owner.is_some(), owner.flatten(), crate::model::SHOWN_AFTER_RESET_MS], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.conn.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0)).optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO setting(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Files whose last parse produced warnings (for the "unsupported format" notice).
    pub fn files_with_warnings(&self) -> Result<Vec<(String, String, i64, String)>> {
        let mut st = self.conn.prepare(
            "SELECT path, parser, warnings, COALESCE(last_warning, '') FROM file_checkpoint WHERE warnings > 0 ORDER BY updated_ms DESC",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }

    /// Removes projects that no longer have any usage (e.g. after re-assignment) while recording
    /// the highest id ever seen so SQLite does not reuse a pruned project's id for a later project.
    pub fn prune_projects(&self) -> Result<usize> {
        self.project_cache.borrow_mut().clear();
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let prev_max: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) FROM project", [], |r| r.get(0))?;
        let deleted = tx.execute(
            "DELETE FROM project WHERE id NOT IN (SELECT DISTINCT project_id FROM usage_event WHERE project_id IS NOT NULL)
               AND id NOT IN (SELECT DISTINCT project_id FROM tool_call WHERE project_id IS NOT NULL)",
            [],
        )?;
        if deleted > 0 && prev_max > 0 {
            let hw = project_high_water(&tx)?.max(prev_max);
            tx.execute(
                "INSERT INTO setting(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![PROJECT_HIGH_WATER, hw.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Another connection may have deleted projects; drop the local path→id cache so it re-checks.
    pub fn forget_projects(&mut self) {
        self.project_cache.get_mut().clear();
    }

    /// Deletes every usage record, snapshot and checkpoint (settings are kept).
    pub fn wipe_data(&self) -> Result<()> {
        self.wipe_data_and(|_| Ok(()))
    }

    /// [`Store::wipe_data`], with `also` (for example the setting that starts the first setup over)
    /// written in the same transaction: either both are kept or neither.
    pub fn wipe_data_and(&self, also: impl FnOnce(&Store) -> Result<()>) -> Result<()> {
        self.project_cache.borrow_mut().clear();
        // rolled back when it fails, so the connection is never left inside the transaction
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "DELETE FROM usage_event; DELETE FROM tool_call; DELETE FROM limit_snapshot; DELETE FROM file_checkpoint;
             DELETE FROM project; DELETE FROM account_session; DELETE FROM signin_span; DELETE FROM session_root;
             DELETE FROM cache_miss_report; DELETE FROM turn; DELETE FROM limit_stop; DELETE FROM session_carried;
             DELETE FROM setting WHERE key = 'project.high_water_id';",
        )?;
        also(self)?;
        tx.commit()?;
        // the data is gone once committed; a full disk only keeps the file from shrinking
        if let Err(e) = self.conn.execute_batch("VACUUM;") {
            log::warn!("could not compact the database after deleting the data: {e}");
        }
        Ok(())
    }

    /// Merges another tracker database (e.g. a backup) into this one using the same de-dup
    /// rules as ingestion. Nothing is deleted. Returns (events added, snapshots added): an event
    /// the archive already has can still gain a field it lacked, which adds none.
    pub fn merge_from(&mut self, other: &Path) -> Result<(usize, usize)> {
        // by canonical path: another spelling of the live file must not be attached to itself
        if self.is_live_file(other) {
            return Err(rusqlite::Error::InvalidPath(other.to_owned()));
        }
        // ATTACH would make an empty file where a backup went missing
        if !other.is_file() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        self.conn.execute("ATTACH DATABASE ?1 AS other", [other.to_string_lossy()]).map_err(not_ours)?;
        let result = (|| {
            let theirs: i64 = self.conn.query_row("PRAGMA other.user_version", [], |r| r.get(0)).map_err(not_ours)?;
            if theirs > MIGRATIONS.len() as i64 {
                return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(NewerArchive)));
            }
            if theirs <= 0 {
                return Err(rusqlite::Error::InvalidQuery);
            }
            // another app's database can carry a version number in the same range
            let ours: i64 = self
                .conn
                .query_row("SELECT count(*) FROM other.sqlite_master WHERE type = 'table' AND name IN ('project', 'usage_event', 'limit_snapshot')", [], |r| r.get(0))
                .map_err(not_ours)?;
            if ours < 3 {
                return Err(rusqlite::Error::InvalidQuery);
            }
            // backups made before v2 have no request_id column, before v7 no branch/agent/thread
            let their_req = if theirs >= 2 { "e.request_id" } else { "NULL" };
            let their_v7 = if theirs >= 7 { "e.branch, e.agent, e.thread_id" } else { "NULL, NULL, NULL" };
            let their_v12 = if theirs >= 12 { "e.limit_reset, e.creator" } else { "NULL, NULL" };
            // turns as a build before v19 derived them can be wrong, and nothing here could set them right
            let their_turn = |t: &str| if theirs >= 20 { format!("{t}.turn") } else { "NULL".to_owned() };
            // Codex rows from before v10 use other keys: take them only for sessions this database lacks
            self.conn.execute_batch(
                "DROP TABLE IF EXISTS temp.codex_sessions;
                 CREATE TEMP TABLE codex_sessions AS SELECT DISTINCT session_id FROM main.usage_event WHERE tool = 'codex' AND session_id IS NOT NULL;",
            )?;
            let old_codex = |t: &str| {
                if theirs >= 10 {
                    String::new()
                } else {
                    format!("AND NOT ({t}.tool = 'codex' AND {t}.session_id IN (SELECT session_id FROM temp.codex_sessions))")
                }
            };
            let (old_events, old_calls) = (old_codex("e"), old_codex("c"));
            let valid_reset = if theirs >= 12 { format!("AND (e.limit_reset IS NULL OR (typeof(e.limit_reset) = 'integer' AND e.limit_reset BETWEEN 0 AND {MAX_EPOCH_SECS}))") } else { String::new() };
            // a damaged or hand-made file must not bring negative or absurd counts
            let valid_counts: String = ["input", "cache_read", "cache_write", "cache_write_1h", "output", "reasoning", "request_input", "web_search"]
                .iter()
                .map(|c| format!(" AND typeof(e.{c}) = 'integer' AND e.{c} BETWEEN 0 AND {}", if *c == "web_search" { u32::MAX as i64 } else { MAX_IMPORTED_COUNT }))
                .collect();
            // readers reject a value of another type, so one such row would break every report
            let texts = |t: &str, required: &[&str], optional: &[&str]| -> String {
                let req = required.iter().map(|c| format!(" AND typeof({t}{c}) = 'text'"));
                req.chain(optional.iter().map(|c| format!(" AND typeof({t}{c}) IN ('text', 'null')"))).collect()
            };
            let mut event_optional = vec!["client", "session_id", "speed", "service_tier", "inference_geo"];
            if theirs >= 2 {
                event_optional.push("request_id");
            }
            if theirs >= 7 {
                event_optional.extend(["branch", "agent", "thread_id"]);
            }
            if theirs >= 12 {
                event_optional.push("creator");
            }
            let mut call_optional = vec!["session_id", "agent"];
            if theirs >= 20 {
                event_optional.push("turn");
                call_optional.push("turn");
            }
            if theirs >= 17 {
                call_optional.push("request");
            }
            // cleaned as the logs' own are; a value that is no level is left out, not the request
            let their_effort = if theirs >= 24 {
                format!("CASE WHEN typeof(e.effort) = 'text' AND length(CAST(trim(e.effort) AS BLOB)) BETWEEN 1 AND {MAX_EFFORT_LEN} THEN lower(trim(e.effort)) END", MAX_EFFORT_LEN = crate::sources::MAX_EFFORT_LEN)
            } else {
                "NULL".to_owned()
            };
            let their_request = if theirs >= 17 { "c.request" } else { "NULL" };
            let event_texts = texts("e.", &["key", "tool", "model", "accuracy", "source"], &event_optional);
            let project_texts = texts("", &["path", "name"], if theirs >= 3 { &["display_path"] } else { &[] });
            let limit_texts = texts("", &["provider", "tool", "account", "limit_id", "window", "source", "accuracy"], &["status", "plan"]);
            let call_texts = texts("c.", &["key", "tool", "name"], &call_optional);
            let tx = self.conn.unchecked_transaction()?;
            let their_display = if theirs >= 3 { "display_path" } else { "NULL" };
            let id_base = next_project_base(&tx)?;
            tx.execute(
                &format!(
                    "INSERT INTO project(id, path, name, hidden, display_path)
                     SELECT ?1 + ROW_NUMBER() OVER (ORDER BY path), path, name, hidden, {their_display}
                     FROM other.project
                     WHERE typeof(hidden) = 'integer' {project_texts}
                       AND path NOT IN (SELECT path FROM main.project)
                     ON CONFLICT(path) DO NOTHING"
                ),
                [id_base],
            )?;
            // a backup made by an older version may file an event under a project this archive
            // has since corrected; the archive's project wins
            let latest = latest_accepted_ms();
            let tail = UPSERT_EVENT_TAIL.replace("project_id = COALESCE(excluded.project_id, project_id)", "project_id = COALESCE(project_id, excluded.project_id)");
            debug_assert_ne!(tail, UPSERT_EVENT_TAIL);
            let count = || tx.query_row("SELECT count(*) FROM main.usage_event", [], |r| r.get::<_, i64>(0));
            let before = count()?;
            tx.execute(
                &format!(
                    "INSERT INTO usage_event({EVENT_COLUMNS})
                     SELECT e.key, e.ts_ms, e.tool,
                            CASE e.client WHEN 'K2 Code' THEN 'k2-code' WHEN 'T3 Code' THEN 't3-code' ELSE e.client END,
                            e.model, p.id, e.session_id, e.input, e.cache_read,
                            e.cache_write, e.cache_write_1h, e.output, e.reasoning, e.request_input, e.web_search,
                            e.speed, e.service_tier, e.inference_geo, e.accuracy, e.source, {their_req}, {their_v7}, {their_v12}, {}, {their_effort}
                     FROM other.usage_event e
                     LEFT JOIN other.project op ON op.id = e.project_id
                     LEFT JOIN main.project p ON p.path = op.path
                     WHERE typeof(e.ts_ms) = 'integer' AND e.ts_ms BETWEEN 0 AND {latest} {valid_counts} {event_texts} {old_events} {valid_reset}
                     {tail}",
                    their_turn("e")
                ),
                [],
            )?;
            let events = usize::try_from(count()? - before).unwrap_or(0);
            let limits = tx.execute(
                &format!("INSERT INTO limit_snapshot(ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status,
                     plan, source, accuracy)
                 SELECT ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status, plan, source, accuracy
                 FROM other.limit_snapshot
                 WHERE typeof(ts_ms) = 'integer' AND ts_ms BETWEEN 0 AND ?2
                   AND (resets_at IS NULL OR (typeof(resets_at) = 'integer' AND resets_at BETWEEN 0 AND ?1 / 1000))
                   AND (used_pct IS NULL OR (typeof(used_pct) IN ('integer', 'real') AND used_pct BETWEEN 0 AND 1000))
                   AND window NOT GLOB '-*'
                   AND NOT (window GLOB '[0-9]*m' AND CAST(substr(window, 1, length(window) - 1) AS INTEGER) NOT BETWEEN 1 AND ?3)
                   {limit_texts}
                 ON CONFLICT(source, account, limit_id, window, ts_ms) DO NOTHING"),
                [MAX_IMPORTED_MS, latest_accepted_ms(), MAX_WINDOW_MINUTES],
            )?;
            if theirs >= 7 {
                tx.execute(
                    &format!(
                        "INSERT INTO tool_call(key, ts_ms, tool, session_id, project_id, agent, name, failed, turn, request)
                         SELECT c.key, c.ts_ms, c.tool, c.session_id, p.id, c.agent, c.name, c.failed, {}, {their_request}
                         FROM other.tool_call c
                         LEFT JOIN other.project op ON op.id = c.project_id
                         LEFT JOIN main.project p ON p.path = op.path
                         WHERE typeof(c.ts_ms) = 'integer' AND c.ts_ms BETWEEN 0 AND {latest} AND typeof(c.failed) IN ('integer', 'null') {call_texts} {old_calls}
                         ON CONFLICT(key) DO UPDATE SET failed = COALESCE(failed, excluded.failed), turn = COALESCE(turn, excluded.turn), request = COALESCE(request, excluded.request)",
                        their_turn("c")
                    ),
                    [],
                )?;
            }
            if theirs >= 20 {
                tx.execute(
                    &format!(
                        "INSERT INTO turn(id, tool, session_id, ts_ms, origin, own, origin_key)
                         SELECT id, tool, session_id, ts_ms, origin, own, origin_key FROM other.turn
                         WHERE typeof(id) = 'text' AND typeof(tool) = 'text' AND typeof(session_id) IN ('text', 'null') AND typeof(origin) = 'text'
                           AND typeof(ts_ms) = 'integer' AND ts_ms BETWEEN 0 AND {latest} AND own IN (0, 1) AND typeof(origin_key) = 'integer'
                         {UPSERT_TURN_TAIL}"
                    ),
                    [],
                )?;
            }
            if theirs >= 15 {
                // kept nowhere else once the status-line file that told them is rotated away
                tx.execute(
                    &format!(
                        "INSERT OR IGNORE INTO cache_miss_report(session_id, misses, rebuilds, ts_ms, requests, recached, last_miss_ms, causes)
                         SELECT session_id, misses, rebuilds, ts_ms, requests, recached, last_miss_ms, causes FROM other.cache_miss_report
                         WHERE typeof(session_id) = 'text' AND typeof(causes) = 'text' AND json_valid(causes)
                           AND typeof(ts_ms) = 'integer' AND ts_ms BETWEEN 0 AND {latest}
                           AND typeof(last_miss_ms) IN ('integer', 'null')
                           AND typeof(misses) = 'integer' AND misses BETWEEN 0 AND {MAX_IMPORTED_COUNT}
                           AND typeof(rebuilds) = 'integer' AND rebuilds BETWEEN 0 AND {MAX_IMPORTED_COUNT}
                           AND typeof(requests) = 'integer' AND requests BETWEEN 0 AND {MAX_IMPORTED_COUNT}
                           AND typeof(recached) = 'integer' AND recached BETWEEN 0 AND {MAX_IMPORTED_COUNT}"
                    ),
                    [],
                )?;
            }
            if theirs >= 17 {
                tx.execute(
                    &format!(
                        "INSERT OR IGNORE INTO limit_stop(session_id, ts_ms, window, resets_at)
                         SELECT session_id, ts_ms, window, resets_at FROM other.limit_stop
                         WHERE typeof(session_id) = 'text' AND typeof(window) = 'text' AND typeof(ts_ms) = 'integer' AND ts_ms BETWEEN 0 AND {latest}
                           AND typeof(resets_at) = 'integer' AND resets_at BETWEEN 0 AND {MAX_EPOCH_SECS}"
                    ),
                    [],
                )?;
                tx.execute(
                    "INSERT OR IGNORE INTO session_carried(tool, session_id) SELECT tool, session_id FROM other.session_carried
                     WHERE typeof(tool) = 'text' AND typeof(session_id) = 'text'",
                    [],
                )?;
            }
            if theirs >= 13 {
                // digests, as this version writes them
                tx.execute(
                    "INSERT OR IGNORE INTO account_session(tool, session_id, account)
                     SELECT tool, session_id, account FROM other.account_session
                     WHERE typeof(tool) = 'text' AND typeof(session_id) = 'text' AND typeof(account) = 'text' AND length(account) = 16",
                    [],
                )?;
                import_signins(&tx, chrono::Utc::now().timestamp_millis())?;
            }
            tx.commit()?;
            digest_desktop_orgs(&self.conn)?;
            Ok((events, limits))
        })();
        self.conn.execute("DETACH DATABASE other", [])?;
        let _ = self.conn.execute("DROP TABLE IF EXISTS temp.codex_sessions", []);
        self.project_cache.get_mut().clear();
        result.map_err(not_ours)
    }

    /// Works while the app is running; an existing `dest` is replaced only once the copy is complete.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if self.is_live_file(dest) {
            return Err(rusqlite::Error::InvalidPath(dest.to_owned()));
        }
        let name = dest.file_name().ok_or_else(|| rusqlite::Error::InvalidPath(dest.to_owned()))?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let tmp = dest.with_file_name(format!(".{}.{}-{nanos}.tmp", name.to_string_lossy(), std::process::id()));
        let written = self
            .conn
            .execute("VACUUM INTO ?1", [tmp.to_string_lossy()])
            .and_then(|_| std::fs::rename(&tmp, dest).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e))));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// Whether `path` is this archive or one of its SQLite side files, under any spelling.
    pub fn is_live_file(&self, path: &Path) -> bool {
        let Some(live) = self.conn.path().filter(|p| !p.is_empty()).and_then(|p| canonical(Path::new(p))) else {
            return false;
        };
        let Some(path) = canonical(path) else { return false };
        ["", "-wal", "-shm", "-journal"].iter().any(|s| path == format!("{live}{s}"))
    }
}

/// Lower-cased, since Windows paths are case-insensitive.
fn canonical(path: &Path) -> Option<String> {
    let full = match std::fs::canonicalize(path) {
        Ok(p) => p,
        Err(_) => std::fs::canonicalize(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
            .ok()?
            .join(path.file_name()?),
    };
    Some(full.to_string_lossy().to_lowercase())
}

/// A reading with its owner; `None` for one of a provider or tool this version does not know.
fn owned_limit(r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<(LimitSnapshot, Option<String>)>> {
    let Some(s) = row_to_limit(r)? else { return Ok(None) };
    Ok(Some((s, r.get(12)?)))
}

fn row_to_limit(r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<LimitSnapshot>> {
    let provider: String = r.get(1)?;
    let tool: String = r.get(2)?;
    let (Some(provider), Some(tool)) = (Provider::parse(&provider), Tool::parse(&tool)) else { return Ok(None) };
    let account: String = r.get(3)?;
    let acc: String = r.get(11)?;
    Ok(Some(LimitSnapshot {
        ts_ms: r.get(0)?,
        provider,
        tool,
        account: (!account.is_empty()).then_some(account),
        limit_id: r.get(4)?,
        window: r.get(5)?,
        used_pct: r.get(6)?,
        resets_at: r.get(7)?,
        status: r.get(8)?,
        plan: r.get(9)?,
        source: r.get(10)?,
        accuracy: Accuracy::parse(&acc),
    }))
}

pub struct StoreTx<'a> {
    tx: Transaction<'a>,
    project_cache: &'a mut HashMap<String, i64>,
    /// Cached only once the transaction commits.
    new_projects: HashMap<String, i64>,
}

impl StoreTx<'_> {
    pub(crate) fn conn(&self) -> &Connection {
        &self.tx
    }

    fn project_id(&mut self, path: &str) -> Result<i64> {
        let key = normalize_project_path(path);
        if let Some(id) = self.project_cache.get(&key).or_else(|| self.new_projects.get(&key)) {
            return Ok(*id);
        }
        if let Some(id) = self.tx.query_row("SELECT id FROM project WHERE path = ?1", [&key], |r| r.get::<_, i64>(0)).optional()? {
            self.tx.execute("UPDATE project SET display_path = COALESCE(display_path, ?1) WHERE id = ?2", params![path, id])?;
            self.new_projects.insert(key, id);
            return Ok(id);
        }
        let name = project_name(path);
        let next_id = next_project_base(&self.tx)? + 1;
        self.tx.execute(
            "INSERT INTO project(id, path, name, display_path) VALUES(?1, ?2, ?3, ?4)",
            params![next_id, key, name, path],
        )?;
        self.new_projects.insert(key, next_id);
        Ok(next_id)
    }

    /// A repeated key merges with the stored row per `UPSERT_EVENT_TAIL`.
    pub fn upsert_events(&mut self, events: &[UsageEvent]) -> Result<()> {
        for e in events {
            // a count no real request reaches means a damaged log; it never enters the archive
            let t = &e.tokens;
            let counts = [t.input, t.cache_read, t.cache_write, t.cache_write_1h, t.output, t.reasoning, e.request_input, e.web_search_requests.into()];
            if counts.iter().any(|&c| c > MAX_IMPORTED_COUNT as u64) {
                log::warn!("event {} skipped: implausible token count", e.key);
                continue;
            }
            // a damaged date (year 1, far future) would also drag a real copy's time with it
            if !(0..=latest_accepted_ms()).contains(&e.ts_ms) {
                log::warn!("event {} skipped: impossible time", e.key);
                continue;
            }
            let pid = match &e.project_path {
                Some(p) if !p.is_empty() => Some(self.project_id(p)?),
                // captured events carry no working directory: borrow the project of a logged
                // event from the same session, if any
                _ => match &e.session_id {
                    Some(s) => self
                        .tx
                        .query_row(
                            "SELECT project_id FROM usage_event WHERE session_id = ?1 AND project_id IS NOT NULL LIMIT 1",
                            [s],
                            |r| r.get(0),
                        )
                        .optional()?,
                    None => None,
                },
            };
            let mut st = self.tx.prepare_cached(&format!(
                "INSERT INTO usage_event({EVENT_COLUMNS})
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28)
                 {UPSERT_EVENT_TAIL}"
            ))?;
            st.execute(params![
                e.key,
                e.ts_ms,
                e.tool.as_str(),
                e.client,
                e.model,
                pid,
                e.session_id,
                e.tokens.input as i64,
                e.tokens.cache_read as i64,
                e.tokens.cache_write as i64,
                e.tokens.cache_write_1h as i64,
                e.tokens.output as i64,
                e.tokens.reasoning as i64,
                e.request_input as i64,
                e.web_search_requests as i64,
                e.speed,
                e.service_tier,
                e.inference_geo,
                e.accuracy.as_str(),
                e.source,
                e.request_id,
                e.branch,
                e.agent,
                e.thread_id,
                e.limit_reset.filter(|r| (0..=MAX_EPOCH_SECS).contains(r)),
                e.creator,
                e.turn,
                e.effort,
            ])?;
        }
        Ok(())
    }

    /// Inserts tool calls; a repeated key (copies of a message) keeps the known outcome.
    pub fn upsert_tool_calls(&mut self, calls: &[ToolCall]) -> Result<()> {
        for c in calls.iter().filter(|c| (0..=latest_accepted_ms()).contains(&c.ts_ms)) {
            let pid = match &c.project_path {
                Some(p) if !p.is_empty() => Some(self.project_id(p)?),
                _ => None,
            };
            let mut st = self.tx.prepare_cached(
                "INSERT INTO tool_call(key, ts_ms, tool, session_id, project_id, agent, name, failed, turn, request)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT(key) DO UPDATE SET
                     ts_ms = MIN(ts_ms, excluded.ts_ms),
                     project_id = COALESCE(excluded.project_id, project_id),
                     agent = CASE
                         WHEN excluded.agent IS NOT NULL AND excluded.agent <> '' AND (agent IS NULL OR (agent = 'subagent' AND excluded.agent <> 'subagent')) THEN excluded.agent
                         ELSE agent
                     END,
                     failed = COALESCE(excluded.failed, failed),
                     turn = COALESCE(turn, excluded.turn),
                     request = COALESCE(request, excluded.request)",
            )?;
            st.execute(params![c.key, c.ts_ms, c.tool.as_str(), c.session_id, pid, c.agent, c.name, c.failed.map(i64::from), c.turn, c.request])?;
        }
        Ok(())
    }

    /// Removes what an older version stored for a file now read again under new keys. A reading
    /// goes only while it still holds what the file gave it: another log's reading of the same
    /// moment stays.
    pub fn drop_stale(&mut self, events: &[String], calls: &[String], limits: &[LimitSnapshot]) -> Result<()> {
        let mut e = self.tx.prepare_cached("DELETE FROM usage_event WHERE key = ?1")?;
        for k in events {
            e.execute([k])?;
        }
        let mut c = self.tx.prepare_cached("DELETE FROM tool_call WHERE key = ?1")?;
        for k in calls {
            c.execute([k])?;
        }
        // a version that did not read `resets_in_seconds` stored no reset time
        let mut l = self.tx.prepare_cached(
            "DELETE FROM limit_snapshot WHERE source = ?1 AND account = ?2 AND limit_id = ?3 AND window = ?4 AND ts_ms = ?5
               AND used_pct IS ?6 AND (resets_at IS ?7 OR resets_at IS NULL)",
        )?;
        for s in limits {
            l.execute(params![s.source, s.account.clone().unwrap_or_default(), s.limit_id, s.window, s.ts_ms, s.used_pct, s.resets_at_ms().map(|ms| ms / 1000)])?;
        }
        Ok(())
    }

    /// For a request copied from `thread`'s log: removes every row an older version stored for it
    /// under an offset key (`cx:<thread>:<digits>`, the original and earlier copies) and returns
    /// the earliest time.
    pub fn absorb_offset_copy(&mut self, thread: &str, t: &Tokens) -> Result<Option<i64>> {
        let lo = format!("cx:{thread}:");
        let hi = format!("cx:{thread};");
        let found: Vec<(String, i64)> = {
            let mut st = self.tx.prepare_cached(
                "SELECT key, ts_ms FROM usage_event WHERE key >= ?1 AND key < ?2 AND input = ?3 AND cache_read = ?4
                   AND cache_write = ?5 AND output = ?6 AND reasoning = ?7",
            )?;
            let rows = st.query_map(
                params![lo, hi, t.input as i64, t.cache_read as i64, t.cache_write as i64, t.output as i64, t.reasoning as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            rows.collect::<Result<_>>()?
        };
        let mut earliest = None;
        for (key, ts) in found.into_iter().filter(|(k, _)| k[lo.len()..].bytes().all(|b| b.is_ascii_digit())) {
            self.tx.execute("DELETE FROM usage_event WHERE key = ?1", [key])?;
            earliest = Some(earliest.map_or(ts, |e: i64| e.min(ts)));
        }
        Ok(earliest)
    }

    /// A subagent's records stored as a session of their own, before the source named the session
    /// that started it, join that session as in a read that knew it; a more specific agent name
    /// arriving later also backfills rows linked with no name or the fallback `'subagent'`.
    pub fn link_subagents(&mut self, links: &[crate::sources::SubagentLink]) -> Result<()> {
        // keys of one prefix sort between it and the same text ending in ';', the next character after ':'
        let upper = |p: &str| format!("{};", p.strip_suffix(':').unwrap_or(p));
        let mut events = self.tx.prepare_cached(
            "UPDATE usage_event
             SET session_id = CASE WHEN thread_id IS NULL THEN ?3 ELSE session_id END,
                 thread_id = COALESCE(thread_id, ?4),
                 agent = CASE
                     WHEN ?5 IS NOT NULL AND ?5 <> '' AND (agent IS NULL OR (agent = 'subagent' AND ?5 <> 'subagent')) THEN ?5
                     ELSE agent
                 END
             WHERE key >= ?1 AND key < ?2
               AND (
                   thread_id IS NULL
                   OR (thread_id = ?4 AND ?5 IS NOT NULL AND ?5 <> '' AND (agent IS NULL OR (agent = 'subagent' AND ?5 <> 'subagent')))
               )",
        )?;
        let mut calls = self.tx.prepare_cached(
            "UPDATE tool_call
             SET session_id = CASE WHEN session_id IS ?4 THEN ?3 ELSE session_id END,
                 agent = CASE
                     WHEN ?5 IS NOT NULL AND ?5 <> '' AND (agent IS NULL OR (agent = 'subagent' AND ?5 <> 'subagent')) THEN ?5
                     ELSE agent
                 END
             WHERE key >= ?1 AND key < ?2
               AND (
                   session_id IS ?4
                   OR (session_id IS ?3 AND ?5 IS NOT NULL AND ?5 <> '' AND (agent IS NULL OR (agent = 'subagent' AND ?5 <> 'subagent')))
               )",
        )?;
        for l in links {
            let agent = l.agent.as_deref().map(str::trim).filter(|a| !a.is_empty());
            events.execute(params![l.events, upper(&l.events), l.session, l.thread, agent])?;
            calls.execute(params![l.calls, upper(&l.calls), l.session, l.thread, agent])?;
        }
        Ok(())
    }

    /// Records outcomes that arrived after their calls (Claude's `tool_result` lines).
    pub fn apply_tool_results(&mut self, results: &[(String, bool)]) -> Result<()> {
        let mut st = self.tx.prepare_cached("UPDATE tool_call SET failed = ?2 WHERE key = ?1")?;
        for (key, failed) in results {
            st.execute(params![key, i64::from(*failed)])?;
        }
        Ok(())
    }

    /// The Claude config folder a session's log lies in; `MANY_ROOTS` once it shows up in another.
    pub fn note_session_root(&mut self, tool: Tool, session_id: &str, root: &str) -> Result<()> {
        self.tx.execute(
            "INSERT INTO session_root(tool, session_id, root) VALUES(?1, ?2, ?3)
             ON CONFLICT(tool, session_id) DO UPDATE SET root = ?4 WHERE root <> excluded.root",
            params![tool.as_str(), session_id, root, crate::accounts::MANY_ROOTS],
        )?;
        Ok(())
    }

    pub fn note_carried(&mut self, sessions: &[(Tool, String)]) -> Result<()> {
        let mut st = self.tx.prepare_cached("INSERT OR IGNORE INTO session_carried(tool, session_id) VALUES(?1, ?2)")?;
        for (tool, session) in sessions {
            st.execute(params![tool.as_str(), session])?;
        }
        Ok(())
    }

    pub fn insert_limit_stops(&mut self, stops: &[LimitStop]) -> Result<()> {
        let mut st = self.tx.prepare_cached("INSERT OR IGNORE INTO limit_stop(session_id, ts_ms, window, resets_at) VALUES(?1, ?2, ?3, ?4)")?;
        for s in stops.iter().filter(|s| (0..=latest_accepted_ms()).contains(&s.ts_ms) && (0..=MAX_EPOCH_SECS).contains(&s.resets_at)) {
            st.execute(params![s.session_id, s.ts_ms, s.window, s.resets_at])?;
        }
        Ok(())
    }

    /// A turn seen again (a resumed conversation copies its history) keeps its own log's earliest record.
    pub fn insert_turns(&mut self, turns: &[Turn]) -> Result<()> {
        let mut st = self.tx.prepare_cached(&format!("INSERT INTO turn(id, tool, session_id, ts_ms, origin, own, origin_key) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7) {UPSERT_TURN_TAIL}"))?;
        for t in turns.iter().filter(|t| (0..=latest_accepted_ms()).contains(&t.ts_ms)) {
            st.execute(params![t.id, t.tool.as_str(), t.session_id, t.ts_ms, t.origin, t.own, origin_key(t)])?;
        }
        Ok(())
    }

    /// A report already kept is not kept twice, so a log read again changes nothing.
    pub fn insert_cache_miss_reports(&mut self, reports: &[CacheMissReport]) -> Result<()> {
        let mut st = self.tx.prepare_cached(
            "INSERT OR IGNORE INTO cache_miss_report(session_id, misses, rebuilds, ts_ms, requests, recached, last_miss_ms, causes)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
        for r in reports {
            let causes = serde_json::to_string(&r.causes).unwrap_or_else(|_| "[]".into());
            st.execute(params![r.session_id, n(r.misses), n(r.rebuilds), r.ts_ms, n(r.requests), n(r.recached_tokens), r.last_miss_ms, causes])?;
        }
        Ok(())
    }

    pub fn insert_session_accounts(&mut self, sessions: &[SessionAccount]) -> Result<()> {
        let mut st = self.tx.prepare_cached("INSERT OR IGNORE INTO account_session(tool, session_id, account) VALUES(?1, ?2, ?3)")?;
        for s in sessions {
            st.execute(params![s.tool.as_str(), s.session_id, s.account])?;
        }
        Ok(())
    }

    pub fn insert_limits(&mut self, limits: &[LimitSnapshot]) -> Result<()> {
        let mut st = self.tx.prepare_cached(
            "INSERT INTO limit_snapshot(ts_ms, provider, tool, account, limit_id, window, used_pct, resets_at, status,
                 plan, source, accuracy)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(source, account, limit_id, window, ts_ms) DO UPDATE SET
                 used_pct = COALESCE(used_pct, excluded.used_pct),
                 resets_at = COALESCE(resets_at, excluded.resets_at)",
        )?;
        // the clock the other records go by
        let now = latest_accepted_ms() - MAX_CLOCK_SKEW_MS;
        for l in limits {
            if l.is_damaged(now) {
                log::warn!("{} reading skipped: impossible time or window", l.source);
                continue;
            }
            st.execute(params![
                l.ts_ms,
                l.provider.as_str(),
                l.tool.as_str(),
                l.account.clone().unwrap_or_default(),
                l.limit_id,
                l.window,
                l.used_pct,
                // a reset time outside 1970–3000 is a damaged reading: keep the reading, drop the time
                l.resets_at_ms().map(|ms| ms / 1000),
                l.status,
                l.plan,
                l.source,
                l.accuracy.as_str(),
            ])?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_checkpoint(
        &mut self,
        path: &str,
        file_id: &str,
        parser: &str,
        size: u64,
        mtime_ms: i64,
        offset: u64,
        state: &serde_json::Value,
        warnings: usize,
        last_warning: Option<&str>,
    ) -> Result<()> {
        self.tx.execute(
            "INSERT INTO file_checkpoint(path, file_id, parser, size, mtime_ms, offset, state, warnings, last_warning, updated_ms)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(path) DO UPDATE SET file_id = excluded.file_id, parser = excluded.parser, size = excluded.size,
                 mtime_ms = excluded.mtime_ms, offset = excluded.offset, state = excluded.state,
                 warnings = excluded.warnings, last_warning = excluded.last_warning, updated_ms = excluded.updated_ms",
            params![
                path,
                file_id,
                parser,
                size as i64,
                mtime_ms,
                offset as i64,
                state.to_string(),
                warnings as i64,
                last_warning,
                chrono::Utc::now().timestamp_millis()
            ],
        )?;
        Ok(())
    }

    pub fn commit(self) -> Result<()> {
        self.tx.commit()?;
        self.project_cache.extend(self.new_projects);
        Ok(())
    }
}

/// Uniqueness key for a project directory. Windows paths are case-insensitive and tools
/// disagree on casing and separators, so they are folded.
pub fn normalize_project_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['\\', '/']);
    let looks_windows = trimmed.as_bytes().get(1) == Some(&b':') || trimmed.starts_with(r"\\");
    if looks_windows { trimmed.replace('/', "\\").to_lowercase() } else { trimmed.to_owned() }
}

pub fn project_name(path: &str) -> String {
    path.trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}

/// A file that is no database at all, one damaged anywhere, or one that lacks a table or column its
/// version has is not a backup: there is no SQLite text to show for it.
fn not_ours(e: rusqlite::Error) -> rusqlite::Error {
    match e {
        rusqlite::Error::SqliteFailure(f, _) if matches!(f.code, rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt) => rusqlite::Error::InvalidQuery,
        e if e.to_string().starts_with("no such column") || e.to_string().starts_with("no such table") => rusqlite::Error::InvalidQuery,
        e => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_name_uses_last_component() {
        assert_eq!(project_name(r"C:\work\my-app"), "my-app");
        assert_eq!(project_name(r"C:\work\my-app\"), "my-app");
        assert_eq!(project_name("/home/u/proj"), "proj");
        assert_eq!(project_name("C:"), "C:");
    }

    #[test]
    fn windows_project_paths_fold_case_and_separators() {
        assert_eq!(normalize_project_path(r"C:\Work\App\"), normalize_project_path("c:/work/app"));
        assert_eq!(normalize_project_path("/home/U/x/"), "/home/U/x");
    }
}
