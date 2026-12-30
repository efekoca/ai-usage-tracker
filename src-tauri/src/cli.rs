//! `ai-usage-tracker --json` and `--summary`: usage and limits printed for scripts, status bars and terminals.

use crate::commands::enabled_providers;
use crate::settings::Settings;
use chrono::{SecondsFormat, TimeZone};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Display;
use std::io::Write;
use std::path::Path;
use tracker_core::analytics::{self, Filter, LimitState, Period};
use tracker_core::model::{Provider, Tool};
use tracker_core::pricing::PriceBook;
use tracker_core::store::{ProjectRow, Store};

pub(crate) const FLAG: &str = "--json";
pub(crate) const SUMMARY_FLAG: &str = "--summary";
/// The JSON output's own version, raised only when a field changes meaning or goes away.
const SCHEMA: u32 = 1;
const PERIODS: [(&str, Period); 7] = [
    ("today", Period::Today),
    ("7d", Period::Days7),
    ("30d", Period::Month1),
    ("3m", Period::Months3),
    ("6m", Period::Months6),
    ("1y", Period::Year1),
    ("all", Period::All),
];
const TOOL_NAMES: &str = "claude_code, codex, claude_desktop, antigravity, opencode";

pub(crate) fn wants_cli(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| matches!(a.as_str(), FLAG | SUMMARY_FLAG | "--help" | "-h"))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Json,
    Summary,
}

#[derive(Debug, PartialEq, Eq)]
struct CliOpts {
    mode: OutputMode,
    period: (&'static str, Period),
    tools: Vec<Tool>,
    projects: Vec<String>,
    help: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum ArgError {
    Period(String),
    Tool(String),
    ProjectMissing,
    ModeMissing,
    ConflictingModes,
    /// Anything else, so a typo is not answered with today's figures.
    Unknown(String),
}

fn is_flag_token(s: &str) -> bool {
    matches!(s, FLAG | SUMMARY_FLAG | "--help" | "-h" | "--period" | "--tool" | "--project")
        || s.starts_with("--period=")
        || s.starts_with("--tool=")
        || s.starts_with("--project=")
}

fn parse_tool(raw: &str) -> Option<Tool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude_code" | "claude-code" | "claude" => Some(Tool::ClaudeCode),
        "codex" | "openai" => Some(Tool::Codex),
        "claude_desktop" | "claude-desktop" | "desktop" => Some(Tool::ClaudeDesktop),
        "antigravity" | "agy" | "gemini" => Some(Tool::Antigravity),
        "opencode" | "open_code" | "open-code" => Some(Tool::OpenCode),
        _ => None,
    }
}

fn parse_args(args: &[String]) -> Result<CliOpts, ArgError> {
    // `--help` / `-h` always prints usage regardless of other tokens
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(CliOpts {
            mode: OutputMode::Json,
            period: PERIODS[0],
            tools: Vec::new(),
            projects: Vec::new(),
            help: true,
        });
    }

    let mut mode: Option<OutputMode> = None;
    let mut period_name: Option<String> = None;
    let mut tools: Vec<Tool> = Vec::new();
    let mut projects: Vec<String> = Vec::new();

    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        if a == FLAG {
            if mode == Some(OutputMode::Summary) {
                return Err(ArgError::ConflictingModes);
            }
            mode = Some(OutputMode::Json);
        } else if a == SUMMARY_FLAG {
            if mode == Some(OutputMode::Json) {
                return Err(ArgError::ConflictingModes);
            }
            mode = Some(OutputMode::Summary);
        } else if a == "--period" {
            let val = match it.peek() {
                Some(next) if !is_flag_token(next) => it.next().cloned().unwrap_or_default(),
                _ => return Err(ArgError::Period(String::new())),
            };
            period_name = Some(val);
        } else if let Some(v) = a.strip_prefix("--period=") {
            period_name = Some(v.to_owned());
        } else if a == "--tool" {
            let val = match it.peek() {
                Some(next) if !is_flag_token(next) => it.next().cloned().unwrap_or_default(),
                _ => return Err(ArgError::Tool(String::new())),
            };
            push_tools(&mut tools, &val)?;
        } else if let Some(v) = a.strip_prefix("--tool=") {
            push_tools(&mut tools, v)?;
        } else if a == "--project" {
            let val = match it.peek() {
                Some(next) if !is_flag_token(next) => it.next().cloned().unwrap_or_default(),
                _ => return Err(ArgError::ProjectMissing),
            };
            if val.trim().is_empty() {
                return Err(ArgError::ProjectMissing);
            }
            projects.push(val.trim().to_owned());
        } else if let Some(v) = a.strip_prefix("--project=") {
            if v.trim().is_empty() {
                return Err(ArgError::ProjectMissing);
            }
            projects.push(v.trim().to_owned());
        } else {
            return Err(ArgError::Unknown(a.clone()));
        }
    }

    let mode = mode.ok_or(ArgError::ModeMissing)?;
    let period = match period_name {
        None => PERIODS[0],
        Some(name) => PERIODS
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
            .copied()
            .ok_or(ArgError::Period(name))?,
    };
    Ok(CliOpts { mode, period, tools, projects, help: false })
}

fn push_tools(out: &mut Vec<Tool>, raw: &str) -> Result<(), ArgError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ArgError::Tool(String::new()));
    }
    for part in trimmed.split(',') {
        let p = part.trim();
        let tool = parse_tool(p).ok_or_else(|| ArgError::Tool(p.to_owned()))?;
        if !out.contains(&tool) {
            out.push(tool);
        }
    }
    Ok(())
}

fn usage_line(tr: bool) -> String {
    let names = PERIODS.map(|(n, _)| n).join(", ");
    if tr {
        format!("Kullanım: (--json | --summary) [--period {names}] [--tool {TOOL_NAMES}] [--project <ad-veya-id>]")
    } else {
        format!("Usage: (--json | --summary) [--period {names}] [--tool {TOOL_NAMES}] [--project <name-or-id>]")
    }
}

fn normalize_path(raw: &str) -> String {
    raw.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn resolve_projects(all: &[ProjectRow], queries: &[String], hide_all: bool, tr: bool) -> Result<(Vec<i64>, Vec<String>), String> {
    let mut ids = Vec::new();
    let mut labels = Vec::new();
    for q in queries {
        let trimmed = q.trim();
        let not_found = || {
            if tr {
                format!("Proje bulunamadı: {trimmed}")
            } else {
                format!("Project not found: {trimmed}")
            }
        };

        // Explicit `#id` always looks up by numeric ID only (never falls through to substring search).
        if let Some(id_str) = trimmed.strip_prefix('#') {
            let Some(id) = id_str.parse::<i64>().ok() else {
                return Err(not_found());
            };
            let Some(one) = all.iter().find(|p| p.id == id) else {
                return Err(not_found());
            };
            if !ids.contains(&one.id) {
                ids.push(one.id);
                let label = if hide_all || one.hidden { format!("#{}", one.id) } else { one.name.clone() };
                labels.push(label);
            }
            continue;
        }

        let by_id = trimmed.parse::<i64>().ok().and_then(|id| all.iter().find(|p| p.id == id));
        let matched: Vec<&ProjectRow> = if let Some(p) = by_id {
            vec![p]
        } else {
            // Hidden projects can only be selected by numeric ID / `#id`, never by probing name/path.
            let visible: Vec<&ProjectRow> = all.iter().filter(|p| !hide_all && !p.hidden).collect();
            let needle = trimmed.to_lowercase();
            let needle_path = normalize_path(trimmed);
            let exact: Vec<&ProjectRow> = visible.iter().copied().filter(|p| p.name.to_lowercase() == needle).collect();
            if !exact.is_empty() {
                exact
            } else {
                let suffix = needle_path.trim_start_matches('/');
                visible
                    .into_iter()
                    .filter(|p| {
                        let path_norm = normalize_path(&p.path);
                        p.name.to_lowercase().contains(&needle)
                            || (!needle_path.is_empty() && path_norm == needle_path)
                            || (!suffix.is_empty() && path_norm.ends_with(&format!("/{suffix}")))
                    })
                    .collect()
            }
        };
        match matched.as_slice() {
            [] => return Err(not_found()),
            [one] => {
                if !ids.contains(&one.id) {
                    ids.push(one.id);
                    let label = if hide_all || one.hidden { format!("#{}", one.id) } else { one.name.clone() };
                    labels.push(label);
                }
            }
            many => {
                let choices: Vec<String> = many
                    .iter()
                    .take(5)
                    .map(|p| if hide_all || p.hidden { format!("#{}", p.id) } else { format!("{} (#{})", p.name, p.id) })
                    .collect();
                return Err(if tr {
                    format!("Birden fazla proje '{trimmed}' ile eşleşti: {}. Proje kimliğini (#id) verin.", choices.join(", "))
                } else {
                    format!("Multiple projects match '{trimmed}': {}. Pass the project id (#id).", choices.join(", "))
                });
            }
        }
    }
    Ok((ids, labels))
}

pub fn cli_main() -> i32 {
    #[cfg(windows)]
    attach_console();
    let tr = crate::windows::system_is_turkish();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let names = PERIODS.map(|(n, _)| n).join(", ");
    let opts = match parse_args(&args) {
        Ok(o) => o,
        Err(ArgError::Period(name)) => {
            return fail(&if tr {
                format!("Bilinmeyen dönem: {name}. Şunlardan biri olabilir: {names}")
            } else {
                format!("Unknown period: {name}. Use one of: {names}")
            });
        }
        Err(ArgError::Tool(name)) => {
            return fail(&if tr {
                format!("Bilinmeyen araç: {name}. Şunlardan biri olabilir: {TOOL_NAMES}")
            } else {
                format!("Unknown tool: {name}. Use one of: {TOOL_NAMES}")
            });
        }
        Err(ArgError::ProjectMissing) => {
            return fail(&if tr {
                format!("--project için bir proje adı veya kimliği girin. {}", usage_line(true))
            } else {
                format!("Missing value for --project. {}", usage_line(false))
            });
        }
        Err(ArgError::ModeMissing) => {
            return fail(&usage_line(tr));
        }
        Err(ArgError::ConflictingModes) => {
            return fail(&if tr {
                format!("--json ve --summary birlikte kullanılamaz. {}", usage_line(true))
            } else {
                format!("Cannot combine --json and --summary. {}", usage_line(false))
            });
        }
        Err(ArgError::Unknown(a)) => {
            return fail(&if tr {
                format!("Bilinmeyen seçenek: {a}. {}", usage_line(true))
            } else {
                format!("Unknown option: {a}. {}", usage_line(false))
            });
        }
    };
    if opts.help {
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{}", usage_line(tr));
        let _ = out.flush();
        return 0;
    }

    let Some(data_dir) = tracker_core::store::default_data_dir() else {
        return fail(if tr { "Veri klasörü bulunamadı." } else { "No data folder found." });
    };
    let db = data_dir.join("tracker.db");
    if !db.is_file() {
        return fail(if tr {
            "Henüz veri yok. AI Usage Tracker'ı bir kez açın."
        } else {
            "No data yet. Open AI Usage Tracker once."
        });
    }
    let store = match Store::open_read_only(&db) {
        Ok(s) => s,
        Err(e) => return fail(&e.to_string()),
    };
    match store.schema_age() {
        Ok(std::cmp::Ordering::Equal) => {}
        Ok(std::cmp::Ordering::Less) => {
            return fail(if tr {
                "Veriler bu sürüme göre güncel değil. AI Usage Tracker'ı bir kez açıp yeniden deneyin."
            } else {
                "The data is not up to date for this version. Open AI Usage Tracker once and try again."
            });
        }
        // opening this older app never lowers it, so only an update helps
        Ok(std::cmp::Ordering::Greater) => {
            return fail(if tr {
                "Veriler AI Usage Tracker'ın daha yeni bir sürümüyle kaydedilmiş. Uygulamayı güncelleyip yeniden deneyin."
            } else {
                "The data was saved by a newer version of AI Usage Tracker. Update the app and try again."
            });
        }
        Err(e) => return fail(&e.to_string()),
    }
    let settings = Settings::load(&store);
    let (project_ids, project_labels) = if opts.projects.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let all = match store.projects() {
            Ok(p) => p,
            Err(e) => return fail(&e.to_string()),
        };
        match resolve_projects(&all, &opts.projects, settings.hide_project_names, tr) {
            Ok(r) => r,
            Err(e) => return fail(&e),
        }
    };
    let filter = Filter { tools: opts.tools.clone(), projects: project_ids, ..Default::default() };
    let (book, _) = crate::state::load_price_book(&data_dir);
    let now = now_ms();

    let output = match opts.mode {
        OutputMode::Json => build_filtered(&store, &book, &settings, opts.period, &filter, &project_labels, now, &chrono::Local)
            .map(|v| serde_json::to_string_pretty(&v).unwrap_or_default()),
        OutputMode::Summary => build_summary(&store, &book, &settings, opts.period, &filter, &project_labels, now, &chrono::Local),
    };
    match output {
        Ok(line) => {
            let mut out = std::io::stdout();
            // a script that stopped reading must not take the run for a success
            match writeln!(out, "{line}").and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(e) => fail(&e.to_string()),
            }
        }
        Err(e) => fail(&e.to_string()),
    }
}

fn fail(message: &str) -> i32 {
    eprintln!("{message}");
    1
}

fn matching_providers(settings: &Settings, filter: &Filter) -> HashSet<Provider> {
    let enabled = enabled_providers(settings);
    if filter.tools.is_empty() {
        return enabled;
    }
    let wanted: Vec<Provider> = filter.tools.iter().filter_map(|t| t.provider()).collect();
    enabled.into_iter().filter(|p| wanted.contains(p)).collect()
}

#[cfg(test)]
pub(crate) fn build<Tz: TimeZone>(
    store: &Store,
    book: &PriceBook,
    settings: &Settings,
    period: (&str, Period),
    now_ms: i64,
    tz: &Tz,
) -> analytics::Result<Value>
where
    Tz::Offset: Display,
{
    build_filtered(store, book, settings, period, &Filter::default(), &[], now_ms, tz)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_filtered<Tz: TimeZone>(
    store: &Store,
    book: &PriceBook,
    settings: &Settings,
    (name, period): (&str, Period),
    filter: &Filter,
    project_labels: &[String],
    now_ms: i64,
    tz: &Tz,
) -> analytics::Result<Value>
where
    Tz::Offset: Display,
{
    let at = |ms: i64| tz.timestamp_millis_opt(ms).single().map(|d| d.to_rfc3339_opts(SecondsFormat::Secs, true));
    let money = |usd: f64| (usd * 10_000.0).round() / 10_000.0;
    let range = analytics::period_range(period, tz, now_ms, store.first_event_ms()?);
    let r = analytics::report(store, book, range, filter, tz, now_ms)?;
    let k = &r.totals.tokens;
    let by_tool: Vec<Value> = r
        .by_tool
        .iter()
        .map(|g| json!({ "tool": g.key, "requests": g.totals.events, "tokens": g.totals.total_tokens, "cost_usd": money(g.totals.cost_usd) }))
        .collect();
    let by_project: Vec<Value> = r
        .by_project
        .iter()
        .map(|g| {
            let hidden = settings.hide_project_names || g.hidden;
            let id = g.key.parse::<i64>().ok();
            let name = if g.key == "none" {
                Value::Null
            } else if hidden {
                json!(format!("#{}", g.key))
            } else {
                json!(g.label)
            };
            json!({
                "id": id,
                "name": name,
                "hidden": hidden && g.key != "none",
                "requests": g.totals.events,
                "tokens": g.totals.total_tokens,
                "cost_usd": money(g.totals.cost_usd),
            })
        })
        .collect();
    // the account in use, as the widget and the menu bar show it
    let providers = matching_providers(settings, filter);
    let limits: Vec<Value> = analytics::limits_summary(store, book, now_ms, &settings.thresholds)?
        .into_iter()
        .filter(|l| l.active && providers.contains(&l.provider))
        .map(|l| {
            json!({
                "provider": l.provider,
                "pool": (!l.limit_id.is_empty()).then_some(&l.limit_id),
                "window": l.window,
                "window_minutes": l.window_minutes,
                // a window that reset since the reading has an unknown use
                "used_pct": l.used_pct.filter(|_| l.state != LimitState::Reset),
                "resets_at": l.resets_at.and_then(|s| at(s.saturating_mul(1000))),
                "observed_at": l.observed_ms.and_then(at),
                "state": l.state,
                // a budget set under Limits, not a reading
                "budget": l.source == "user_threshold",
                "fills_at": l.forecast.as_ref().and_then(|f| f.fills_at_ms).and_then(at),
                "blocked": l.blocked,
                "plan": l.plan,
            })
        })
        .collect();
    let mut obj = json!({
        "schema": SCHEMA,
        "generated_at": at(now_ms),
        "period": { "name": name, "from": at(range.from_ms), "to": at(range.to_ms) },
        "usage": {
            "requests": r.totals.events,
            "tokens": { "input": k.input, "output": k.output, "cache_read": k.cache_read, "cache_write": k.cache_write, "total": r.totals.total_tokens },
            "cost_usd": money(r.totals.cost_usd),
            "unpriced_requests": r.totals.unpriced_events,
            "by_tool": by_tool,
            "by_project": by_project,
        },
        "limits": limits,
    });
    if (!filter.tools.is_empty() || !filter.projects.is_empty())
        && let Some(map) = obj.as_object_mut()
    {
        map.insert(
            "filters".into(),
            json!({
                "tools": filter.tools.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
                "projects": project_labels,
            }),
        );
    }
    Ok(obj)
}

fn format_compact_tokens(n: u64) -> String {
    if n >= 999_950_000 {
        format!("{:.1}B", n as f64 / 1e9)
    } else if n >= 999_950 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

fn format_currency(usd: f64, settings: &Settings) -> String {
    let is_usd = matches!(settings.currency.as_str(), "USD" | "");
    let fx = if !is_usd && settings.fx_rate.is_finite() && settings.fx_rate > 0.0 { settings.fx_rate } else { 1.0 };
    let v = usd * fx;
    let sym = match settings.currency.as_str() {
        "USD" | "" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "TRY" => "₺",
        "JPY" => "¥",
        other => return format!("{v:.2} {other}"),
    };
    if settings.currency == "JPY" {
        format!("{sym}{v:.0}")
    } else {
        format!("{sym}{v:.2}")
    }
}

fn short_provider(p: Provider) -> &'static str {
    match p {
        Provider::Anthropic => "Cl",
        Provider::OpenAI => "Cx",
        Provider::Google => "Ag",
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_summary<Tz: TimeZone>(
    store: &Store,
    book: &PriceBook,
    settings: &Settings,
    (name, period): (&str, Period),
    filter: &Filter,
    project_labels: &[String],
    now_ms: i64,
    tz: &Tz,
) -> analytics::Result<String>
where
    Tz::Offset: Display,
{
    let range = analytics::period_range(period, tz, now_ms, store.first_event_ms()?);
    let r = analytics::report(store, book, range, filter, tz, now_ms)?;
    let mut parts: Vec<String> = Vec::new();

    // Plan limits are account-wide, so show them unless the user explicitly filtered down to a project.
    if filter.projects.is_empty() {
        let providers = matching_providers(settings, filter);
        let remaining = settings.limit_display == "remaining";
        let views = analytics::limits_summary(store, book, now_ms, &settings.thresholds)?;
        // `(window_key, raw_effective_used_pct, formatted_text)`
        let mut by_provider: BTreeMap<Provider, Vec<(String, f64, String)>> = BTreeMap::new();
        for l in views.into_iter().filter(|l| l.active && providers.contains(&l.provider)) {
            if l.source == "user_threshold" || !matches!(l.state, LimitState::Fresh | LimitState::Behind) {
                continue;
            }
            let Some(used) = l.used_pct else { continue };
            let win = match l.window.as_str() {
                "five_hour" => "5h",
                "one_day" => "1d",
                "seven_day" => "7d",
                "thirty_day" => "30d",
                _ => continue,
            };
            let effective_used = if l.blocked { 100.0 } else { used.clamp(0.0, 100.0) };
            let shown = if remaining { (100.0 - effective_used).clamp(0.0, 100.0) } else { effective_used };
            let tilde = if !l.blocked && l.state == LimitState::Behind { "~" } else { "" };
            let text = format!("{win} {tilde}{:.0}%", shown.round());
            let entry = by_provider.entry(l.provider).or_default();
            // For multi-pool providers (e.g. Antigravity gemini + 3p), keep the fuller reading per window.
            if let Some(existing) = entry.iter_mut().find(|(w, _, _)| w == win) {
                if effective_used > existing.1 {
                    existing.1 = effective_used;
                    existing.2 = text;
                }
            } else {
                entry.push((win.into(), effective_used, text));
            }
        }
        for (p, mut items) in by_provider {
            items.sort_by_key(|(w, _, _)| match w.as_str() {
                "5h" => 0,
                "1d" => 1,
                "7d" => 2,
                "30d" => 3,
                _ => 4,
            });
            let joined = items.into_iter().map(|(_, _, s)| s).collect::<Vec<_>>().join(" ");
            parts.push(format!("{} {joined}", short_provider(p)));
        }
    }

    let scope = match (!project_labels.is_empty(), !filter.tools.is_empty()) {
        (true, true) => {
            let ts: Vec<&str> = filter.tools.iter().map(|t| t.as_str()).collect();
            format!("{} / {} ({name})", project_labels.join(", "), ts.join(", "))
        }
        (true, false) => format!("{} ({name})", project_labels.join(", ")),
        (false, true) => {
            let ts: Vec<&str> = filter.tools.iter().map(|t| t.as_str()).collect();
            format!("{} ({name})", ts.join(", "))
        }
        (false, false) => {
            if name == "today" {
                "Today".to_owned()
            } else {
                name.to_owned()
            }
        }
    };

    let tok = format_compact_tokens(r.totals.total_tokens);
    let cost_str = if r.totals.events > 0 && r.totals.unpriced_events == r.totals.events {
        "-".to_owned()
    } else {
        let prefix = if r.totals.unpriced_events > 0 { ">=" } else { "" };
        format!("{prefix}{}", format_currency(r.totals.cost_usd, settings))
    };
    let usage = if !project_labels.is_empty() || !filter.tools.is_empty() {
        format!("{scope}: {tok} tok ({cost_str}, {} req)", r.totals.events)
    } else {
        format!("{scope}: {tok} tok ({cost_str})")
    };
    parts.push(usage);
    Ok(parts.join(" | "))
}

/// What to type in a terminal to run this copy: PowerShell on Windows, any POSIX shell elsewhere.
pub(crate) fn terminal_command(exe: &Path) -> String {
    let cmd = crate::capture::quoted_command(&exe.to_string_lossy(), None, !cfg!(windows), FLAG);
    // PowerShell waits for a windowed program only while it reads the program's output
    if cfg!(windows) { format!("{cmd} | Out-String") } else { cmd }
}

/// A windowed program has no console: piped output has a handle of its own, output typed in a
/// terminal goes to that terminal's console.
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
    // SAFETY: plain Win32 calls with no pointers of ours
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracker_core::model::{Accuracy, LimitSnapshot, Provider, Tokens, Tool, UsageEvent};

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_modes_periods_tools_and_projects() {
        assert!(wants_cli(&args(&["bin", "--help"])));
        assert!(wants_cli(&args(&["bin", "-h"])));
        assert!(wants_cli(&args(&["bin", "--summary"])));

        let h = parse_args(&args(&["--help"])).unwrap();
        assert!(h.help);
        assert!(parse_args(&args(&["--json", "--summary", "--help"])).unwrap().help);

        let o = parse_args(&args(&["--json"])).unwrap();
        assert_eq!((o.mode, o.period, o.tools, o.projects), (OutputMode::Json, ("today", Period::Today), vec![], vec![]));

        let o = parse_args(&args(&["--json", "--period", "7d", "--tool", "claude,codex", "--project", "alpha"])).unwrap();
        assert_eq!(o.mode, OutputMode::Json);
        assert_eq!(o.period, ("7d", Period::Days7));
        assert_eq!(o.tools, vec![Tool::ClaudeCode, Tool::Codex]);
        assert_eq!(o.projects, vec!["alpha"]);

        let o = parse_args(&args(&["--summary", "--period=ALL", "--tool=agy", "--project=my-app"])).unwrap();
        assert_eq!(o.mode, OutputMode::Summary);
        assert_eq!(o.period, ("all", Period::All));
        assert_eq!(o.tools, vec![Tool::Antigravity]);
        assert_eq!(o.projects, vec!["my-app"]);

        // Missing option values must not swallow adjacent flags
        assert_eq!(parse_args(&args(&["--project", "--summary"])), Err(ArgError::ProjectMissing));
        assert_eq!(parse_args(&args(&["--json", "--period", "--tool", "codex"])), Err(ArgError::Period(String::new())));
        assert_eq!(parse_args(&args(&["--json", "--tool", "--period", "7d"])), Err(ArgError::Tool(String::new())));

        assert_eq!(parse_args(&args(&["--json", "--summary"])), Err(ArgError::ConflictingModes));
        assert_eq!(parse_args(&args(&["--json", "--period", "week"])), Err(ArgError::Period("week".into())));
        assert_eq!(parse_args(&args(&["--json", "--period"])), Err(ArgError::Period(String::new())));
        assert_eq!(parse_args(&args(&["--json", "--tool", "nope"])), Err(ArgError::Tool("nope".into())));
        assert_eq!(parse_args(&args(&["--json", "--project"])), Err(ArgError::ProjectMissing));
        assert_eq!(parse_args(&args(&["--json", "7d"])), Err(ArgError::Unknown("7d".into())));
        assert_eq!(parse_args(&args(&["--json", "--peroid", "30d"])), Err(ArgError::Unknown("--peroid".into())));
    }

    #[test]
    fn resolves_projects_with_privacy_unicode_windows_paths_and_strict_hash_ids() {
        let rows = vec![
            ProjectRow { id: 1, name: "secret-client".into(), path: "/work/secret-client".into(), hidden: true },
            ProjectRow { id: 2, name: "Ödev".into(), path: r"C:\Users\efe\Ödev".into(), hidden: false },
            ProjectRow { id: 3, name: "issue-#99".into(), path: "/work/issue-#99".into(), hidden: false },
        ];
        // Hidden project cannot be discovered via name or path probes, only via explicit ID / #id
        assert!(resolve_projects(&rows, &["secret".into()], false, false).is_err());
        assert!(resolve_projects(&rows, &["/work/secret-client".into()], false, false).is_err());
        assert_eq!(resolve_projects(&rows, &["#1".into()], false, false).unwrap(), (vec![1], vec!["#1".into()]));
        assert!(resolve_projects(&rows, &["Ödev".into()], true, false).is_err(), "hide_all blocks all name matching");

        // Explicit #id never falls through to substring matching
        assert!(resolve_projects(&rows, &["#99".into()], false, false).is_err());

        // Unicode case-insensitivity and Windows paths work
        assert_eq!(resolve_projects(&rows, &["ödev".into()], false, false).unwrap(), (vec![2], vec!["Ödev".into()]));
        assert_eq!(resolve_projects(&rows, &[r"C:\Users\efe\ödev\".into()], false, false).unwrap(), (vec![2], vec!["Ödev".into()]));
        assert_eq!(resolve_projects(&rows, &["/work/issue-#99/".into()], false, false).unwrap(), (vec![3], vec!["issue-#99".into()]));
    }

    #[test]
    fn summary_formatting_handles_rollover_usd_fx_and_multipool() {
        assert_eq!(format_compact_tokens(999_960), "1.0M");
        assert_eq!(format_compact_tokens(999_960_000), "1.0B");

        // Stale fx_rate must never multiply USD
        let s = Settings { currency: "USD".into(), fx_rate: 40.0, ..Settings::default() };
        assert_eq!(format_currency(10.0, &s), "$10.00");
        let s_try = Settings { currency: "TRY".into(), fx_rate: 40.0, ..Settings::default() };
        assert_eq!(format_currency(10.0, &s_try), "₺400.00");
    }

    fn event(key: &str, ts_ms: i64, tool: Tool, model: &str, project: Option<&str>, input: u64, output: u64) -> UsageEvent {
        UsageEvent {
            key: key.into(),
            ts_ms,
            tool,
            client: Some("cli".into()),
            model: model.into(),
            project_path: project.map(str::to_owned),
            session_id: Some("s".into()),
            request_input: input,
            tokens: Tokens { input, output, ..Default::default() },
            web_search_requests: 0,
            speed: None,
            service_tier: None,
            inference_geo: None,
            request_id: None,
            accuracy: Accuracy::Exact,
            source: "test".into(),
            branch: None,
            agent: None,
            thread_id: None,
            limit_reset: None,
            creator: None,
            turn: None,
            effort: None,
        }
    }

    #[test]
    fn the_output_holds_the_periods_usage_and_the_limits_of_the_sources_in_use() {
        let tz = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
        let now = tz.with_ymd_and_hms(2026, 11, 15, 12, 0, 0).unwrap().timestamp_millis();
        let mut store = Store::open_in_memory().unwrap();
        let limit = |provider: Provider, tool: Tool, used: f64| LimitSnapshot {
            ts_ms: now - 60_000,
            provider,
            tool,
            account: None,
            limit_id: String::new(),
            window: "five_hour".into(),
            used_pct: Some(used),
            resets_at: Some(now / 1000 + 3600),
            status: None,
            plan: None,
            source: "test".into(),
            accuracy: Accuracy::Exact,
        };
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[
            event("a", now - 3_600_000, Tool::ClaudeCode, "claude-opus-5-5", Some("/p/notes"), 1_000, 200),
            event("b", now - 1_800_000, Tool::Codex, "gpt-5.6-terra", Some("/p/web"), 500, 100),
            // yesterday, outside today
            event("c", now - 30 * 3_600_000, Tool::ClaudeCode, "claude-opus-5-5", Some("/p/notes"), 9_000, 900),
        ])
        .unwrap();
        tx.insert_limits(&[limit(Provider::Anthropic, Tool::ClaudeCode, 46.0), limit(Provider::Google, Tool::Antigravity, 10.0)]).unwrap();
        tx.commit().unwrap();
        let book = PriceBook::default_book();
        let settings = Settings::default();

        let v = build(&store, &book, &settings, ("today", Period::Today), now, &tz).unwrap();
        assert_eq!(v["schema"], 1);
        assert_eq!(v["generated_at"], "2026-11-15T12:00:00+03:00");
        assert_eq!((v["period"]["from"].as_str(), v["period"]["to"].as_str()), (Some("2026-11-15T00:00:00+03:00"), Some("2026-11-16T00:00:00+03:00")));
        assert_eq!((v["usage"]["requests"].as_u64(), v["usage"]["tokens"]["total"].as_u64()), (Some(2), Some(1_800)));
        let tools: Vec<&str> = v["usage"]["by_tool"].as_array().unwrap().iter().filter_map(|t| t["tool"].as_str()).collect();
        assert_eq!(tools.len(), 2, "{tools:?}");
        assert_eq!(v["usage"]["by_project"].as_array().unwrap().len(), 2);
        assert!(v.get("filters").is_none());
        assert!(v["usage"]["cost_usd"].as_f64().unwrap() > 0.0);

        let limits = v["limits"].as_array().unwrap();
        assert_eq!(limits.len(), 1, "a source that is off shows no limits: {limits:?}");
        assert_eq!((limits[0]["provider"].as_str(), limits[0]["window"].as_str(), limits[0]["used_pct"].as_f64()), (Some("anthropic"), Some("five_hour"), Some(46.0)));
        assert_eq!(limits[0]["resets_at"], "2026-11-15T13:00:00+03:00");
        assert_eq!((limits[0]["state"].as_str(), limits[0]["budget"].as_bool()), (Some("fresh"), Some(false)));

        let week = build(&store, &book, &settings, ("7d", Period::Days7), now, &tz).unwrap();
        assert_eq!((week["period"]["name"].as_str(), week["usage"]["requests"].as_u64()), (Some("7d"), Some(3)));

        // Tool filter restricts both usage and limits
        let codex_filter = Filter { tools: vec![Tool::Codex], ..Default::default() };
        let codex_json = build_filtered(&store, &book, &settings, ("today", Period::Today), &codex_filter, &[], now, &tz).unwrap();
        assert_eq!(codex_json["usage"]["requests"], 1);
        assert_eq!(codex_json["usage"]["tokens"]["total"], 600);
        assert!(codex_json["limits"].as_array().unwrap().is_empty(), "anthropic limit excluded when filtering by codex");
        assert_eq!(codex_json["filters"]["tools"], json!(["codex"]));

        // Project resolution and --summary formatting (including combined --project + --tool scope)
        let all_projects = store.projects().unwrap();
        let (pids, plabels) = resolve_projects(&all_projects, &["notes".into()], false, false).unwrap();
        assert_eq!(plabels, vec!["notes"]);
        let pfilter = Filter { projects: pids.clone(), ..Default::default() };
        let psummary = build_summary(&store, &book, &settings, ("7d", Period::Days7), &pfilter, &plabels, now, &tz).unwrap();
        assert!(psummary.starts_with("notes (7d): 11.1K tok ($"), "{psummary}");
        assert!(psummary.ends_with(", 2 req)"), "{psummary}");

        let combined = Filter { projects: pids, tools: vec![Tool::ClaudeCode], ..Default::default() };
        let csummary = build_summary(&store, &book, &settings, ("7d", Period::Days7), &combined, &plabels, now, &tz).unwrap();
        assert!(csummary.starts_with("notes / claude_code (7d):"), "{csummary}");

        // Unfiltered summary includes limits + Today totals
        let full_summary = build_summary(&store, &book, &settings, ("today", Period::Today), &Filter::default(), &[], now, &tz).unwrap();
        assert!(full_summary.starts_with("Cl 5h 46% | Today: 1.8K tok ($"), "{full_summary}");

        // Daily (1d) and 30-day (30d) windows also render in canonical order in --summary
        {
            let mut tx = store.transaction().unwrap();
            let mk = |window: &str, used: f64| LimitSnapshot {
                ts_ms: now - 60_000,
                provider: Provider::OpenAI,
                tool: Tool::Codex,
                account: None,
                limit_id: "codex".into(),
                window: window.into(),
                used_pct: Some(used),
                resets_at: Some(now / 1000 + 86_400),
                status: None,
                plan: Some("free".into()),
                source: "test".into(),
                accuracy: Accuracy::Exact,
            };
            tx.insert_limits(&[mk("thirty_day", 33.0), mk("one_day", 12.0)]).unwrap();
            tx.commit().unwrap();
        }
        let codex_summary = build_summary(&store, &book, &settings, ("today", Period::Today), &codex_filter, &[], now, &tz).unwrap();
        assert!(codex_summary.starts_with("Cx 1d 12% 30d 33% | codex (today):"), "{codex_summary}");
    }

    #[test]
    fn a_read_only_archive_is_read_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tracker.db");
        let mut store = Store::open(&path).unwrap();
        let mut tx = store.transaction().unwrap();
        tx.upsert_events(&[event("a", now_ms() - 60_000, Tool::ClaudeCode, "claude-opus-5-5", Some("/p/notes"), 1_000, 200)]).unwrap();
        tx.commit().unwrap();
        drop(store);

        let ro = Store::open_read_only(&path).unwrap();
        assert_eq!(ro.schema_age().unwrap(), std::cmp::Ordering::Equal);
        let v = build(&ro, &PriceBook::default_book(), &Settings::load(&ro), PERIODS[0], now_ms(), &chrono::Utc).unwrap();
        assert_eq!(v["usage"]["requests"], 1);
        assert!(ro.conn().execute("DELETE FROM usage_event", []).is_err(), "nothing can be written");

        let set = |v: i64| tracker_core::rusqlite::Connection::open(&path).unwrap().pragma_update(None, "user_version", v).unwrap();
        set(999);
        assert_eq!(Store::open_read_only(&path).unwrap().schema_age().unwrap(), std::cmp::Ordering::Greater, "an archive a newer build left");
        set(1);
        assert_eq!(Store::open_read_only(&path).unwrap().schema_age().unwrap(), std::cmp::Ordering::Less, "an archive an older build left");
    }
}
