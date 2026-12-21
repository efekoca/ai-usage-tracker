//! Missing fields, and fields whose type no longer fits, fall back to their defaults, and fields
//! this version does not know are kept, so older or newer settings never break startup or get lost.

use serde::{Deserialize, Serialize};
use tracker_core::analytics::Threshold;
use tracker_core::discovery::{ExtraPaths, SourceId};
use tracker_core::store::Store;

const KEY: &str = "settings.v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WidgetItem {
    /// `primary` (big number), `cost`, `limit_five_hour`, `limit_seven_day`,
    /// `limit_seven_day_fable`, `opencode`, `tools`, `week_cost`, `month_cost`, `week_tokens`, `updated`
    pub kind: String,
    pub enabled: bool,
}

fn default_items() -> Vec<WidgetItem> {
    [
        ("primary", true),
        ("cost", true),
        ("limit_five_hour", true),
        ("limit_seven_day", true),
        ("limit_seven_day_fable", false),
        ("opencode", true),
        ("tools", false),
        ("week_tokens", false),
        ("week_cost", false),
        ("month_cost", false),
        ("updated", false),
    ]
    .into_iter()
    .map(|(k, e)| WidgetItem { kind: k.into(), enabled: e })
    .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetSettings {
    pub visible: bool,
    pub opacity: f64,
    /// Context-menu preset "s" | "m" | "l"; the actual size is `scale`.
    pub size: String,
    pub scale: f64,
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// `x` and `y` are points: macOS saves them so, as its screens can each have a scale of their
    /// own. Earlier versions saved pixels.
    pub points: bool,
    /// Corner kept while resizing ("bottom-right", …); empty once the user drags the widget.
    pub anchor: String,
    pub auto_hide_fullscreen: bool,
    /// "horizontal" | "vertical" | "line"
    pub layout: String,
    pub items: Vec<WidgetItem>,
    /// Which providers to show; empty = all enabled ones.
    pub providers: Vec<String>,
    /// Order of the providers' limits, top or left first.
    pub provider_order: Vec<String>,
    /// Antigravity pool shown: "fullest" | "gemini" | "3p" | "all".
    pub antigravity_pool: String,
    /// Other Codex and Claude accounts shown beside each one's account in use, by digest.
    #[serde(alias = "codex_accounts")]
    pub accounts: Vec<String>,
    /// "today" | "days7" | "month1"
    pub primary_period: String,
    /// "tokens" | "cost"
    pub primary_metric: String,
    /// "ring" | "bar" | "text"
    pub limit_style: String,
    /// "system" | "light" | "dark"
    pub theme: String,
    /// `#rrggbb`, or empty for the system accent.
    pub accent: String,
    pub corner_radius: f64,
    pub border: bool,
    pub shadow: bool,
    pub show_labels: bool,
    /// Each tool's mark next to its limits.
    pub show_icons: bool,
    pub show_reset_time: bool,
    pub warn_at: f64,
    pub high_at: f64,
    pub always_on_top: bool,
    pub lock_position: bool,
    /// "open_dashboard" | "none"
    pub click_action: String,
    /// Empty = the app font (Inter).
    pub font_family: String,
    pub text_scale: f64,
    pub number_scale: f64,
    pub number_weight: u16,
    pub tabular_nums: bool,
    /// Empty = no shortcut.
    pub hotkey: String,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for WidgetSettings {
    fn default() -> Self {
        WidgetSettings {
            visible: true,
            opacity: 0.85,
            size: "m".into(),
            scale: 1.0,
            x: None,
            y: None,
            points: false,
            anchor: "bottom-right".into(),
            auto_hide_fullscreen: true,
            layout: "horizontal".into(),
            items: default_items(),
            providers: Vec::new(),
            provider_order: PROVIDER_ORDER.iter().map(|p| p.to_string()).collect(),
            antigravity_pool: "fullest".into(),
            accounts: Vec::new(),
            primary_period: "today".into(),
            primary_metric: "tokens".into(),
            limit_style: "ring".into(),
            theme: "system".into(),
            accent: String::new(),
            corner_radius: 14.0,
            border: true,
            shadow: false,
            show_labels: true,
            show_icons: false,
            show_reset_time: false,
            warn_at: 70.0,
            high_at: 90.0,
            always_on_top: true,
            lock_position: false,
            click_action: "open_dashboard".into(),
            font_family: String::new(),
            text_scale: 1.0,
            number_scale: 1.0,
            number_weight: 700,
            tabular_nums: true,
            hotkey: DEFAULT_HOTKEY.into(),
            extra: Default::default(),
        }
    }
}

impl WidgetSettings {
    pub fn normalize(&mut self) {
        // an item added in a later version takes its default place and state
        let defaults = default_items();
        for (n, d) in defaults.iter().enumerate() {
            if !self.items.iter().any(|i| i.kind == d.kind) {
                let at = defaults[..n].iter().rev().find_map(|p| self.items.iter().position(|i| i.kind == p.kind)).map_or(0, |i| i + 1);
                self.items.insert(at, d.clone());
            }
        }
        self.items.retain(|i| default_items().iter().any(|d| d.kind == i.kind));
        // each item once: the widget keys its rows by kind
        let mut seen = Vec::new();
        self.items.retain(|i| !seen.contains(&i.kind) && {
            seen.push(i.kind.clone());
            true
        });
        // the accent is placed into CSS, so only a plain hex color is kept
        if !self.accent.is_empty() && !is_hex_color(&self.accent) {
            self.accent.clear();
        }
        let mut order: Vec<String> = Vec::new();
        for p in self.provider_order.iter().map(String::as_str).chain(PROVIDER_ORDER) {
            if PROVIDER_ORDER.contains(&p) && !order.iter().any(|o| o == p) {
                order.push(p.to_owned());
            }
        }
        self.provider_order = order;
        if !["fullest", "gemini", "3p", "all"].contains(&self.antigravity_pool.as_str()) {
            self.antigravity_pool = "fullest".into();
        }
        known_once(&mut self.accounts, MAX_SHOWN_ACCOUNTS, |a| is_digest(a), |a, b| a == b);
        self.opacity = self.opacity.clamp(0.3, 1.0);
        self.scale = if self.scale.is_finite() { self.scale.clamp(0.6, 2.0) } else { 1.0 };
        self.corner_radius = self.corner_radius.clamp(0.0, 28.0);
        self.warn_at = self.warn_at.clamp(1.0, 100.0);
        self.high_at = self.high_at.clamp(self.warn_at, 100.0);
        let factor = |v: f64, lo: f64, hi: f64| if v.is_finite() { v.clamp(lo, hi) } else { 1.0 };
        self.text_scale = factor(self.text_scale, 0.8, 1.6);
        self.number_scale = factor(self.number_scale, 0.6, 2.0);
        self.number_weight = self.number_weight.clamp(300, 900) / 100 * 100;
        // the name is placed inside a CSS string; keep it a plain family name
        self.font_family = self
            .font_family
            .chars()
            .filter(|c| !matches!(c, '"' | '\'' | '\\' | ';' | '{' | '}' | '<' | '>'))
            .take(80)
            .collect::<String>()
            .trim()
            .to_string();
        self.hotkey = self.hotkey.trim().chars().take(64).collect();
    }
}

/// The widget's order before it could be changed.
const PROVIDER_ORDER: [&str; 3] = ["anthropic", "google", "openai"];

const MAX_SHOWN_ACCOUNTS: usize = 8;

/// A Codex or Claude account's id: 16 hex digits of its digest.
fn is_digest(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// An account is kept only on a Codex or Claude limit; elsewhere it is cleared.
fn keep_account(account: &mut String, provider: &str, limit_kind: bool) {
    if !(matches!(provider, "openai" | "anthropic") && limit_kind && is_digest(account)) {
        account.clear();
    }
}

/// Four keys, so it avoids combinations other programs or AltGr (Ctrl+Alt on many layouts) need.
pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+Shift+W";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TraySettings {
    /// A colored badge for the chosen limit instead of the app icon.
    pub show_percent: bool,
    /// What the badge shows: "number" (the limit's percent), "dial" (the app's dial filled to it), "tool"
    /// (the logo of the limit's tool) or one tool's logo: "anthropic", "openai", "google" or "opencode".
    pub mark: String,
    /// The badge takes its tool's color (`Settings::provider_colors`, else the tool's own) until the limit gets close.
    pub tool_color: bool,
    /// "auto" (the fullest current limit) or "<provider>:<window>", e.g. "anthropic:five_hour".
    pub limit: String,
    /// Text next to the icon (macOS and Linux; Windows has no room for it).
    pub title: bool,
    /// What the text shows, in order.
    pub items: Vec<TrayItem>,
    /// "name" ("Claude 5h"), "short" ("Cl 5h") or "none".
    pub label: String,
    /// "app" (the app's used/remaining choice), "used" or "remaining".
    pub value: String,
    /// "none", "countdown" ("2h 14m") or "time" ("18:40").
    pub reset: String,
    /// "percent", "bar" ("▰▰▱▱▱"), "bar_percent" or "dot" ("◑").
    pub style: String,
    pub separator: String,
    pub prefix: String,
    pub suffix: String,
    /// "⚠︎" before a value past the warning threshold.
    pub warn_mark: bool,
    /// Text only, without the icon (macOS).
    pub hide_icon: bool,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// One piece of the text next to the icon. `kind`: "limit", "forecast" (when a limit fills at
/// the current pace), "tokens", "cost", "sessions", "cache" (hit rate) or "scan" (last scan).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct TrayItem {
    pub kind: String,
    /// For usage kinds: empty for every tool, `opencode` for OpenCode alone.
    pub provider: String,
    /// "five_hour" or "seven_day"; Claude's limit items also "seven_day_fable".
    pub window: String,
    /// Antigravity's pool, "gemini" or "3p"; empty elsewhere.
    pub pool: String,
    /// "today", "days7" or "month1" for usage kinds.
    pub period: String,
    /// A Codex or Claude limit of this account (its digest); empty for the account in use.
    pub account: String,
}

impl TrayItem {
    /// Its place in the catalog, which lists the account in use only.
    pub fn key(&self) -> (&str, &str, &str, &str, &str) {
        (&self.kind, &self.provider, &self.window, &self.pool, &self.period)
    }
}

const POOLS: [(&str, &str); 4] = [("anthropic", ""), ("openai", ""), ("google", "gemini"), ("google", "3p")];
const WINDOWS: [&str; 2] = ["five_hour", "seven_day"];
/// Claude's Fable week, offered as one limit of its own.
const FABLE: &str = "seven_day_fable";
const PERIODS: [&str; 3] = ["today", "days7", "month1"];

/// Every item the text next to the icon can show.
pub fn tray_catalog() -> Vec<TrayItem> {
    let mut out = Vec::new();
    for kind in ["limit", "forecast"] {
        for (provider, pool) in POOLS {
            for window in WINDOWS {
                out.push(TrayItem { kind: kind.into(), provider: provider.into(), window: window.into(), pool: pool.into(), ..TrayItem::default() });
            }
        }
    }
    out.push(TrayItem { kind: "limit".into(), provider: "anthropic".into(), window: FABLE.into(), ..TrayItem::default() });
    for provider in ["", "opencode"] {
        for kind in ["tokens", "cost", "sessions", "cache"] {
            for period in PERIODS {
                out.push(TrayItem { kind: kind.into(), provider: provider.into(), period: period.into(), ..TrayItem::default() });
            }
        }
    }
    out.push(TrayItem { kind: "scan".into(), ..TrayItem::default() });
    out
}

pub const MAX_TRAY_ITEMS: usize = 12;

impl Default for TraySettings {
    fn default() -> Self {
        let limit = |provider: &str, window: &str| TrayItem { kind: "limit".into(), provider: provider.into(), window: window.into(), ..TrayItem::default() };
        TraySettings {
            show_percent: true,
            mark: "number".into(),
            tool_color: false,
            limit: "auto".into(),
            title: false,
            items: vec![limit("anthropic", "five_hour"), limit("anthropic", "seven_day"), limit("openai", "five_hour"), limit("openai", "seven_day")],
            label: "short".into(),
            value: "app".into(),
            reset: "none".into(),
            style: "percent".into(),
            separator: " · ".into(),
            prefix: String::new(),
            suffix: String::new(),
            warn_mark: true,
            hide_icon: false,
            extra: Default::default(),
        }
    }
}

/// One line of plain text, at most `max` characters.
fn short_text(v: &mut String, max: usize) {
    *v = v.chars().filter(|c| !c.is_control()).take(max).collect();
}

/// Keeps the known entries of `list` once each, in order, at most `max`.
fn known_once<T>(list: &mut Vec<T>, max: usize, known: impl Fn(&T) -> bool, same: impl Fn(&T, &T) -> bool) {
    let mut kept: Vec<T> = Vec::new();
    for x in list.drain(..) {
        if kept.len() < max && known(&x) && !kept.iter().any(|k| same(k, &x)) {
            kept.push(x);
        }
    }
    *list = kept;
}

impl TraySettings {
    pub fn normalize(&mut self) {
        let catalog = tray_catalog();
        for i in &mut self.items {
            keep_account(&mut i.account, &i.provider, matches!(i.kind.as_str(), "limit" | "forecast"));
        }
        known_once(&mut self.items, MAX_TRAY_ITEMS, |i| catalog.iter().any(|k| k.key() == i.key()), |a, b| a == b);
        let pick = |v: &mut String, allowed: &[&str], fallback: &str| {
            if !allowed.contains(&v.as_str()) {
                *v = fallback.into();
            }
        };
        pick(&mut self.mark, &["number", "dial", "tool", "anthropic", "openai", "google", "opencode"], "number");
        pick(&mut self.label, &["name", "short", "none"], "short");
        pick(&mut self.value, &["app", "used", "remaining"], "app");
        pick(&mut self.reset, &["none", "countdown", "time"], "none");
        pick(&mut self.style, &["percent", "bar", "bar_percent", "dot"], "percent");
        short_text(&mut self.separator, 6);
        if self.separator.is_empty() {
            self.separator = " · ".into();
        }
        short_text(&mut self.prefix, 12);
        short_text(&mut self.suffix, 12);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotifySettings {
    pub enabled: bool,
    /// Before a limit fills: "warn" (at `widget.warn_at`), "high" (at `widget.high_at`) or "off".
    pub early: String,
    pub full: bool,
    /// After a full limit starts again.
    pub reset: bool,
    pub five_hour: bool,
    pub seven_day: bool,
    /// At 80 % of `Settings::monthly_budget_usd` and past it.
    pub budget: bool,
    /// When a signed-out CLI leaves a provider's limits unread.
    pub sign_in: bool,
    /// A full limit's notification names the account with the most room.
    pub route: bool,
    /// Shortly before Claude Code's prompt cache runs out. Off at first: a five-minute cache
    /// would tell every short pause.
    pub cache: bool,
    /// When a conversation the limit stopped is continued after the limit started again.
    pub resume: bool,
    /// When the limit stopped a conversation that wrote its handoff note.
    pub handoff: bool,
    /// Shortly before a weekly limit resets with much of it unused.
    pub unused: bool,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for NotifySettings {
    fn default() -> Self {
        NotifySettings { enabled: true, early: "warn".into(), full: true, reset: true, five_hour: true, seven_day: true, budget: true, sign_in: true, route: true, cache: false, resume: true, handoff: true, unused: true, extra: Default::default() }
    }
}

/// The panel of tiles the tray icon opens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PanelSettings {
    pub modules: Vec<PanelModule>,
    /// "app" (the app's used/remaining choice), "used" or "remaining".
    pub value: String,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `kind`: "limit" (one window), "provider" (both windows of a pool), "usage" (a period, of every
/// tool or with `provider` "opencode" of OpenCode alone),
/// "forecast", "caches" (the followed prompt caches), "scan" or "action" (`action`: "open", "widget",
/// "rescan", "settings").
/// `size`: "s" 1×1, "w" 2×1, "m" 2×2, "l" 4×1 or "t" 4×3 cells. `style`: "ring" or "bar" for limits.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PanelModule {
    pub kind: String,
    pub provider: String,
    pub pool: String,
    pub window: String,
    pub period: String,
    pub action: String,
    pub size: String,
    pub style: String,
    /// A Codex or Claude limit of this account (its digest); empty for the account in use.
    pub account: String,
}

impl PanelModule {
    /// Its place in the catalog, which lists the account in use only.
    fn key(&self) -> (&str, &str, &str, &str, &str, &str) {
        (&self.kind, &self.provider, &self.pool, &self.window, &self.period, &self.action)
    }

    /// The sizes a kind can take, the first one being its default.
    pub fn sizes(kind: &str) -> &'static [&'static str] {
        match kind {
            "limit" => &["w", "s", "m"],
            "provider" => &["m", "w", "l"],
            "usage" => &["w", "s", "m"],
            "forecast" => &["w", "l"],
            "caches" => &["t", "l"],
            "scan" => &["w"],
            "action" => &["s", "w"],
            _ => &[],
        }
    }
}

pub const MAX_PANEL_MODULES: usize = 16;

/// Every module the panel offers, at its default size.
pub fn panel_catalog() -> Vec<PanelModule> {
    let m = |kind: &str| PanelModule { kind: kind.into(), size: PanelModule::sizes(kind)[0].into(), ..PanelModule::default() };
    let mut out = Vec::new();
    for (provider, pool) in POOLS {
        out.push(PanelModule { provider: provider.into(), pool: pool.into(), style: "ring".into(), ..m("provider") });
    }
    for (provider, pool) in POOLS {
        for window in WINDOWS {
            out.push(PanelModule { provider: provider.into(), pool: pool.into(), window: window.into(), style: "ring".into(), ..m("limit") });
        }
    }
    out.push(PanelModule { provider: "anthropic".into(), window: FABLE.into(), style: "ring".into(), ..m("limit") });
    for (provider, pool) in POOLS {
        for window in WINDOWS {
            out.push(PanelModule { provider: provider.into(), pool: pool.into(), window: window.into(), ..m("forecast") });
        }
    }
    for provider in ["", "opencode"] {
        for period in PERIODS {
            out.push(PanelModule { provider: provider.into(), period: period.into(), ..m("usage") });
        }
    }
    out.push(m("caches"));
    out.push(m("scan"));
    for action in ["open", "widget", "rescan", "settings"] {
        out.push(PanelModule { action: action.into(), ..m("action") });
    }
    out
}

impl Default for PanelSettings {
    fn default() -> Self {
        let find = |f: &dyn Fn(&PanelModule) -> bool| panel_catalog().into_iter().find(|x| f(x)).expect("in the catalog");
        PanelSettings {
            value: "app".into(),
            modules: vec![
                find(&|x| x.kind == "provider" && x.provider == "anthropic"),
                find(&|x| x.kind == "provider" && x.provider == "openai"),
                find(&|x| x.kind == "usage" && x.period == "today"),
                find(&|x| x.kind == "forecast" && x.provider == "anthropic" && x.window == "five_hour"),
                find(&|x| x.action == "open"),
                find(&|x| x.action == "widget"),
                find(&|x| x.action == "rescan"),
                find(&|x| x.action == "settings"),
            ],
            extra: Default::default(),
        }
    }
}

impl PanelSettings {
    pub fn normalize(&mut self) {
        if !["app", "used", "remaining"].contains(&self.value.as_str()) {
            self.value = "app".into();
        }
        let catalog = panel_catalog();
        for m in &mut self.modules {
            keep_account(&mut m.account, &m.provider, matches!(m.kind.as_str(), "limit" | "provider" | "forecast"));
        }
        known_once(&mut self.modules, MAX_PANEL_MODULES, |m| catalog.iter().any(|k| k.key() == m.key()), |a, b| a.key() == b.key() && a.account == b.account);
        for m in &mut self.modules {
            let sizes = PanelModule::sizes(&m.kind);
            if !sizes.contains(&m.size.as_str()) {
                m.size = sizes[0].into();
            }
            let styled = matches!(m.kind.as_str(), "limit" | "provider");
            if !styled {
                m.style.clear();
            } else if m.style != "bar" {
                m.style = "ring".into();
            }
        }
    }
}

/// Limit reads default on (they change no files); methods that edit Claude Code's settings
/// file stay off until the user turns them on.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    pub codex_poll: bool,
    pub codex_poll_minutes: u64,
    /// Empty = auto-detect.
    pub codex_path: String,
    pub statusline: bool,
    pub otel: bool,
    pub otel_port: u16,
    /// Reads plan limits through Claude Code's `get_usage` request.
    pub claude_poll: bool,
    pub claude_poll_minutes: u64,
    /// Empty = auto-detect.
    pub claude_path: String,
    /// Reads Antigravity's limits through the `agy` CLI's `/usage` command.
    pub antigravity_poll: bool,
    pub antigravity_poll_minutes: u64,
    /// Empty = auto-detect.
    pub antigravity_path: String,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        CaptureSettings {
            codex_poll: true,
            codex_poll_minutes: 5,
            codex_path: String::new(),
            statusline: false,
            otel: false,
            otel_port: tracker_core::capture::otlp::DEFAULT_PORT,
            claude_poll: true,
            claude_poll_minutes: 5,
            claude_path: String::new(),
            antigravity_poll: true,
            antigravity_poll_minutes: 5,
            antigravity_path: String::new(),
            extra: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub onboarded: bool,
    /// "system" | "tr" | "en"
    pub language: String,
    /// "system" | "light" | "dark"
    pub theme: String,
    /// "app" (the app's own blue) or "system" (the system's accent color, where it has one).
    pub accent: String,
    #[serde(deserialize_with = "known")]
    pub enabled_sources: Vec<SourceId>,
    /// Sources this install has offered; one added by a later version starts enabled. Kept as
    /// ids, those of a newer version too, so a source switched off there stays off after going
    /// back to this version and on again.
    #[serde(default = "sources_before_antigravity", deserialize_with = "known")]
    pub known_sources: Vec<String>,
    /// Sources of a newer version that were switched on there, which this one cannot name in
    /// `enabled_sources`: they are on again once a version that knows them reads the settings.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "known")]
    pub enabled_later: Vec<String>,
    pub extra_paths: ExtraPaths,
    /// Provider ("anthropic" / "openai") → plan id from plans.json.
    pub plans: std::collections::BTreeMap<String, String>,
    #[serde(deserialize_with = "known")]
    pub thresholds: Vec<Threshold>,
    pub hide_project_names: bool,
    /// Display currency; costs are always computed in USD.
    pub currency: String,
    /// Manual USD → `currency` rate (no network lookup).
    pub fx_rate: f64,
    /// A limit on every tool's API-equivalent cost per calendar month; 0 is off.
    pub monthly_budget_usd: f64,
    /// Optional per-project monthly API-equivalent budgets in USD, keyed by project id string.
    #[serde(default)]
    pub project_budgets: std::collections::BTreeMap<String, f64>,
    pub widget: WidgetSettings,
    pub capture: CaptureSettings,
    pub autostart: bool,
    /// macOS: the app in the Dock and ⌘Tab while the main window is open; off keeps it out of both.
    pub show_in_dock: bool,
    /// Opt-in network use: fetch a newer pricing/plan file.
    pub allow_config_updates: bool,
    /// "tokens" | "cost"
    pub primary_metric: String,
    /// A model that becomes unpriced again later warns again.
    pub dismissed_unpriced: Vec<String>,
    /// How limit percentages read: "used" (Claude's convention) or "remaining" (Codex's).
    pub limit_display: String,
    /// System notifications about the limits in use.
    pub notify: NotifySettings,
    /// Monthly USD price per provider, when it differs from the list price or the plan has none.
    pub plan_prices: std::collections::BTreeMap<String, f64>,
    pub weekly_report_auto: bool,
    /// Empty = Documents\AI Usage Tracker.
    pub weekly_report_dir: String,
    pub tray: TraySettings,
    pub panel: PanelSettings,
    /// Only the version file is downloaded; nothing is sent. No effect until the build names a
    /// release location.
    pub update_check: bool,
    /// Follows the price list on the repository's main branch between releases; only that file is
    /// downloaded and nothing is sent.
    pub price_updates: bool,
    /// Suggests another Claude or Codex account when the one in use is full or has clearly less
    /// room; `router_page` and `notify.route` pick where.
    pub account_router: bool,
    /// The suggestion on the Limits page.
    pub router_page: bool,
    /// How long Claude Code's prompt cache has left after the last request; `cache_widget`,
    /// `cache_menubar`, `cache_statusline` and `notify.cache` pick where.
    pub cache_timer: bool,
    /// The time left in the widget.
    pub cache_widget: bool,
    /// The same in minutes, next to the tray icon and in its tooltip.
    pub cache_menubar: bool,
    /// The time the conversation's cache runs out, at the end of its own Claude Code status line;
    /// shown through the status-line bridge, so off by default like the bridge.
    pub cache_statusline: bool,
    /// The conversation's cost so far at the end of Claude Code's status line (needs the bridge).
    pub statusline_cost: bool,
    /// "all" or "picked": whose caches are followed.
    pub cache_projects: String,
    /// The projects followed while `cache_projects` is "picked", by path.
    pub cache_picked: Vec<String>,
    /// Refreshes a waiting conversation's cache by itself shortly before it runs out.
    pub cache_auto: bool,
    /// How many minutes before an hour's cache runs out: 1, 2 or 5 (a 5-minute cache: in its last minute).
    pub cache_lead: u32,
    /// Continues a Claude Code conversation the usage limit stopped, once the limit starts again;
    /// needs the limit hook in Claude Code's settings, so off by default.
    pub limit_resume: bool,
    /// Asks a Claude Code conversation near its usage limit to write a handoff note; needs the
    /// handoff hook and its write rule in Claude Code's settings, so off by default.
    pub limit_handoff: bool,
    /// The same for Codex; needs our hook in Codex's `hooks.json`, so off by default.
    pub codex_handoff: bool,
    /// Provider → `#rrggbb` for its limit bars and mark; a missing one uses the accent color.
    pub provider_colors: std::collections::BTreeMap<String, String>,
    /// Marks take the tool's color too; off keeps them in the text color.
    pub tint_icons: bool,
    /// Each tool's mark next to its name in the app; the widget has its own switch.
    pub show_icons: bool,
    /// Codex or Claude account digest → the name the user gave it; an unnamed account is numbered.
    pub account_names: std::collections::BTreeMap<String, String>,
    /// Account digest → the plan chosen for it, while its provider has several accounts. An account
    /// without one takes the plan its readings name, else the provider's (`plans`).
    pub account_plans: std::collections::BTreeMap<String, String>,
    /// `digest:plan` → monthly USD price of that account on that plan, when it differs from the list
    /// price or the plan has none; a price set for one plan never carries over to another.
    pub account_prices: std::collections::BTreeMap<String, f64>,
    /// Provider, or account digest while its provider has several → the day of the month the plan
    /// renews; with one, plan value counts from the last renewal instead of the last 30 days.
    pub renewal_days: std::collections::BTreeMap<String, u8>,
    pub cards: CardSettings,
    pub window_opener: OpenerSettings,
    /// Days the user marked a change on, the latest first.
    pub markers: Vec<Marker>,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Opens Claude's five-hour window at a set time of day, so its reset falls where the user wants it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OpenerSettings {
    /// Off by default: every run spends one small request of the plan.
    pub enabled: bool,
    /// The time of day, in minutes after local midnight.
    pub minute: u16,
    /// The weekdays it runs on: 1 is Monday, 7 Sunday.
    pub days: Vec<u8>,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for OpenerSettings {
    fn default() -> Self {
        OpenerSettings { enabled: false, minute: 6 * 60, days: (1..=7).collect(), extra: Default::default() }
    }
}

impl OpenerSettings {
    pub fn normalize(&mut self) {
        if self.minute >= 24 * 60 {
            self.minute = 6 * 60;
        }
        self.days.retain(|d| (1..=7).contains(d));
        self.days.sort();
        self.days.dedup();
        if self.days.is_empty() {
            self.days = (1..=7).collect();
        }
    }
}

/// A day the user changed something on (a new MCP server, a shorter memory file): the use before
/// it is compared with the use after.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Marker {
    pub id: String,
    /// The start of the local day the change was made on.
    pub at_ms: i64,
    /// The user's own words for the change.
    pub label: String,
    /// The project the comparison is narrowed to; `None` for all.
    pub project_id: Option<i64>,
    /// That project's folder when the marker was set: an id is given again once its project is
    /// gone, and the folder tells that it now names another.
    pub project_path: Option<String>,
    /// The tool it is narrowed to, as [`tracker_core::model::Tool`] is written; `None` for all.
    pub tool: Option<String>,
    /// How many days on each side are compared: 3, 7, 14 or 30.
    pub days: u32,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub const MAX_MARKERS: usize = 50;
const MAX_MARKER_LABEL: usize = 80;

fn normalize_markers(markers: &mut Vec<Marker>) {
    for m in markers.iter_mut() {
        m.label = m.label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_MARKER_LABEL).collect();
        if ![3, 7, 14, 30].contains(&m.days) {
            m.days = 7;
        }
        m.tool = m.tool.take().filter(|t| tracker_core::model::Tool::parse(t).is_some());
    }
    markers.retain(|m| !m.id.is_empty() && !m.label.is_empty() && m.at_ms > 0);
    // the latest first; one id names one marker
    markers.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.id.cmp(&b.id)));
    let mut seen = std::collections::HashSet::new();
    markers.retain(|m| seen.insert(m.id.clone()));
    markers.truncate(MAX_MARKERS);
}

/// How the Summary cards page draws a card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CardSettings {
    /// "navy", "light", "sunset" or "aurora".
    pub theme: String,
    /// `#rrggbb`, or "theme" for the theme's own color.
    pub accent: String,
    /// "story", "square", "landscape" or "wallpaper".
    pub format: String,
    /// What the cards leave out: "cost", "plan", "change", "tools", "models", "badges", "arc".
    pub hide: Vec<String>,
    /// Fields this version does not know (a newer one wrote them), kept so saving does not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for CardSettings {
    fn default() -> Self {
        CardSettings { theme: "navy".into(), accent: "theme".into(), format: "story".into(), hide: Vec::new(), extra: Default::default() }
    }
}

impl CardSettings {
    pub fn normalize(&mut self) {
        if !["navy", "light", "sunset", "aurora"].contains(&self.theme.as_str()) {
            self.theme = "navy".into();
        }
        if self.accent != "theme" && !is_hex_color(&self.accent) {
            self.accent = "theme".into();
        }
        if !["story", "square", "landscape", "wallpaper"].contains(&self.format.as_str()) {
            self.format = "story".into();
        }
        let mut seen = Vec::new();
        self.hide.retain(|h| ["cost", "plan", "change", "tools", "models", "badges", "arc"].contains(&h.as_str()) && !seen.contains(h) && {
            seen.push(h.clone());
            true
        });
    }
}

/// Long enough for "Work (team)", short enough for a limit card's header.
const MAX_ACCOUNT_NAME: usize = 32;
const MAX_CACHE_PROJECTS: usize = 500;

impl Default for Settings {
    fn default() -> Self {
        Settings {
            onboarded: false,
            language: "system".into(),
            theme: "system".into(),
            accent: "app".into(),
            enabled_sources: SourceId::ALL.into_iter().filter(|s| s.supported()).collect(),
            known_sources: SourceId::ALL.map(|s| s.as_str().to_owned()).to_vec(),
            enabled_later: Vec::new(),
            extra_paths: ExtraPaths::default(),
            plans: Default::default(),
            thresholds: Vec::new(),
            hide_project_names: false,
            currency: "USD".into(),
            fx_rate: 1.0,
            monthly_budget_usd: 0.0,
            project_budgets: Default::default(),
            widget: WidgetSettings::default(),
            capture: CaptureSettings::default(),
            autostart: false,
            show_in_dock: true,
            notify: NotifySettings::default(),
            allow_config_updates: false,
            primary_metric: "tokens".into(),
            dismissed_unpriced: Vec::new(),
            limit_display: "used".into(),
            plan_prices: Default::default(),
            weekly_report_auto: false,
            weekly_report_dir: String::new(),
            tray: TraySettings::default(),
            panel: PanelSettings::default(),
            update_check: true,
            price_updates: true,
            account_router: true,
            router_page: true,
            cache_timer: true,
            cache_widget: true,
            cache_menubar: true,
            cache_statusline: false,
            statusline_cost: false,
            cache_projects: "all".into(),
            cache_picked: Vec::new(),
            cache_auto: false,
            cache_lead: 2,
            limit_resume: false,
            limit_handoff: false,
            codex_handoff: false,
            provider_colors: Default::default(),
            tint_icons: false,
            show_icons: true,
            account_names: Default::default(),
            account_plans: Default::default(),
            account_prices: Default::default(),
            renewal_days: Default::default(),
            cards: CardSettings::default(),
            window_opener: OpenerSettings::default(),
            markers: Vec::new(),
            extra: Default::default(),
        }
    }
}

/// `#rrggbb` only.
fn is_hex_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Entries this version does not know (a source or provider from a newer version, after a
/// downgrade) are dropped; otherwise one of them would make every setting fall back to its default.
fn known<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(Vec::<serde_json::Value>::deserialize(d)?.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// Objects are compared key by key; anything else changed is taken whole.
fn apply_changes(cur: &mut serde_json::Value, base: &serde_json::Value, next: &serde_json::Value) {
    use serde_json::Value;
    match (cur, base, next) {
        (Value::Object(c), Value::Object(b), Value::Object(n)) => {
            for (k, nv) in n {
                match (b.get(k), c.get_mut(k)) {
                    (Some(bv), _) if bv == nv => {}
                    (Some(bv), Some(cv)) => apply_changes(cv, bv, nv),
                    _ => {
                        c.insert(k.clone(), nv.clone());
                    }
                }
            }
            for k in b.keys().filter(|k| !n.contains_key(*k)) {
                c.remove(k);
            }
        }
        (c, _, n) => *c = n.clone(),
    }
}

/// What still reads of settings another version wrote: a field whose type no longer fits (after
/// going back to an older version) takes its default, and every other field is kept.
fn readable_part(stored: &serde_json::Value) -> Settings {
    let mut kept = serde_json::Value::Object(Default::default());
    keep_readable(&mut kept, &[], stored);
    Settings::deserialize(&kept).unwrap_or_default()
}

/// Adds the fields of `stored` at `at` one by one, each only while the settings still read with
/// it; an object that does not read whole is tried field by field.
fn keep_readable(kept: &mut serde_json::Value, at: &[&str], stored: &serde_json::Value) {
    let serde_json::Value::Object(fields) = stored else { return };
    for (k, v) in fields {
        let path: Vec<&str> = at.iter().copied().chain([k.as_str()]).collect();
        if !put_if_readable(kept, &path, v.clone()) && v.is_object() && put_if_readable(kept, &path, serde_json::Value::Object(Default::default())) {
            keep_readable(kept, &path, v);
        }
    }
}

fn put_if_readable(kept: &mut serde_json::Value, path: &[&str], value: serde_json::Value) -> bool {
    let Some((last, parents)) = path.split_last() else { return false };
    let mut trial = kept.clone();
    let Some(parent) = parents.iter().try_fold(&mut trial, |v, k| v.get_mut(*k)).and_then(serde_json::Value::as_object_mut) else { return false };
    parent.insert((*last).to_owned(), value);
    if Settings::deserialize(&trial).is_err() {
        return false;
    }
    *kept = trial;
    true
}

fn source_id(id: &str) -> Option<SourceId> {
    serde_json::from_value(serde_json::Value::String(id.to_owned())).ok()
}

fn sources_before_antigravity() -> Vec<String> {
    [SourceId::ClaudeCode, SourceId::Cowork, SourceId::ClaudeDesktop, SourceId::Codex, SourceId::ChatgptDesktop].map(|s| s.as_str().to_owned()).to_vec()
}

impl Settings {
    pub fn load(store: &Store) -> Settings {
        let Ok(Some(text)) = store.setting(KEY) else { return Settings::default() };
        let mut s = match serde_json::from_str::<Settings>(&text) {
            Ok(s) => s,
            Err(e) => match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(stored) => {
                    log::warn!("some settings unreadable, using their defaults: {e}");
                    readable_part(&stored)
                }
                Err(_) => {
                    log::warn!("settings unreadable, using defaults: {e}");
                    return Settings::default();
                }
            },
        };
        // a file an older version saved gets this version's rules before its first save
        s.normalize();
        s.keep_later_sources(&text);
        s.adopt_new_sources();
        s
    }

    /// The ids in the stored `enabled_sources` this version does not know.
    fn keep_later_sources(&mut self, text: &str) {
        let Ok(stored) = serde_json::from_str::<serde_json::Value>(text) else { return };
        for id in stored.get("enabled_sources").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_str) {
            if source_id(id).is_none() && !self.enabled_later.iter().any(|x| x == id) {
                self.enabled_later.push(id.to_owned());
            }
        }
    }

    /// A source the user switched off stays off; one they were never offered is switched on.
    fn adopt_new_sources(&mut self) {
        // on in a newer version and known to this one now
        let mut later = std::mem::take(&mut self.enabled_later);
        later.retain(|k| match source_id(k) {
            Some(id) => {
                if id.supported() && !self.enabled_sources.contains(&id) {
                    self.enabled_sources.push(id);
                }
                false
            }
            None => true,
        });
        self.enabled_later = later;
        // an id an older version saved under another name (`open_code`) is the same source
        let known: Vec<SourceId> = self.known_sources.iter().filter_map(|k| source_id(k)).collect();
        for id in SourceId::ALL {
            if !known.contains(&id) {
                if id.supported() && !self.enabled_sources.contains(&id) {
                    self.enabled_sources.push(id);
                }
                self.known_sources.push(id.as_str().to_owned());
            }
        }
    }

    pub fn normalize(&mut self) {
        self.widget.normalize();
        self.tray.normalize();
        self.panel.normalize();
        self.cards.normalize();
        self.window_opener.normalize();
        normalize_markers(&mut self.markers);
        if self.accent != "system" {
            self.accent = "app".into();
        }
        if !(self.monthly_budget_usd.is_finite() && self.monthly_budget_usd > 0.0) {
            self.monthly_budget_usd = 0.0;
        }
        self.project_budgets.retain(|id, usd| id.parse::<i64>().is_ok_and(|n| n > 0) && usd.is_finite() && *usd > 0.0);
        if self.project_budgets.len() > MAX_CACHE_PROJECTS {
            let keep: Vec<String> = self.project_budgets.keys().take(MAX_CACHE_PROJECTS).cloned().collect();
            self.project_budgets.retain(|k, _| keep.contains(k));
        }
        if !["warn", "high", "off"].contains(&self.notify.early.as_str()) {
            self.notify.early = "warn".into();
        }
        if !(self.fx_rate.is_finite() && self.fx_rate > 0.0) {
            self.fx_rate = 1.0;
        }
        // the value is placed into CSS, so only a plain hex color is kept
        self.provider_colors.retain(|p, c| ["anthropic", "openai", "google"].contains(&p.as_str()) && is_hex_color(c));
        self.account_names.retain(|id, _| is_digest(id));
        for name in self.account_names.values_mut() {
            *name = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_ACCOUNT_NAME).collect();
        }
        self.account_names.retain(|_, n| !n.is_empty());
        self.account_plans.retain(|id, plan| is_digest(id) && !plan.is_empty());
        self.account_prices.retain(|key, usd| key.split_once(':').is_some_and(|(id, plan)| is_digest(id) && !plan.is_empty()) && usd.is_finite() && *usd > 0.0);
        self.renewal_days.retain(|key, day| (is_digest(key) || tracker_core::model::Provider::parse(key).is_some()) && (1..=31).contains(day));
        if self.cache_projects != "picked" {
            self.cache_projects = "all".into();
        }
        self.cache_picked.retain(|p| !p.is_empty());
        self.cache_picked.sort();
        self.cache_picked.dedup();
        self.cache_picked.truncate(MAX_CACHE_PROJECTS);
        if ![1, 2, 5].contains(&self.cache_lead) {
            self.cache_lead = 2;
        }
    }

    /// The fields a page changed (`base` → `next`) applied to the current settings, so a change
    /// the tray or a shortcut saved meanwhile is kept.
    pub fn with_changes(&self, base: &Settings, next: &Settings) -> Settings {
        let (Ok(mut cur), Ok(base), Ok(next_v)) = (serde_json::to_value(self), serde_json::to_value(base), serde_json::to_value(next)) else { return next.clone() };
        apply_changes(&mut cur, &base, &next_v);
        serde_json::from_value(cur).unwrap_or_else(|_| next.clone())
    }

    /// Normalizes in place first, so what callers keep and publish is exactly what was stored.
    pub fn save(&mut self, store: &Store) -> Result<(), String> {
        self.normalize();
        store.set_setting(KEY, &serde_json::to_string(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    /// The same, inside a transaction the caller runs on `store`.
    pub fn save_raw(&mut self, store: &Store) -> tracker_core::rusqlite::Result<()> {
        self.normalize();
        let json = serde_json::to_string(self).map_err(|e| tracker_core::rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        store.set_setting(KEY, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_kept_tidy_the_latest_first() {
        let m = |id: &str, at_ms: i64, label: &str, days: u32, tool: Option<&str>| Marker { id: id.into(), at_ms, label: label.into(), days, tool: tool.map(Into::into), ..Default::default() };
        let mut s = Settings {
            markers: vec![
                m("a", 100, "  new   MCP\tserver ", 7, Some("claude_code")),
                m("b", 300, &"x".repeat(200), 5, Some("no_such_tool")),
                m("a", 200, "the same id again", 30, None),
                m("", 400, "no id", 7, None),
                m("c", 500, "   ", 7, None),
                m("d", 0, "no day", 7, None),
            ],
            ..Default::default()
        };
        s.normalize();
        let kept: Vec<(&str, i64, &str, u32, Option<&str>)> = s.markers.iter().map(|m| (m.id.as_str(), m.at_ms, m.label.as_str(), m.days, m.tool.as_deref())).collect();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].0, "b");
        assert_eq!((kept[0].2.len(), kept[0].3, kept[0].4), (MAX_MARKER_LABEL, 7, None), "a long label is cut, an unknown number of days and tool are dropped");
        assert_eq!(kept[1], ("a", 200, "the same id again", 30, None), "one id names one marker: the later one");
        s.markers = (0..MAX_MARKERS as i64 + 5).map(|i| m(&format!("m{i}"), i + 1, "x", 7, None)).collect();
        s.normalize();
        assert_eq!((s.markers.len(), s.markers[0].at_ms), (MAX_MARKERS, MAX_MARKERS as i64 + 5));
        // a marker written by a newer version keeps what this one does not know
        let newer: Marker = serde_json::from_str(r#"{"id":"n","at_ms":5,"label":"l","days":7,"note":"later"}"#).unwrap();
        assert_eq!(serde_json::to_value(&newer).unwrap()["note"], "later");
    }

    #[test]
    fn followed_projects_are_kept_tidy() {
        let mut s = Settings { cache_projects: "some".into(), cache_picked: vec!["/b".into(), String::new(), "/a".into(), "/b".into()], cache_lead: 3, ..Default::default() };
        s.normalize();
        assert_eq!((s.cache_projects.as_str(), s.cache_lead), ("all", 2));
        assert_eq!(s.cache_picked, ["/a", "/b"]);
    }

    #[test]
    fn a_page_save_keeps_what_the_tray_changed_meanwhile() {
        let base = Settings::default();
        let mut page = base.clone();
        page.fx_rate = 2.0;
        page.provider_colors.insert("openai".into(), "#10a37f".into());
        let mut now = base.clone();
        now.widget.visible = !base.widget.visible;
        now.widget.opacity = 0.5;
        now.provider_colors.insert("google".into(), "#4285f4".into());
        let merged = now.with_changes(&base, &page);
        assert_eq!((merged.fx_rate, merged.widget.visible, merged.widget.opacity), (2.0, now.widget.visible, 0.5));
        assert_eq!(merged.provider_colors.len(), 2);

        // a color the page removed goes, the others stay
        let mut removed = merged.clone();
        removed.provider_colors.remove("openai");
        assert_eq!(merged.with_changes(&merged, &removed).provider_colors.keys().collect::<Vec<_>>(), ["google"]);
    }

    #[test]
    fn limit_reads_are_on_and_file_editing_methods_off_by_default() {
        let c = Settings::default().capture;
        assert!(c.claude_poll && c.codex_poll && c.antigravity_poll);
        assert!(!c.statusline && !c.otel);
    }

    #[test]
    fn settings_saved_by_an_older_version_get_the_new_defaults() {
        // written before the Claude limit read existed
        let s: Settings = serde_json::from_str(r#"{"onboarded":true,"capture":{"codex_poll":false}}"#).unwrap();
        assert!(s.capture.claude_poll && s.capture.antigravity_poll);
        assert!(!s.capture.codex_poll, "an explicit choice is kept");
        assert_eq!(s.limit_display, "used");
        assert!(s.tray.show_percent && s.update_check && s.price_updates && s.show_in_dock && s.notify.enabled);
        assert_eq!(s.accent, "app");
        assert_eq!(s.widget.hotkey, DEFAULT_HOTKEY);
    }

    #[test]
    fn card_choices_from_elsewhere_fall_back_to_the_defaults() {
        let mut s: Settings = serde_json::from_str(r##"{"cards":{"theme":"neon","accent":"red","format":"a4","hide":["cost","cost","projects","badges"]}}"##).unwrap();
        s.normalize();
        assert_eq!(s.cards, CardSettings { hide: vec!["cost".into(), "badges".into()], ..CardSettings::default() });
        let mut kept = CardSettings { theme: "aurora".into(), accent: "#ff8a4c".into(), format: "wallpaper".into(), ..CardSettings::default() };
        kept.normalize();
        assert_eq!((kept.theme.as_str(), kept.accent.as_str(), kept.format.as_str()), ("aurora", "#ff8a4c", "wallpaper"));
    }

    #[test]
    fn account_plans_and_prices_are_only_kept_for_account_digests() {
        let mut s: Settings = serde_json::from_str(
            r#"{"account_plans":{"3f9c1a7e52b0d846":"max5x","b71e04c9a3d25f18":"","not-a-digest":"pro"},"account_prices":{"3f9c1a7e52b0d846:max5x":120,"3f9c1a7e52b0d846":90,"b71e04c9a3d25f18:pro":0,"0123456789abcdef:pro":-5,"0123456789abcdef:":15}}"#,
        )
        .unwrap();
        s.normalize();
        assert_eq!(s.account_plans.into_iter().collect::<Vec<_>>(), [("3f9c1a7e52b0d846".to_owned(), "max5x".to_owned())]);
        assert_eq!(s.account_prices.into_iter().collect::<Vec<_>>(), [("3f9c1a7e52b0d846:max5x".to_owned(), 120.0)]);
    }

    #[test]
    fn renewal_days_are_days_of_a_month_for_a_provider_or_an_account() {
        let mut s: Settings = serde_json::from_str(r#"{"renewal_days":{"anthropic":14,"openai":0,"google":32,"3f9c1a7e52b0d846":31,"someone":5}}"#).unwrap();
        s.normalize();
        assert_eq!(s.renewal_days.into_iter().collect::<Vec<_>>(), [("3f9c1a7e52b0d846".to_owned(), 31), ("anthropic".to_owned(), 14)]);
    }

    #[test]
    fn account_names_are_tidied_and_only_kept_for_account_digests() {
        let mut s: Settings = serde_json::from_str(
            r#"{"account_names":{"3f9c1a7e52b0d846":"  İş   hesabı ","b71e04c9a3d25f18":"   ","not-a-digest":"x","0123456789abcdef":"a very long name that goes on and on and on"}}"#,
        )
        .unwrap();
        s.normalize();
        assert_eq!(s.account_names.get("3f9c1a7e52b0d846").map(String::as_str), Some("İş hesabı"));
        assert_eq!(s.account_names.get("0123456789abcdef").map(|n| n.chars().count()), Some(MAX_ACCOUNT_NAME));
        assert_eq!(s.account_names.len(), 2);
    }

    #[test]
    fn another_account_is_kept_only_on_codex_and_claude_limits() {
        let mut s: Settings = serde_json::from_str(
            r#"{
                "widget": {"codex_accounts": ["3f9c1a7e52b0d846", "x", "3f9c1a7e52b0d846", "b71e04c9a3d25f18"]},
                "tray": {"items": [
                    {"kind": "limit", "provider": "openai", "window": "five_hour"},
                    {"kind": "limit", "provider": "openai", "window": "five_hour", "account": "3f9c1a7e52b0d846"},
                    {"kind": "forecast", "provider": "openai", "window": "seven_day", "account": "not-a-digest"},
                    {"kind": "limit", "provider": "anthropic", "window": "five_hour", "account": "3f9c1a7e52b0d846"},
                    {"kind": "tokens", "period": "today", "account": "3f9c1a7e52b0d846"}
                ]},
                "panel": {"modules": [
                    {"kind": "provider", "provider": "openai", "account": "3f9c1a7e52b0d846", "size": "m"},
                    {"kind": "provider", "provider": "openai", "account": "3f9c1a7e52b0d846", "size": "w"},
                    {"kind": "usage", "period": "today", "account": "3f9c1a7e52b0d846"}
                ]}
            }"#,
        )
        .unwrap();
        s.normalize();
        assert_eq!(s.widget.accounts, ["3f9c1a7e52b0d846", "b71e04c9a3d25f18"], "the 0.8 pre-release name is read too");
        let accounts: Vec<&str> = s.tray.items.iter().map(|i| i.account.as_str()).collect();
        assert_eq!(accounts, ["", "3f9c1a7e52b0d846", "", "3f9c1a7e52b0d846", ""]);
        let modules: Vec<(&str, &str)> = s.panel.modules.iter().map(|m| (m.kind.as_str(), m.account.as_str())).collect();
        assert_eq!(modules, [("provider", "3f9c1a7e52b0d846"), ("usage", "")], "the same account's module once");
    }

    #[test]
    fn a_stored_value_this_version_would_not_save_is_put_right_on_load() {
        let store = Store::open_in_memory().unwrap();
        store.set_setting(KEY, r#"{"onboarded":true,"fx_rate":0,"cache_lead":3,"accent":"x"}"#).unwrap();
        let s = Settings::load(&store);
        assert_eq!((s.fx_rate, s.cache_lead, s.accent.as_str()), (1.0, 2, "app"));
    }

    #[test]
    fn opencode_switched_off_in_0_6_0_stays_off() {
        let store = Store::open_in_memory().unwrap();
        let known = r#"["claude_code","cowork","claude_desktop","codex","antigravity","open_code","chatgpt_desktop"]"#;
        store.set_setting(KEY, &format!(r#"{{"onboarded":true,"enabled_sources":["claude_code","codex"],"known_sources":{known}}}"#)).unwrap();
        let s = Settings::load(&store);
        assert_eq!(s.enabled_sources, [SourceId::ClaudeCode, SourceId::Codex]);
        assert!(s.known_sources.iter().any(|k| k == "open_code"));
        store.set_setting(KEY, r#"{"onboarded":true,"enabled_sources":["open_code"],"known_sources":[]}"#).unwrap();
        assert!(Settings::load(&store).enabled_sources.contains(&SourceId::OpenCode));
    }

    #[test]
    fn menu_bar_settings_from_older_versions_keep_their_icon_and_start_without_text() {
        let s: Settings = serde_json::from_str(r#"{"tray":{"show_percent":false,"limit":"openai:five_hour"}}"#).unwrap();
        assert_eq!((s.tray.show_percent, s.tray.mark.as_str(), s.tray.limit.as_str(), s.tray.title), (false, "number", "openai:five_hour", false));
        assert_eq!(s.tray.items.len(), 4);
        assert_eq!(s.panel, PanelSettings::default());

        let mut t: TraySettings = serde_json::from_str(
            r#"{"items":[{"kind":"limit","provider":"openai","window":"seven_day"},
                         {"kind":"limit","provider":"openai","window":"seven_day"},
                         {"kind":"limit","provider":"nobody","window":"five_hour"},
                         {"kind":"tokens","period":"days7"}],
                "mark":"apple","label":"huge","value":"x","reset":"y","style":"z","separator":"","prefix":"a\tb"}"#,
        )
        .unwrap();
        t.normalize();
        assert_eq!(t.items.iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["limit", "tokens"], "duplicates and unknown items are dropped, the order is kept");
        assert_eq!((t.mark.as_str(), t.label.as_str(), t.value.as_str(), t.reset.as_str(), t.style.as_str()), ("number", "short", "app", "none", "percent"));
        assert_eq!((t.separator.as_str(), t.prefix.as_str()), (" · ", "ab"));
        t.items = tray_catalog();
        t.normalize();
        assert_eq!(t.items.len(), MAX_TRAY_ITEMS);
    }

    #[test]
    fn panel_modules_keep_the_users_order_and_only_sizes_their_kind_allows() {
        let mut p: PanelSettings = serde_json::from_str(
            r#"{"modules":[{"kind":"usage","period":"days7","size":"l","style":"bar"},
                           {"kind":"provider","provider":"anthropic","size":"l","style":"bar"},
                           {"kind":"provider","provider":"anthropic","size":"s"},
                           {"kind":"action","action":"format_disk","size":"s"},
                           {"kind":"limit","provider":"google","pool":"gemini","window":"seven_day","size":"m","style":"neon"}]}"#,
        )
        .unwrap();
        p.normalize();
        let got: Vec<_> = p.modules.iter().map(|m| (m.kind.as_str(), m.size.as_str(), m.style.as_str())).collect();
        assert_eq!(got, [("usage", "w", ""), ("provider", "l", "bar"), ("limit", "m", "ring")]);

        assert_eq!(p.value, "app", "a panel saved without the choice follows the app");
        let mut p = PanelSettings { modules: panel_catalog(), value: "left".into(), ..PanelSettings::default() };
        p.normalize();
        assert_eq!((p.modules.len(), p.value.as_str()), (MAX_PANEL_MODULES, "app"));
        assert!(panel_catalog().iter().all(|m| PanelModule::sizes(&m.kind).first() == Some(&m.size.as_str())));
        let mut empty = PanelSettings { modules: vec![], value: "remaining".into(), ..PanelSettings::default() };
        empty.normalize();
        assert!(empty.modules.is_empty(), "an emptied panel stays empty");
    }

    #[test]
    fn a_source_of_a_newer_version_is_still_known_after_a_downgrade_and_back() {
        let store = Store::open_in_memory().unwrap();
        // the newer version offered grok_cli and the user switched it off
        store.set_setting(KEY, r#"{"onboarded":true,"enabled_sources":["claude_code"],"known_sources":["claude_code","cowork","claude_desktop","codex","chatgpt_desktop","antigravity","opencode","grok_cli"]}"#).unwrap();
        let mut s = Settings::load(&store);
        s.save(&store).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&store.setting(KEY).unwrap().unwrap()).unwrap();
        assert!(saved["known_sources"].as_array().unwrap().iter().any(|k| k == "grok_cli"), "{saved}");

        // one the newer version had on stays on, though this one cannot name it among the enabled
        store.set_setting(KEY, r#"{"onboarded":true,"enabled_sources":["claude_code","grok_cli"],"known_sources":["claude_code","cowork","claude_desktop","codex","chatgpt_desktop","antigravity","opencode","grok_cli"]}"#).unwrap();
        let mut s = Settings::load(&store);
        assert_eq!(s.enabled_sources, [SourceId::ClaudeCode]);
        s.save(&store).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&store.setting(KEY).unwrap().unwrap()).unwrap();
        assert_eq!(saved["enabled_later"], serde_json::json!(["grok_cli"]));
        // as a version that knows it (here: opencode) reads it back
        store.set_setting(KEY, r#"{"onboarded":true,"enabled_sources":["claude_code"],"enabled_later":["opencode"],"known_sources":["claude_code","cowork","claude_desktop","codex","chatgpt_desktop","antigravity","opencode"]}"#).unwrap();
        let s = Settings::load(&store);
        assert_eq!((s.enabled_sources.as_slice(), s.enabled_later.len()), ([SourceId::ClaudeCode, SourceId::OpenCode].as_slice(), 0));
    }

    #[test]
    fn a_source_added_by_an_update_starts_on_without_reviving_switched_off_ones() {
        let store = Store::open_in_memory().unwrap();
        store.set_setting(KEY, r#"{"onboarded":true,"enabled_sources":["claude_code","cowork"]}"#).unwrap();
        let mut s = Settings::load(&store);
        assert_eq!(s.enabled_sources, [SourceId::ClaudeCode, SourceId::Cowork, SourceId::Antigravity, SourceId::OpenCode]);
        assert!(SourceId::ALL.iter().all(|x| s.known_sources.iter().any(|k| k == x.as_str())) && s.known_sources.len() == SourceId::ALL.len());

        s.enabled_sources.retain(|x| *x != SourceId::Antigravity);
        s.save(&store).unwrap();
        assert_eq!(Settings::load(&store).enabled_sources, [SourceId::ClaudeCode, SourceId::Cowork, SourceId::OpenCode], "an explicit choice is kept");
        assert!(Settings::default().enabled_sources.contains(&SourceId::Antigravity));
    }

    #[test]
    fn saving_normalizes_the_object_that_is_kept() {
        let store = Store::open_in_memory().unwrap();
        let mut s = Settings { fx_rate: f64::NAN, monthly_budget_usd: -5.0, ..Settings::default() };
        s.project_budgets.insert("1".into(), 120.0);
        s.project_budgets.insert("2".into(), -10.0);
        s.project_budgets.insert("0".into(), 50.0);
        s.project_budgets.insert("bad".into(), 40.0);
        s.project_budgets.insert("3".into(), f64::NAN);
        s.widget.opacity = 5.0;
        s.save(&store).unwrap();
        assert_eq!((s.fx_rate, s.monthly_budget_usd), (1.0, 0.0));
        assert_eq!(s.project_budgets.into_iter().collect::<Vec<_>>(), vec![("1".to_owned(), 120.0)]);
        assert_eq!(s.widget.opacity, 1.0);
        let stored = Settings::load(&store);
        assert_eq!(stored.project_budgets.get("1"), Some(&120.0));
    }

    #[test]
    fn only_plain_hex_colors_for_known_tools_are_kept() {
        let mut s: Settings = serde_json::from_str(
            r##"{"provider_colors":{"anthropic":"#D97757","openai":"red;}body{","google":"#12345","grok":"#000000"}}"##,
        )
        .unwrap();
        s.normalize();
        assert_eq!(s.provider_colors.into_iter().collect::<Vec<_>>(), [("anthropic".to_owned(), "#D97757".to_owned())]);
        let d = Settings::default();
        assert!(d.provider_colors.is_empty() && !d.tint_icons && !d.widget.show_icons);
    }

    #[test]
    fn entries_from_a_newer_version_are_dropped_without_losing_the_rest() {
        let s: Settings = serde_json::from_str(
            r#"{"onboarded":true,"plans":{"anthropic":"max5x"},"enabled_sources":["claude_code","grok_cli"],
                "known_sources":["claude_code","grok_cli"],"thresholds":[{"provider":"xai","window":"five_hour"},{"provider":"openai","window":"seven_day"}]}"#,
        )
        .unwrap();
        assert!(s.onboarded, "the user's settings are kept");
        assert_eq!(s.plans.get("anthropic").map(String::as_str), Some("max5x"));
        assert_eq!(s.enabled_sources, [SourceId::ClaudeCode]);
        assert_eq!(s.known_sources, ["claude_code", "grok_cli"], "a source a newer version offered stays known");
        assert_eq!(s.thresholds.len(), 1);
    }

    #[test]
    fn the_opencode_widget_item_joins_after_the_limits() {
        let store = Store::open_in_memory().unwrap();
        let saved = r#"{"widget":{"items":[{"kind":"limit_seven_day","enabled":false},{"kind":"primary","enabled":true},{"kind":"cost","enabled":false},{"kind":"limit_five_hour","enabled":true},{"kind":"tools","enabled":true},{"kind":"week_tokens","enabled":false},{"kind":"week_cost","enabled":false},{"kind":"month_cost","enabled":false},{"kind":"updated","enabled":false}]}}"#;
        store.set_setting(KEY, saved).unwrap();
        let s = Settings::load(&store);
        let kinds: Vec<_> = s.widget.items.iter().map(|i| (i.kind.as_str(), i.enabled)).collect();
        assert_eq!(&kinds[..4], [("limit_seven_day", false), ("limit_seven_day_fable", false), ("opencode", true), ("primary", true)], "the user's order is kept");
        assert_eq!(kinds.len(), default_items().len());
    }

    #[test]
    fn the_fable_week_joins_turned_off_after_the_week_and_is_offered_once() {
        let store = Store::open_in_memory().unwrap();
        let saved = r#"{"widget":{"items":[{"kind":"primary","enabled":true},{"kind":"limit_five_hour","enabled":true},{"kind":"limit_seven_day","enabled":true},{"kind":"opencode","enabled":true}]}}"#;
        store.set_setting(KEY, saved).unwrap();
        let s = Settings::load(&store);
        let kinds: Vec<_> = s.widget.items.iter().map(|i| (i.kind.as_str(), i.enabled)).collect();
        let week = kinds.iter().position(|k| k.0 == "limit_seven_day").unwrap();
        assert_eq!(kinds[week..week + 3], [("limit_seven_day", true), ("limit_seven_day_fable", false), ("opencode", true)]);
        assert_eq!(s.tray.items, TraySettings::default().items, "the menu bar text stays as it was");
        let fable = |w: &str| w == "seven_day_fable";
        assert_eq!(tray_catalog().iter().filter(|i| fable(&i.window)).map(|i| (i.kind.as_str(), i.provider.as_str())).collect::<Vec<_>>(), [("limit", "anthropic")]);
        assert_eq!(panel_catalog().iter().filter(|m| fable(&m.window)).map(|m| (m.kind.as_str(), m.provider.as_str())).collect::<Vec<_>>(), [("limit", "anthropic")]);
        assert!(!PanelSettings::default().modules.iter().any(|m| fable(&m.window)));
    }

    #[test]
    fn widget_items_appear_once_and_the_accent_is_a_plain_color() {
        let mut s: Settings = serde_json::from_str(r#"{"widget":{"items":[{"kind":"primary","enabled":true},{"kind":"primary","enabled":false}],"accent":"red;zoom:9"}}"#).unwrap();
        s.normalize();
        assert_eq!(s.widget.items.iter().filter(|i| i.kind == "primary").count(), 1);
        assert!(s.widget.items[0].enabled, "the first copy wins");
        assert_eq!(s.widget.accent, "");
        s.widget.accent = "#2a78d6".into();
        s.normalize();
        assert_eq!(s.widget.accent, "#2a78d6");
    }

    #[test]
    fn the_widget_keeps_a_complete_provider_order_and_a_known_pool() {
        let mut s: Settings = serde_json::from_str(r#"{"widget":{"provider_order":["openai","grok","openai"],"antigravity_pool":"x"}}"#).unwrap();
        s.normalize();
        assert_eq!(s.widget.provider_order, ["openai", "anthropic", "google"]);
        assert_eq!(s.widget.antigravity_pool, "fullest");
        let old: Settings = serde_json::from_str(r#"{"onboarded":true}"#).unwrap();
        assert!(old.show_icons, "icons stay on for settings saved before the switch");
        assert_eq!(old.widget.provider_order, ["anthropic", "google", "openai"]);
    }

    #[test]
    fn a_field_that_no_longer_reads_takes_its_default_and_the_rest_stays() {
        let store = Store::open_in_memory().unwrap();
        let saved = r#"{"onboarded":true,"language":"tr","cache_lead":"two","plans":{"anthropic":"max5x","openai":7},"later_feature":{"on":true},
            "widget":{"opacity":"high","hotkey":"Ctrl+Alt+K","layout":"vertical"},"notify":{"cache":true,"early":["high"]}}"#;
        store.set_setting(KEY, saved).unwrap();
        let s = Settings::load(&store);
        assert!(s.onboarded, "one unreadable field does not reset the others");
        assert_eq!((s.language.as_str(), s.cache_lead), ("tr", 2));
        assert_eq!(s.plans.iter().collect::<Vec<_>>(), [(&"anthropic".to_owned(), &"max5x".to_owned())]);
        assert_eq!((s.widget.opacity, s.widget.hotkey.as_str(), s.widget.layout.as_str()), (0.85, "Ctrl+Alt+K", "vertical"));
        assert_eq!((s.notify.cache, s.notify.early.as_str()), (true, "warn"));
        assert!(s.extra.contains_key("later_feature"));

        store.set_setting(KEY, "{\"onboarded\":true,").unwrap();
        assert!(!Settings::load(&store).onboarded, "a damaged file still starts with the defaults");
    }

    #[test]
    fn fields_a_newer_version_wrote_survive_a_save() {
        let store = Store::open_in_memory().unwrap();
        store.set_setting(KEY, r#"{"onboarded":true,"later_feature":{"on":true},"widget":{"glow":0.4},"notify":{"weekly":true},"cards":{"frame":"gold"}}"#).unwrap();
        let mut s = Settings::load(&store);
        s.fx_rate = 2.0;
        s.save(&store).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&store.setting(KEY).unwrap().unwrap()).unwrap();
        assert_eq!((saved["later_feature"]["on"].as_bool(), saved["widget"]["glow"].as_f64()), (Some(true), Some(0.4)));
        assert_eq!((saved["notify"]["weekly"].as_bool(), saved["cards"]["frame"].as_str()), (Some(true), Some("gold")));
        assert_eq!((saved["fx_rate"].as_f64(), saved["onboarded"].as_bool()), (Some(2.0), Some(true)));
        assert!(saved.get("extra").is_none() && saved["widget"].get("extra").is_none(), "kept beside the known fields, as they were");
        let page = s.clone();
        assert!(s.with_changes(&page, &page).extra.contains_key("later_feature"), "a page save keeps them too");
    }

    #[test]
    fn a_cleared_hotkey_stays_cleared() {
        let s: Settings = serde_json::from_str(r#"{"widget":{"hotkey":""}}"#).unwrap();
        assert_eq!(s.widget.hotkey, "");
    }
}
