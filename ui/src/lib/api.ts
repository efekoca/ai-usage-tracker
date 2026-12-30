// Types mirror the serde output of tracker-core.
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export type Tool = 'claude_code' | 'codex' | 'claude_desktop' | 'antigravity' | 'opencode'
export type Provider = 'anthropic' | 'openai' | 'google'
export type Accuracy = 'exact' | 'estimated' | 'captured'
export type SourceId = 'claude_code' | 'cowork' | 'claude_desktop' | 'codex' | 'chatgpt_desktop' | 'antigravity' | 'opencode'

export const PROVIDERS: Provider[] = ['anthropic', 'openai', 'google']

/** Whose plan a source's (or tool's) usage counts toward; `null` for detection-only sources and
 * for OpenCode, whose records do not say how a request was paid. */
export function providerOfSource(s: string): Provider | null {
  if (s === 'codex') return 'openai'
  if (s === 'antigravity') return 'google'
  if (s === 'chatgpt_desktop' || s === 'opencode') return null
  return 'anthropic'
}

export function providersOf(sources: Iterable<string>): Provider[] {
  const s = new Set<Provider>()
  for (const src of sources) {
    const p = providerOfSource(src)
    if (p) s.add(p)
  }
  return PROVIDERS.filter((p) => s.has(p))
}

/** A limit window (`kind` "limit") or today's usage (`today_tokens`, `today_cost`). */
export interface TrayItem {
  kind: 'limit' | 'forecast' | 'tokens' | 'cost' | 'sessions' | 'cache' | 'scan'
  /** For usage kinds: empty for every tool, "opencode" for OpenCode alone. */
  provider: string
  window: string
  /** Antigravity's pool ("gemini" | "3p"); empty elsewhere. */
  pool: string
  /** "today" | "days7" | "month1" for usage kinds. */
  period: string
  /** A Codex or Claude limit of this account (its digest); empty for the account in use. */
  account: string
}
export type TrayMark = 'number' | 'dial' | 'tool' | 'anthropic' | 'openai' | 'google' | 'opencode'
export interface TraySettings {
  show_percent: boolean
  mark: TrayMark
  tool_color: boolean
  limit: string
  title: boolean
  items: TrayItem[]
  label: 'name' | 'short' | 'none'
  value: 'app' | 'used' | 'remaining'
  reset: 'none' | 'countdown' | 'time'
  style: 'percent' | 'bar' | 'bar_percent' | 'dot'
  separator: string
  prefix: string
  suffix: string
  warn_mark: boolean
  hide_icon: boolean
}
export interface TrayPreview {
  title: string
  /** Each item's own text in `items` and in the catalog; empty without a value. */
  parts: string[]
  catalog: string[]
  /** The badge the icon would draw; null keeps the app icon. */
  /** `dial` is the dial's filled share (0–1); a dial macOS tints has no `bg` or `fg`. */
  /** `opacity` is below 1 while the reading is behind (used since it was taken). */
  icon: { text: string; logo: '' | Provider | 'opencode'; bg: string; fg: string; dial: number | null; opacity: number } | null
}

export type PanelKind = 'limit' | 'provider' | 'usage' | 'forecast' | 'caches' | 'scan' | 'action'
/** s 1×1, w 2×1, m 2×2, l 4×1, t 4×3 cells. */
export type PanelSize = 's' | 'w' | 'm' | 'l' | 't'
export interface PanelModule {
  kind: PanelKind
  provider: string
  pool: string
  window: string
  period: string
  action: string
  size: PanelSize
  /** "ring" | "bar" for limits; empty elsewhere. */
  style: string
  /** A Codex or Claude limit of this account (its digest); empty for the account in use. */
  account: string
}
export interface PanelSettings {
  modules: PanelModule[]
  value: 'app' | 'used' | 'remaining'
}
export interface PanelUsage {
  tokens: number
  cost_usd: number
  sessions: number
  prompt: number
  cache_read: number
  /** Some requests have no price, so `cost_usd` is a floor. */
  unpriced?: boolean
}
export interface PanelLimit {
  provider: Provider
  limit_id: string
  window: string
  window_minutes?: number | null
  used_pct: number | null
  state: LimitState
  resets_at: number | null
  forecast: Forecast | null
  /** The Codex or Claude account, while there are several. */
  account: string | null
  active: boolean
  /** Five hours behind a full week: none of it can be used until the week resets. */
  blocked: boolean
}
export interface PanelData {
  limits: PanelLimit[]
  /** Today, the last 7 and the last 30 days. */
  usage: [PanelUsage, PanelUsage, PanelUsage] | null
  /** The same periods for OpenCode alone; null while its source is off. */
  opencode: [PanelUsage, PanelUsage, PanelUsage] | null
  last_scan_ms: number | null
  scanning: boolean
  widget_visible: boolean
  update: string | null
  providers: Provider[]
  /** Signed out of the tool the limits are read through, with no current reading left. */
  signed_out: Provider[]
  /** Known accounts in order of first use, which numbers the unnamed ones. */
  accounts: KnownAccount[]
  /** The followed caches, the soonest to run out first; empty while the feature is off. */
  caches: LiveCache[]
  /** The refresh hook is in Claude Code's settings. */
  cache_refresh: boolean
}

export type Period =
  | { kind: 'today' }
  | { kind: 'days7' }
  | { kind: 'month1' }
  | { kind: 'months3' }
  | { kind: 'months6' }
  | { kind: 'year1' }
  | { kind: 'all' }
  | { kind: 'custom'; from: string; to: string }

export interface Filter {
  tools?: Tool[]
  clients?: string[]
  models?: string[]
  projects?: number[]
  /** Accounts as `provider:id` (`accountKey`); an empty id stands for that provider's requests no evidence ties to an account. */
  accounts?: string[]
}

/** An account the widget and the panel number the unnamed ones by. */
export interface KnownAccount {
  provider: Provider
  id: string
}

/** A Codex or Claude account. A provider has none in the list while its archive holds at most one. */
export interface Account {
  provider: Provider
  /** Digest of the account id; `null` for requests no evidence ties to an account. */
  id: string | null
  first_ms: number
  last_ms: number
  requests: number
  active: boolean
  /** The plan its newest reading names, as the provider names it (Claude: "pro", "max"). */
  read_plan: string | null
}

export interface Tokens {
  input: number
  cache_read: number
  cache_write: number
  cache_write_1h: number
  output: number
  reasoning: number
}

export interface Cost {
  input: number
  output: number
  cache_read: number
  cache_write: number
  web_search: number
}

export interface Totals {
  events: number
  tokens: Tokens
  total_tokens: number
  cost: Cost
  cost_usd: number
  unpriced_events: number
  unpriced_tokens: number
  cache_read_with_writes: number
  cache_write_with_reads: number
  cache_savings_usd: number
}

export interface Group {
  key: string
  label: string
  hidden: boolean
  totals: Totals
}

/** One model's requests at one reasoning effort; `effort` is null for those whose log names none. */
export interface EffortGroup {
  model: string
  effort: string | null
  totals: Totals
}

export interface DayPoint {
  date: string
  tokens: number
  cost_usd: number
  events: number
  /** Requests without a price, which `cost_usd` leaves out. */
  unpriced_events?: number
  by_tool: Record<string, number>
  cost_by_tool: Record<string, number>
  prompt_tokens: number
  cache_read: number
  cache_write: number
  cache_savings_usd: number
}

export interface PreviousPoint {
  date: string
  tokens: number
  cost_usd: number
  by_tool?: Record<string, number>
  cost_by_tool?: Record<string, number>
}

export interface ProjectDetail {
  key: string
  project_id: number | null
  totals: Totals
  active_days: number
  sessions: number
  last_seen_ms: number | null
  by_tool: Group[]
  top_models: Group[]
  month_spent_usd: number
  month_projected_usd: number | null
}

export interface ProjectDetails {
  month: string
  month_starts_ms: number
  month_ends_ms: number
  rows: ProjectDetail[]
}

export interface Report {
  range: { from_ms: number; to_ms: number }
  totals: Totals
  previous: Totals
  previous_from_ms: number
  previous_series: PreviousPoint[]
  by_tool: Group[]
  by_client: Group[]
  by_model: Group[]
  /** `by_model` split by reasoning effort, for the models with a request whose effort is known. */
  by_effort?: EffortGroup[]
  by_project: Group[]
  daily: DayPoint[]
  /** A range of one local day by the hour, up to the current hour while the day runs; empty for longer ranges. */
  hourly: HourPoint[]
  heatmap: number[][]
  heatmap_cost?: number[][]
  heatmap_events?: number[][]
  peak_day: DayPoint | null
  peak_hour: number | null
  peak_weekday: number | null
  days_in_range: number
  active_days: number
  avg_daily_tokens: number
  avg_daily_cost: number
  unpriced_models: string[]
  /** Priced only from OpenCode's model catalog, not from a vendor's page. */
  catalog_models: string[]
  by_accuracy: Record<string, number>
}

export type LimitState = 'fresh' | 'reset' | 'stale' | 'behind'

export interface ProjectShare {
  project_id: number | null
  name: string
  hidden: boolean
  totals: Totals
  share: number
  estimated_pct: number | null
  /** Requests no evidence ties to an account, shown apart on the view of the account in use. */
  unknown_account: boolean
}

export interface LimitView {
  provider: Provider
  /** Codex or Claude account, only while the archive holds more than one (`null` there: an unknown account). */
  account: string | null
  /** The provider's account in use; other accounts' views show only on the Limits page. */
  active: boolean
  limit_id: string
  window: string
  window_minutes: number | null
  used_pct: number | null
  resets_at: number | null
  observed_ms: number | null
  source: string
  status: string | null
  plan: string | null
  accuracy: Accuracy
  state: LimitState
  window_start_ms: number | null
  /** The local logs tell this window's requests apart; false for a Codex pool besides the main one. */
  local_usage: boolean
  window_usage: Totals
  usage_since: Totals
  forecast: Forecast | null
  projects: ProjectShare[]
  /** Estimated part of `used_pct` that rose while this computer sent no request; current readings only. */
  unlogged_pct: number | null
  /** Five hours behind a full week: none of it can be used until the week resets. */
  blocked: boolean
}

export interface WidgetPeriod {
  tokens: number
  cost_usd: number
  has_unpriced: boolean
  tools: { tool: Tool; tokens: number; cost_usd: number; has_unpriced: boolean }[]
}

export interface WidgetData {
  today: WidgetPeriod
  days7: WidgetPeriod
  month1: WidgetPeriod
  limits: { provider: Provider; limit_id: string; window: string; window_minutes?: number | null; used_pct: number | null; state: LimitState; accuracy: Accuracy; resets_at: number | null; observed_ms: number | null; account: string | null; active: boolean; blocked: boolean }[]
  providers: Provider[]
  /** OpenCode's source is on and it was used in the last 30 days. */
  opencode: boolean
  /** Known accounts in order of first use, which numbers the unnamed ones. */
  accounts: KnownAccount[]
  updated_ms: number
  /** While the widget shows the cache time left: the followed cache that runs out first. */
  cache: { project: string; expires_ms: number; ttl_ms: number; more: number } | null
}

/** A Claude Code conversation whose prompt cache still lasts. */
export interface LiveCache {
  session_id: string
  /** Empty while the project's name is hidden or not known. */
  project: string
  branch: string | null
  /** The conversation's name in Claude Code or the Claude app; null with a hidden project's name. */
  title: string | null
  model: string
  /** "cli", "claude-desktop", "claude-vscode" and so on. */
  client: string | null
  ttl_ms: number
  expires_ms: number
  started_ms: number
  /** The prompt the last request left in the cache. */
  tokens: number
  /** API-equivalent cost of reading it once, and of writing it again after it runs out. */
  refresh_usd: number | null
  rewrite_usd: number | null
  /** A hook waits in this conversation, so it can be refreshed now. */
  refreshable: boolean
  /** A refresh was asked for and has not reached the logs yet. */
  refreshing: boolean
  /** The last refresh came to nothing: the cache's time did not move on. */
  refresh_failed: boolean
  /** It runs tools without asking (bypassPermissions), so it is never refreshed. */
  unasked: boolean
  /** It is refreshed by itself before it runs out. */
  auto: boolean
  /** Its automatic refreshes stopped: more would cost more than writing the cache again. */
  auto_capped: boolean
  /** Refreshes in the last two days and their API-equivalent cost. */
  refreshes: number
  refreshes_usd: number
}

/** One run of the window opener. */
export interface OpenerRun {
  at_ms: number
  /** The local day it ran for; `null` for one started by hand. */
  day: string | null
  /** "sent": the request went out; "open": a window was already open, so none was sent. */
  outcome: 'sent' | 'open' | 'failed'
  /** When the window ends, as Claude named it. */
  resets_ms: number | null
  tokens: number | null
  error: string | null
  /** The account the request went with, when its sign-in was known. */
  account: string | null
}

export interface OpenerInfo {
  /** Claude Code was found, so a request can be sent. */
  available: boolean
  running: boolean
  /** The next time it runs; `null` while it is off. */
  next_ms: number | null
  /** The latest runs, the newest first. */
  runs: OpenerRun[]
  /** The hours Claude is used on the days it runs, and when to open a window for them. */
  day: WorkingDay | null
}

/** A typical day's first and last Claude request, in minutes after local midnight. */
export interface WorkingDay {
  first_minute: number
  last_minute: number
  days: number
  /** When to open a window so the day spans the most windows, an hour or more at each end; `null` when that is the day before. */
  open_minute: number | null
  /** How many windows the day then spans. */
  windows: number
}

/** A conversation the usage limit stopped, whose hook waits for the limit's reset. */
export interface ResumeWaiting {
  session_id: string
  /** Empty while the project is hidden or not known. */
  project: string
  branch: string | null
  client: string | null
  stopped_ms: number
  /** The limit that stopped it; `null` while its record is not read yet. */
  window: string | null
  /** When it goes on; `null` while the limit's reset is not known. */
  resumes_ms: number | null
  /** Continued too often in a day to be continued again by itself. */
  held: boolean
}

export interface ResumeInfo {
  /** Our hook is in Claude Code's settings. */
  installed: boolean
  settings_file: string
  /** The Claude Code setting that keeps the hook from running (`disableAllHooks`, `allowManagedHooksOnly`), if one does. */
  hooks_off: string | null
  waiting: ResumeWaiting[]
  /** Those continued in the last day, the latest first. */
  resumed: { session_id: string; project: string; branch: string | null; at_ms: number }[]
}

export type HandoffAgent = 'claude' | 'codex'

export interface HandoffInfo {
  /** Our hook and its write rule are in Claude Code's settings. */
  installed: boolean
  settings_file: string
  /** The Claude Code setting that keeps the hook from running (`disableAllHooks`, `allowManagedHooksOnly`), if one does. */
  hooks_off: string | null
  /** The folder Claude may write the notes to. */
  folder: string
  codex_found: boolean
  claude_found: boolean
  /** Antigravity's `agy` is on this computer, so a note can go on there too. */
  antigravity_found: boolean
  /** Codex's folder or program is on this computer. */
  codex_here: boolean
  /** Our hook is in Codex's `hooks.json`. */
  codex_installed: boolean
  codex_hooks_file: string
  /** The hook ran in a Codex conversation since it was added, so the user trusted it. */
  codex_seen: boolean
  /** Turning Codex off just now moved this many of the user's own hooks up in hooks.json, so Codex asks to trust them again; 0 otherwise. */
  codex_moved: number
  /** Where Codex writes before the note is moved over. */
  codex_folder: string
  /** Each project's latest note, the latest first; never their contents. `id` is the conversation that wrote it. The user goes on in the other tool. */
  notes: { id: string; project: string; written_ms: number; agent: HandoffAgent }[]
}

export interface RefreshInfo {
  /** Our hook is in Claude Code's settings. */
  installed: boolean
  settings_file: string
  /** The Claude Code setting that keeps the hook from running (`disableAllHooks`, `allowManagedHooksOnly`), if one does. */
  hooks_off: string | null
  /** Refreshes made today and their API-equivalent cost. */
  today: number
  today_usd: number
}

export interface ProjectChoice {
  id: number
  path: string
  /** Empty while project names are hidden or this one is. */
  name: string
  hidden: boolean
}

/** An account worth switching to now, for a provider with several. */
export interface Route {
  provider: Provider
  /** The account in use. */
  from: string | null
  from_room: number
  to: string
  to_room: number
  /** `null` for a plan without a five-hour window (ChatGPT Pro). */
  five_hour: number | null
  seven_day: number
  /** Its week started again since its last reading. */
  renewed: boolean
  observed_ms: number | null
  /** It made requests after its reading, so it may hold less room than read. */
  behind: boolean
}

export interface Threshold {
  provider: Provider
  window: string
  tokens?: number | null
  cost_usd?: number | null
}

export type WidgetItemKind = 'primary' | 'cost' | 'limit_five_hour' | 'limit_seven_day' | 'limit_seven_day_fable' | 'opencode' | 'tools' | 'week_tokens' | 'week_cost' | 'month_cost' | 'updated'

export type AntigravityPool = 'fullest' | 'gemini' | '3p' | 'all'

export interface WidgetSettings {
  visible: boolean
  opacity: number
  size: 's' | 'm' | 'l'
  scale: number
  x: number | null
  y: number | null
  /** `x` and `y` are points (macOS), not pixels. */
  points: boolean
  anchor: string
  auto_hide_fullscreen: boolean
  layout: 'horizontal' | 'vertical' | 'line'
  items: { kind: WidgetItemKind; enabled: boolean }[]
  providers: Provider[]
  provider_order: Provider[]
  antigravity_pool: AntigravityPool
  /** Other Codex and Claude accounts shown beside each one's account in use. */
  accounts: string[]
  primary_period: 'today' | 'days7' | 'month1'
  primary_metric: 'tokens' | 'cost'
  limit_style: 'ring' | 'bar' | 'text'
  theme: 'system' | 'light' | 'dark'
  accent: string
  corner_radius: number
  border: boolean
  shadow: boolean
  show_labels: boolean
  show_icons: boolean
  show_reset_time: boolean
  warn_at: number
  high_at: number
  always_on_top: boolean
  lock_position: boolean
  click_action: 'open_dashboard' | 'none'
  font_family: string
  text_scale: number
  number_scale: number
  number_weight: number
  tabular_nums: boolean
  hotkey: string
}

export interface CaptureSettings {
  codex_poll: boolean
  codex_poll_minutes: number
  codex_path: string
  statusline: boolean
  otel: boolean
  otel_port: number
  claude_poll: boolean
  claude_poll_minutes: number
  claude_path: string
  antigravity_poll: boolean
  antigravity_poll_minutes: number
  antigravity_path: string
}

export type CaptureKind = 'claude' | 'codex' | 'antigravity' | 'statusline' | 'otel'

export interface CaptureStatus {
  claude_poll: boolean
  claude: { binary: string | null; last_ok_ms: number | null; last_error: string | null }
  claude_candidates_found: boolean
  codex_poll: boolean
  codex: { binary: string | null; last_ok_ms: number | null; last_error: string | null }
  codex_candidates_found: boolean
  antigravity_poll: boolean
  antigravity: { binary: string | null; last_ok_ms: number | null; last_error: string | null }
  antigravity_candidates_found: boolean
  statusline: boolean
  statusline_file: string
  statusline_chained: boolean
  statusline_last_ms: number | null
  otel: boolean
  otel_port: number
  otel_listening: boolean
  otel_events: number
  otel_last_ms: number | null
  otel_error: string | null
  settings_file: string
}

export interface TimelineRequest {
  ts_ms: number
  model: string
  /** The subagent that sent it; null for the main conversation. */
  agent: string | null
  /** The subagent run it belongs to; null for the main conversation. */
  thread: string | null
  context: number
  input: number
  cache_read: number
  cache_write: number
  output: number
  cost_usd: number | null
  /** Claude: context written to the cache again after a pause. */
  rewritten: number
  /** What that rewrite cost above a warm cache. */
  rewrite_extra_usd: number | null
  /** With a rewrite: the pause since the previous request of the same conversation and model. */
  pause_ms: number | null
  compacted: boolean
  /** With a compaction: the main conversation's context before it, which a filter may have left out. */
  compacted_from: number | null
}
export interface TimelineCall {
  ts_ms: number
  name: string
  agent: string | null
  failed: boolean | null
}
export interface SessionTimeline {
  requests: TimelineRequest[]
  calls: TimelineCall[]
  /** The filter left out some of the session's requests, so no tool call is shown: a call does not record which request it came from. */
  calls_hidden: boolean
}

export interface MonthSpend {
  /** The month's first day, `YYYY-MM-DD`. */
  month: string
  starts_ms: number
  ends_ms: number
  spent_usd: number
  /** At the pace since the 1st; null in the month's first tenth. */
  projected_usd: number | null
}

export interface NotifySettings {
  enabled: boolean
  /** Before a limit fills: at the Caution threshold, at the Critical one, or not at all. */
  early: 'warn' | 'high' | 'off'
  full: boolean
  reset: boolean
  five_hour: boolean
  seven_day: boolean
  budget: boolean
  /** When a signed-out CLI leaves a provider's limits unread. */
  sign_in: boolean
  /** A full limit's notification names the account with the most room. */
  route: boolean
  /** Shortly before Claude Code's cache runs out. */
  cache: boolean
  /** When a conversation the limit stopped is continued after the limit's reset. */
  resume: boolean
  handoff: boolean
  /** Shortly before a weekly limit resets with much of it unused. */
  unused: boolean
}

export interface Settings {
  onboarded: boolean
  language: 'system' | 'tr' | 'en'
  theme: 'system' | 'light' | 'dark'
  accent: 'app' | 'system'
  enabled_sources: SourceId[]
  known_sources: string[]
  extra_paths: { claude_config_dirs: string[]; codex_homes: string[] }
  plans: Record<string, string>
  thresholds: Threshold[]
  hide_project_names: boolean
  currency: string
  fx_rate: number
  /** API-equivalent USD per calendar month for every tool; 0 is off. */
  monthly_budget_usd: number
  /** Optional per-project monthly API-equivalent budgets in USD, keyed by project id string. */
  project_budgets?: Record<string, number>
  widget: WidgetSettings
  capture: CaptureSettings
  autostart: boolean
  show_in_dock: boolean
  notify: NotifySettings
  allow_config_updates: boolean
  primary_metric: 'tokens' | 'cost'
  dismissed_unpriced: string[]
  limit_display: 'used' | 'remaining'
  plan_prices: Record<string, number>
  weekly_report_auto: boolean
  weekly_report_dir: string
  tray: TraySettings
  panel: PanelSettings
  update_check: boolean
  /** Follows the price list on the app's repository between releases. */
  price_updates: boolean
  /** Suggests another Claude or Codex account when the one in use is full or has clearly less room; `router_page` and `notify.route` pick where. */
  account_router: boolean
  router_page: boolean
  /** Claude Code's cache time left; `cache_widget`, `cache_menubar`, `cache_statusline` and `notify.cache` pick where. */
  cache_timer: boolean
  cache_widget: boolean
  /** The same in minutes next to the tray icon and in its tooltip. */
  cache_menubar: boolean
  /** The time the cache runs out at the end of the conversation's own status line, through the status-line bridge. */
  cache_statusline: boolean
  /** The conversation's cost so far at the end of Claude Code's status line (needs the bridge). */
  statusline_cost: boolean
  /** "all" or "picked": whose caches are followed. */
  cache_projects: 'all' | 'picked'
  /** The projects followed while `cache_projects` is "picked", by path. */
  cache_picked: string[]
  /** Refreshes a waiting conversation's cache by itself shortly before it runs out. */
  cache_auto: boolean
  /** Minutes before an hour's cache runs out: 1, 2 or 5 (a 5-minute cache: in its last minute). */
  cache_lead: 1 | 2 | 5
  /** Continues a Claude Code conversation the usage limit stopped, once the limit starts again. */
  limit_resume: boolean
  limit_handoff: boolean
  codex_handoff: boolean
  /** Opens Claude's five-hour window at a time of day: minutes after local midnight, on weekdays 1 (Monday) to 7. */
  window_opener: { enabled: boolean; minute: number; days: number[] }
  /** Days the user marked a change on, the latest first. */
  markers: Marker[]
  /** provider → #rrggbb; missing = the accent color */
  provider_colors: Partial<Record<Provider, string>>
  tint_icons: boolean
  show_icons: boolean
  /** Codex or Claude account id → the name the user gave it. */
  account_names: Record<string, string>
  /** Account id → the plan chosen for it, while its provider has several accounts. */
  account_plans: Record<string, string>
  /** Account id → monthly USD price, when it differs from the list price or the plan has none. */
  account_prices: Record<string, number>
  /** Provider, or account digest while its provider has several → the day of the month its plan renews. */
  renewal_days: Record<string, number>
  cards: CardSettings
}

export type CardTheme = 'navy' | 'light' | 'sunset' | 'aurora'
export type CardFormat = 'story' | 'square' | 'landscape' | 'wallpaper'
export type CardInfo = 'cost' | 'plan' | 'change' | 'tools' | 'models' | 'badges' | 'arc'
export interface CardSettings {
  theme: CardTheme
  /** `#rrggbb`, or "theme" for the theme's own color. */
  accent: string
  format: CardFormat
  /** What the cards leave out. */
  hide: CardInfo[]
}

/** An earlier period's totals, cut to the part of the current one that has passed. */
export interface Earlier {
  totals: Totals
  /** The archive reaches back to the start of the earlier period. */
  covered: boolean
}

export interface SourceInfo {
  id: SourceId
  found: boolean
  supported: boolean
  roots: string[]
  file_count: number
  cloud_only: boolean
  enabled: boolean
}

export interface ScanStatus {
  running: boolean
  done: number
  total: number
  last_scan_ms: number | null
  last_new_events: number
  files_seen: number
  warnings: number
  errors: number
}

export interface AppInfo {
  version: string
  data_dir: string
  pricing_origin: 'bundled' | 'updated' | 'user'
  pricing_updated_at: string
  platform: string
  supports_mica: boolean
  accent_color: string | null
  started_hidden: boolean
  reports_dir: string
}

export interface ProjectRow {
  id: number
  path: string
  name: string
  hidden: boolean
}

export interface Rates {
  input: number
  output: number
  cache_read?: number | null
  cache_write_5m?: number | null
  cache_write_1h?: number | null
}

export interface ModelPrice extends Rates {
  id: string
  /** The vendor whose list price this is. */
  provider: string
  aliases?: string[]
  long_context?: (Rates & { threshold: number }) | null
  speed_multipliers?: Record<string, number>
  geo_multipliers?: Record<string, number>
  web_search_per_1k?: number | null
  /** A lower price outside the vendor's busy hours (`[start, end)` UTC, Monday to Friday). */
  off_peak?: { multiplier: number; peak_hours_utc: [number, number][] } | null
  /** Prices from a day on (UTC); saved prices send them back as they came. */
  later?: LaterRates[]
  verified_at?: string | null
  notes?: string | null
}

export interface LaterRates extends Rates {
  from: string
  long_context?: (Rates & { threshold: number }) | null
  /** Changes only the speeds it names. */
  speed_multipliers?: Record<string, number> | null
}

export interface PricingInfo {
  file: PricingFile
  /** `updated`: a newer list fetched from the app's repository; `user`: with the user's own prices. */
  origin: 'bundled' | 'updated' | 'user'
  /** The list the user's prices sit on, so their own prices can be told apart. */
  base: (Rates & { id: string })[]
  status: { last_check_ms: number | null; last_error: string | null }
  /** The build names a repository to fetch newer lists from. */
  can_update: boolean
}

export interface PricingFile {
  schema_version: number
  updated_at: string
  currency: string
  unit: string
  sources: Record<string, string>
  notes: string[]
  models: ModelPrice[]
  user_aliases: Record<string, string>
}

export interface PlanDef {
  id: string
  name: string
  windows: string[]
  relative?: string
  ladder?: number
  session_multiple?: number
  note?: { en: string; tr: string }
  source: string
  /** Monthly list price in USD; null when the plan has no fixed price. */
  monthly_usd?: number | null
  price_note?: { en: string; tr: string }
  price_options?: number[]
  price_source?: string
}

export interface PlansFile {
  schema_version: number
  updated_at: string
  prices_verified_at?: string
  price_note?: { en: string; tr: string }
  notes: { en: string; tr: string }
  providers: Record<Provider, { label: string; shared_pool_note?: { en: string; tr: string }; plans: PlanDef[] }>
}

export interface ParserWarning {
  path: string
  parser: string
  count: number
  last: string
}

export type ForecastKind = 'fills' | 'safe' | 'idle' | 'insufficient'
export interface Forecast {
  kind: ForecastKind
  rate_per_hour: number | null
  fills_at_ms: number | null
  at_reset_pct: number | null
  basis_minutes: number
}

export interface SessionModel {
  model: string
  events: number
  total_tokens: number
  cost_usd: number
  unpriced: boolean
  /** Requests per reasoning effort, most first; null for those whose log names none. */
  efforts?: [string | null, number][]
}
/** What happened to a conversation's cache between two reports: usually one miss or one rebuild. */
export interface MissEvent {
  ts_ms: number
  session_id: string
  branch: string | null
  model: string | null
  misses: number
  rebuilds: number
  recached_tokens: number
  /** Empty when Claude Code could not tell, or for a rebuild alone. */
  causes: string[]
}

export interface MissCause {
  cause: string
  misses: number
}

export interface MissProject {
  project_id: number | null
  project: string
  hidden: boolean
  misses: number
  rebuilds: number
  recached_tokens: number
  /** The latest miss, or the latest rebuild when there was none. */
  last_ms: number
  /** `null` when most misses had no cause Claude Code could tell, or for rebuilds alone. */
  cause: string | null
  /** The latest first, at most 50. */
  events: MissEvent[]
  /** How many more there were. */
  more: number
}

/** Prompt cache misses Claude Code reported over a period: in all, day by day and project by project. */
export interface CacheMisses {
  /** Whether Claude Code has reported any here at all, in any period. */
  reported: boolean
  /** Conversations with a miss. */
  sessions: number
  misses: number
  /** Rebuilds after a compaction or a clearing of old tool results, which Claude Code expects. */
  rebuilds: number
  recached_tokens: number
  /** What writing those tokens again cost above reading them from a warm cache (API equivalent); `null` when a rewrite's cost is not known. */
  extra_usd: number | null
  /** Why: a model has no price, or the requests a rewrite could belong to differ in model, account or cache lifetime. */
  extra_unknown: 'unpriced' | 'unsure' | null
  /** Claude Code's API-equivalent cost over the period, as the filter allows. */
  cost_usd: number
  /** One miss can have several causes. */
  causes: MissCause[]
  /** Misses Claude Code gave no cause for. */
  undetermined: number
  /** Days with a miss, `YYYY-MM-DD`, the earliest first. */
  days: { date: string; causes: MissCause[]; undetermined: number }[]
  /** The most misses first. */
  projects: MissProject[]
}

export interface SessionRow {
  session_id: string
  tool: Tool
  client: string | null
  project_id: number | null
  project: string
  hidden: boolean
  started_ms: number
  ended_ms: number
  totals: Totals
  models: SessionModel[]
  max_context: number
  avg_context: number
}
export interface Sessions {
  sessions: SessionRow[]
  events_without_session: number
}

export interface CompareTarget {
  model: string
  provider: Provider
  cost_usd: number
  delta_usd: number
  verified_at: string | null
  notes: string | null
}
export interface ModelCompare {
  basis_events: number
  basis_tokens: number
  excluded_events: number
  actual_cost_usd: number
  actual_by_model: [string, number][]
  targets: CompareTarget[]
}

export interface ContextBucket {
  from: number
  to: number | null
  requests: number
  cost_usd: number
}
export interface ContextByModel {
  model: string
  requests: number
  avg: number
  p90: number
  max: number
  threshold: number | null
  over_threshold: number
  long_context_extra_usd: number
}
/** A day the user changed something on; the use before it is compared with the use after. */
export interface Marker {
  id: string
  /** The start of the local day. */
  at_ms: number
  label: string
  /** The project the comparison is narrowed to; `null` for all. */
  project_id: number | null
  /** That project's folder when the marker was set, which tells when its id comes to name another. */
  project_path: string | null
  tool: string | null
  /** Days compared on each side: 3, 7, 14 or 30. */
  days: number
}

/** One side of a comparison: the use in `from_ms <= ts < to_ms`. */
export interface ExperimentSide {
  from_ms: number
  to_ms: number
  sessions: number
  requests: number
  cost_usd: number
  /** Requests of a model without a price: they are in no cost. */
  unpriced_requests: number
  cost_per_session: number | null
  /** Conversations that began in it, and the median of their first requests. */
  started: number
  starting_load: number | null
  /** Tool calls whose outcome is known, and those of them that failed. */
  tool_calls: number
  tool_failed: number
  tool_error_pct: number | null
  cache_hit_pct: number | null
}

export interface MarkerView extends Omit<Marker, 'project_path'> {
  /** Empty while the project is hidden, or gone from the archive. */
  project: string
  project_hidden: boolean
  project_gone: boolean
  before: ExperimentSide
  after: ExperimentSide
}

/** What every new conversation of a project begins with, where it runs. */
export interface StartingLoad {
  project_id: number | null
  /** Empty while the project is hidden or not known. */
  project: string
  hidden: boolean
  tool: string
  client: string | null
  conversations: number
  /** The median of the latest conversations' first requests, in tokens. */
  typical: number
  smallest: number
  /** API-equivalent cost of such a first request; `null` without a price. */
  cost_usd: number | null
  /** From the conversation at `at_ms` on, they start larger or smaller than before. */
  change: { at_ms: number; before: number; after: number } | null
  /** The conversations' first requests, the oldest first. */
  starts: { ts_ms: number; tokens: number }[]
}

/** The main conversation's share of a turn, or one kind of subagent's. */
export interface TurnPart {
  /** The subagent's type; `null` for the main conversation. */
  agent: string | null
  threads: number
  requests: number
  cost_usd: number
}

/** One prompt and everything it set off. The prompt itself is never read. */
export interface TurnCost {
  id: string
  tool: string
  client: string | null
  session_id: string | null
  /** Its place in the conversation, 1 for the first. */
  ordinal: number
  origin: 'human' | 'task_notification' | 'peer' | 'scheduled' | 'sdk' | 'other' | (string & {})
  project_id: number | null
  /** Empty while the project is hidden or not known. */
  project: string
  hidden: boolean
  started_ms: number
  ended_ms: number
  requests: number
  agents: number
  tool_calls: number
  tool_failed: number
  /** The filter left out some of the turn's requests, so its tool calls are not counted. */
  calls_hidden: boolean
  total_tokens: number
  cost_usd: number
  unpriced_requests: number
  models: string[]
  parts: TurnPart[]
}

export interface Turns {
  /** Newest first. */
  turns: TurnCost[]
  /** Whether any log read so far names its turns. */
  tracked: boolean
  /** Requests in the period whose log named no turn. */
  requests_outside: number
}

export interface ContextStats {
  range: { from_ms: number; to_ms: number }
  requests: number
  avg: number
  median: number
  p90: number
  p99: number
  max: number
  buckets: ContextBucket[]
  long_context_requests: number
  long_context_extra_usd: number
  by_model: ContextByModel[]
  daily: { date: string; requests: number; avg: number; p90: number; max: number }[]
}

export type TimeSeriesKind = 'usage' | 'cache' | 'context'
export type TimeResolution = 'day' | '6h' | '1h' | '15m' | '5m' | '1m'

export interface TimePoint {
  start_ms: number
  end_ms: number
  events: number
  by_tool?: Record<string, number>
  cost_by_tool?: Record<string, number>
  prompt_tokens?: number
  cache_read?: number
  avg_context?: number
  p90_context?: number
  max_context?: number
}

export interface TimeSeries {
  from_ms: number
  to_ms: number
  resolution: TimeResolution
  bucket_ms: number
  points: TimePoint[]
}

export interface ProviderValue {
  provider: Provider
  cost_usd: number
  events: number
  unpriced_events: number
  cumulative: number[]
  /** Each account's share while the provider has several; `account` null for use no evidence ties to one. */
  accounts: AccountValue[]
}
export interface AccountValue {
  account: string | null
  cost_usd: number
  events: number
  unpriced_events: number
  cumulative: number[]
}
export interface PlanValue {
  range: { from_ms: number; to_ms: number }
  dates: string[]
  providers: ProviderValue[]
}

export interface BranchRow {
  project_id: number | null
  project: string
  hidden: boolean
  branch: string | null
  branch_hidden: boolean
  totals: Totals
  sessions: number
  tools: Tool[]
  first_ms: number
  last_ms: number
}
export interface Branches {
  rows: BranchRow[]
  events_with_branch: number
  events_without_branch: number
}

export interface AgentRow {
  tool: Tool
  agent: string | null
  totals: Totals
  runs: number
  sessions: number
}
export interface ToolRow {
  tool: Tool
  name: string
  calls: number
  known: number
  failed: number
  by_subagents: number
}
export interface AgentsTools {
  agents: AgentRow[]
  tools: ToolRow[]
  tool_calls: number
  filtered_by_session: boolean
}

export interface PromptShare {
  requests: number
  prompt: number
  cache_read: number
}
export interface CacheAgentRow {
  tool: Tool
  agent: string | null
  totals: Totals
  runs: number
  first: PromptShare
}
export interface SubagentCache {
  main: Totals
  subagents: Totals
  runs: number
  sessions: number
  first: PromptShare
  main_after_run: PromptShare
  main_other: PromptShare
  previous_main: PromptShare
  previous_subagents: PromptShare
  rows: CacheAgentRow[]
}

export type Tip =
  | { kind: 'cache_rebuild'; requests: number; sessions: number; tokens: number; extra_usd: number; cost_share_pct: number }
  | { kind: 'long_context'; requests: number; extra_usd: number; cost_share_pct: number; models: string[] }
  | { kind: 'fast_mode'; requests: number; extra_usd: number; cost_share_pct: number }
  | { kind: 'residency'; requests: number; extra_usd: number; cost_share_pct: number }
  | { kind: 'large_contexts'; requests: number; requests_pct: number; cost_usd: number; cost_share_pct: number; threshold: number }
  | { kind: 'tool_errors'; tool: Tool; name: string; calls: number; known?: number; failed: number; rate_pct: number }
  | {
      kind: 'smaller_model'
      conversations: number
      of: number
      turns: number
      cost_usd: number
      alt_usd: number
      extra_usd: number
      cost_share_pct: number
      pairs: ModelPair[]
      max_requests: number
      max_calls: number
    }
export interface ModelPair {
  model: string
  alt: string
  conversations: number
  cost_usd: number
  alt_usd: number
}
export interface Tips {
  tips: Tip[]
  requests: number
  cost_usd: number
  tool_calls: number
  /** The cost findings together, each request counted once (surcharges that multiply are not added twice). */
  avoidable_usd: number
}

export interface WindowRecord {
  start_ms: number | null
  resets_at_ms: number | null
  /** The reset, or earlier when a newer window started first (an early reset). */
  end_ms: number | null
  first_ms: number
  last_ms: number
  peak_pct: number
  peak_ms: number
  readings: number
  full: boolean
  full_at_ms: number | null
  full_minutes: number | null
  complete: boolean
  in_progress: boolean
  plan: string | null
  local: { requests: number; tokens: number; cost_usd: number; unpriced_requests: number }
}
export interface WindowSeries {
  provider: Provider
  account: string | null
  active: boolean
  limit_id: string
  window: string
  window_minutes: number
  windows: WindowRecord[]
  /** API-equivalent a whole window held, from windows the local logs explain (an estimate). */
  capacity: { median_usd: number; min_usd: number; max_usd: number; windows: number } | null
}
export interface WindowStats {
  windows: number
  complete: number
  full: number
  full_minutes: number
  peak_complete: number | null
  peak_seen: number | null
}
export type AdviceKind = 'no_plan' | 'not_applicable' | 'insufficient' | 'upgrade' | 'at_top' | 'downgrade' | 'fits'
export interface PlanAdvice {
  provider: Provider
  /** One of several accounts the advice is for; null for the provider's account in use. */
  account: string | null
  /** The plan was taken from the readings, not chosen. */
  detected: boolean
  kind: AdviceKind
  plan: string | null
  suggested: string | null
  strong: boolean
  days: number
  observed_days: number
  five_hour: WindowStats
  weekly: WindowStats
  session_ratio: number | null
  projected_five_hour: number | null
  projected_weekly_if_same_ratio: number | null
  suggested_has_no_five_hour: boolean
  monthly_delta_usd: number | null
}
/** A Claude weekly window that started again days early while one Claude account is known. */
export interface EarlyRestart {
  at_ms: number
  resets_at_ms: number
  peak_pct: number
}
export interface LimitHistoryView {
  history: { from_ms: number; to_ms: number; series: WindowSeries[]; observed_days: Record<string, number> }
  advice: PlanAdvice[]
}

export interface HourPoint {
  hour: number
  tokens: number
  cost_usd: number
  events: number
  by_tool: Record<string, number>
  cost_by_tool: Record<string, number>
  prompt_tokens: number
  cache_read: number
}
export interface DayDetail {
  date: string
  totals: Totals
  hourly: HourPoint[]
  by_tool: Group[]
  by_model: Group[]
  by_project: Group[]
  sessions: number
  first_ms: number | null
  last_ms: number | null
  /** `account` is set while a provider has more than one; then each has its own peak. */
  limit_peaks: { provider: Provider; account: string | null; limit_id: string; window: string; peak_pct: number; at_ms: number }[]
}

export interface HotkeyStatus {
  hotkey: string
  error: string | null
  desktop: boolean
}
export interface UpdateStatus {
  current: string
  configured: boolean
  checking: boolean
  last_check_ms: number | null
  last_error: string | null
  available: { version: string; notes: string | null; date: string | null } | null
  installing: boolean
  downloaded: number
  total: number | null
}

export const api = {
  appInfo: () => invoke<AppInfo>('app_info'),
  getSettings: () => invoke<Settings>('get_settings'),
  saveSettings: (settings: Settings, base?: Settings) => invoke<Settings>('save_settings', { settings, base }),
  detectSources: () => invoke<SourceInfo[]>('detect_sources'),
  scanStatus: () => invoke<ScanStatus>('scan_status'),
  rescan: () => invoke<void>('rescan'),
  parserWarnings: () => invoke<ParserWarning[]>('parser_warnings'),
  report: (period: Period, filter?: Filter) => invoke<Report>('get_report', { period, filter }),
  limits: () => invoke<LimitView[]>('get_limits'),
  accountRoutes: () => invoke<Route[]>('account_routes'),
  accounts: () => invoke<Account[]>('get_accounts'),
  sessions: (period: Period, filter?: Filter) => invoke<Sessions>('get_sessions', { period, filter }),
  sessionTimeline: (tool: Tool, sessionId: string, fromMs: number, toMs: number, filter?: Filter) =>
    invoke<SessionTimeline>('get_session_timeline', { tool, sessionId, fromMs, toMs, filter }),
  compareModels: (period: Period, filter?: Filter) => invoke<ModelCompare>('compare_models', { period, filter }),
  contextStats: (period: Period, filter?: Filter) => invoke<ContextStats>('context_stats', { period, filter }),
  timeSeries: (kind: TimeSeriesKind, fromMs: number, toMs: number, filter?: Filter, shiftDays?: number) =>
    invoke<TimeSeries>('get_time_series', { kind, fromMs, toMs, filter, shiftDays }),
  startingLoads: (period: Period, filter?: Filter) => invoke<StartingLoad[]>('starting_loads', { period, filter }),
  turnCosts: (period: Period, filter?: Filter) => invoke<Turns>('turn_costs', { period, filter }),
  experiments: () => invoke<MarkerView[]>('experiments'),
  planValue: (period?: Period) => invoke<PlanValue>('plan_value', { period }),
  saveImage: (path: string, bytes: Uint8Array) => invoke<void>('save_image', { path, bytes: Array.from(bytes) }),
  openLastImage: () => invoke<void>('open_last_image'),
  saveImages: (dir: string, images: { name: string; bytes: Uint8Array }[]) =>
    invoke<string[]>('save_images', { dir, images: images.map((i) => ({ name: i.name, bytes: Array.from(i.bytes) })) }),
  copyImage: (bytes: Uint8Array) => invoke<void>('copy_image', { bytes: Array.from(bytes) }),
  earlierTotals: (current: Period, previous: Period) => invoke<Earlier>('earlier_totals', { current, previous }),
  monthSpend: () => invoke<MonthSpend>('get_month_spend'),
  projectDetails: (period: Period, filter?: Filter) => invoke<ProjectDetails>('get_project_details', { period, filter }),
  exportReport: (from: string, to: string, path: string) => invoke<void>('export_report', { from, to, path }),
  openLastReport: () => invoke<void>('open_last_report'),
  widgetData: () => invoke<WidgetData>('get_widget_data'),
  liveCaches: () => invoke<LiveCache[]>('live_caches'),
  dropCache: (sessionId: string) => invoke<void>('drop_cache', { sessionId }),
  droppedCaches: () => invoke<LiveCache[]>('dropped_caches'),
  restoreCache: (sessionId: string) => invoke<void>('restore_cache', { sessionId }),
  cacheProjectChoices: () => invoke<ProjectChoice[]>('cache_project_choices'),
  refreshCache: (sessionId: string) => invoke<void>('refresh_cache', { sessionId }),
  setCacheAuto: (sessionId: string, on: boolean) => invoke<void>('set_cache_auto', { sessionId, on }),
  cacheRefreshInfo: () => invoke<RefreshInfo>('cache_refresh_info'),
  setCacheRefresh: (on: boolean) => invoke<RefreshInfo>('set_cache_refresh', { on }),
  limitResumeInfo: () => invoke<ResumeInfo>('limit_resume_info'),
  setLimitResume: (on: boolean) => invoke<ResumeInfo>('set_limit_resume', { on }),
  cancelLimitResume: (sessionId: string) => invoke<void>('cancel_limit_resume', { sessionId }),
  handoffInfo: () => invoke<HandoffInfo>('handoff_info'),
  setLimitHandoff: (on: boolean) => invoke<HandoffInfo>('set_limit_handoff', { on }),
  openHandoffNote: (id: string) => invoke<void>('open_handoff_note', { id }),
  setCodexHandoff: (on: boolean) => invoke<HandoffInfo>('set_codex_handoff', { on }),
  /** In the other tool than the one that wrote the note, or in Antigravity. */
  continueHandoff: (id: string, to?: 'antigravity') => invoke<void>('continue_handoff', to ? { id, to } : { id }),
  windowOpenerInfo: () => invoke<OpenerInfo>('window_opener_info'),
  openWindowNow: () => invoke<OpenerInfo>('open_window_now'),
  /** A page asked for while this window was still loading; with `shown`, says that page was shown. */
  pendingView: (shown?: number) => invoke<string | null>('pending_view', shown === undefined ? {} : { shown }),
  trayPreview: (tray: TraySettings) => invoke<TrayPreview>('tray_preview', { tray }),
  projects: () => invoke<ProjectRow[]>('list_projects'),
  projectsForSettings: () => invoke<ProjectRow[]>('list_projects_for_settings'),
  setProjectHidden: (id: number, hidden: boolean) => invoke<void>('set_project_hidden', { id, hidden }),
  models: () => invoke<string[]>('list_models'),
  pricing: () => invoke<PricingInfo>('get_pricing'),
  checkPrices: () => invoke<boolean>('check_prices'),
  savePricing: (file: PricingFile) => invoke<void>('save_pricing', { file }),
  catalogPrices: (models: string[]) => invoke<ModelPrice[]>('catalog_prices', { models }),
  resetPricing: () => invoke<void>('reset_pricing'),
  plans: () => invoke<PlansFile>('get_plans'),
  exportData: (path: string, period: Period, filter: Filter | undefined, granularity: 'events' | 'daily', format: 'csv' | 'csv_semicolon' | 'json') =>
    invoke<number>('export_data', { path, period, filter, granularity, format }),
  backup: (path: string) => invoke<void>('backup_database', { path }),
  importDb: (path: string) => invoke<{ events: number; limits: number }>('import_database', { path }),
  /** The folders it could not empty. */
  wipe: () => invoke<string[]>('wipe_all_data'),
  openDataFolder: () => invoke<void>('open_data_folder'),
  cliCommand: () => invoke<string>('cli_command'),
  openUrl: (url: string) => invoke<void>('open_url', { url }),
  openMain: () => invoke<void>('open_main'),
  setWidgetVisible: (visible: boolean) => invoke<void>('set_widget_visible', { visible }),
  widgetMenu: () => invoke<void>('widget_menu'),
  panelData: () => invoke<PanelData>('panel_data'),
  panelAction: (action: string) => invoke<void>('panel_action', { action }),
  quit: () => invoke<void>('quit_app'),
  captureStatus: () => invoke<CaptureStatus>('capture_status'),
  setCapture: (kind: CaptureKind, enabled: boolean) => invoke<string>('set_capture', { kind, enabled }),
  setReadInterval: (kind: 'claude' | 'codex' | 'antigravity', minutes: number) => invoke<Settings>('set_read_interval', { kind, minutes }),
  installCli: (kind: CaptureKind) => invoke<string>('install_cli', { kind }),
  placeWidget: (corner: string, remember = true) => invoke<void>('place_widget', { corner, remember }),
  listFonts: () => invoke<string[]>('list_fonts'),
  branches: (period: Period, filter?: Filter) => invoke<Branches>('get_branches', { period, filter }),
  agentsTools: (period: Period, filter?: Filter) => invoke<AgentsTools>('get_agents_tools', { period, filter }),
  subagentCache: (period: Period, filter?: Filter) => invoke<SubagentCache>('get_subagent_cache', { period, filter }),
  cacheMisses: (period: Period, filter?: Filter) => invoke<CacheMisses>('get_cache_misses', { period, filter }),
  tips: (period: Period, filter?: Filter) => invoke<Tips>('get_tips', { period, filter }),
  limitHistory: (days?: number) => invoke<LimitHistoryView>('get_limit_history', { days }),
  earlyRestart: () => invoke<EarlyRestart | null>('early_restart'),
  dayDetail: (date: string, filter?: Filter) => invoke<DayDetail>('get_day_detail', { date, filter }),
  hotkeyStatus: () => invoke<HotkeyStatus>('hotkey_status'),
  setHotkey: (hotkey: string) => invoke<HotkeyStatus>('set_hotkey', { hotkey }),
  updateStatus: () => invoke<UpdateStatus>('update_status'),
  checkUpdate: () => invoke<UpdateStatus>('check_update'),
  installUpdate: () => invoke<void>('install_update'),
  testNotification: () => invoke<'shown' | 'denied' | 'failed'>('test_notification'),
}

export function on<T>(event: string, cb: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => cb(e.payload))
}
