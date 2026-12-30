// Dev-only IPC mock for running the UI in a plain browser; never in production builds (see main.ts).
import { emit } from '@tauri-apps/api/event'
import { mockIPC } from '@tauri-apps/api/mocks'
import plansJson from '../../../config/plans.json'
import type { DayPoint, Filter, Group, HourPoint, LimitView, Period, Provider, Report, Settings, Tip, Totals, PanelModule, TimelineRequest, TrayItem, TraySettings } from './api'

const scenario = new URLSearchParams(location.search)
let claudeMode = scenario.get('claude')
let codexMissing = scenario.get('codex') === 'missing'
let codexOut = scenario.get('codex') === 'nologin'
let agyOut = scenario.get('agy') === 'nologin'
let agyMissing = scenario.get('agy') === 'missing'
// Claude's week full while its five hours are untouched
const weekFull = scenario.get('weekfull') === '1'
// every limit read fresh and in range, as on a typical day (README screenshots)
const showcase = scenario.get('showcase') === '1'
// ?opencode=missing: OpenCode not installed
const ocMissing = scenario.get('opencode') === 'missing'
// ?onboarding=1&onb=loading | none | error | cloud | savefail: the first setup while it looks, with nothing found,
// when looking fails, with Cowork only in the cloud, and when its settings cannot be saved
const onb = scenario.get('onb')
// ?platform=macos | linux: the pages as they look there
const platform = scenario.get('platform') ?? 'windows'
// ?accounts=2: two Codex and two Claude accounts, the second one in use, plus requests of no known account
const twoAccounts = scenario.get('accounts') === '2'
// ?timeline=parallel: four subagents working at once, then a long pause and a cache written again
const parallelTimeline = scenario.get('timeline') === 'parallel'
// ?early=1: a Claude week that started again days early (another account's limit)
const early = scenario.get('early') === '1'
// ?fable=none: a Claude account whose answer has no Fable week; ?fable=on: its widget item turned on
const fableNone = scenario.get('fable') === 'none'
const fableOn = scenario.get('fable') === 'on'
// `?long=1`: long conversation, project and branch names, to check that nothing overflows
const longNames = scenario.get('long') === '1'
const ACCOUNT_A = '3f9c1a7e52b0d846'
const ACCOUNT_B = 'b71e04c9a3d25f18'
const CLAUDE_A = '5d2e8a14c07b9f63'
const CLAUDE_B = 'e81b4f06a39c2d75'

let seed = 7
const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647)

const settings: Settings = {
  onboarded: new URLSearchParams(location.search).get('onboarding') !== '1',
  language: (new URLSearchParams(location.search).get('lang') as 'tr' | 'en') ?? 'system',
  theme: (new URLSearchParams(location.search).get('theme') as 'light' | 'dark') ?? 'system',
  accent: 'app',
  enabled_sources: ['claude_code', 'cowork', 'claude_desktop', 'codex', 'antigravity', ...(ocMissing ? [] : ['opencode' as const])],
  known_sources: ['claude_code', 'cowork', 'claude_desktop', 'codex', 'chatgpt_desktop', 'antigravity', 'opencode'],
  extra_paths: { claude_config_dirs: [], codex_homes: [] },
  plans: { anthropic: 'max5x', openai: 'plus', google: 'pro' },
  thresholds: [],
  hide_project_names: false,
  currency: 'USD',
  fx_rate: 1,
  monthly_budget_usd: 0,
  project_budgets: {},
  widget: {
    visible: true, opacity: showcase ? 1 : 0.85, size: 'm', scale: 1, x: null, y: null, points: false, anchor: 'bottom-right', auto_hide_fullscreen: true, layout: 'horizontal',
    items: (['primary', 'cost', 'limit_five_hour', 'limit_seven_day', 'limit_seven_day_fable', 'opencode', 'tools', 'week_tokens', 'week_cost', 'month_cost', 'updated'] as const).map((k) => ({ kind: k, enabled: ['primary', 'cost', 'limit_five_hour', 'limit_seven_day', 'opencode'].includes(k) || (fableOn && k === 'limit_seven_day_fable') })),
    providers: [], provider_order: ['anthropic', 'google', 'openai'], antigravity_pool: 'fullest', accounts: twoAccounts ? [ACCOUNT_A, CLAUDE_A] : [], primary_period: 'today', primary_metric: 'tokens', limit_style: 'ring', theme: 'system', accent: '', corner_radius: 14,
    border: true, shadow: false, show_labels: true, show_icons: false, show_reset_time: false, warn_at: 70, high_at: 90, always_on_top: true, lock_position: false, click_action: 'open_dashboard',
    font_family: '', text_scale: 1, number_scale: 1, number_weight: 700, tabular_nums: true, hotkey: 'Ctrl+Alt+Shift+W',
  },
  capture: { codex_poll: true, codex_poll_minutes: 5, codex_path: '', statusline: false, otel: false, otel_port: 43180, claude_poll: true, claude_poll_minutes: 5, claude_path: '', antigravity_poll: true, antigravity_poll_minutes: 5, antigravity_path: '' },
  autostart: false,
  show_in_dock: true,
  notify: { enabled: true, early: 'warn', full: true, reset: true, five_hour: true, seven_day: true, budget: true, sign_in: true, route: true, cache: false, resume: true, handoff: true, unused: true },
  allow_config_updates: false,
  primary_metric: 'tokens',
  dismissed_unpriced: [],
  limit_display: 'used',
  plan_prices: showcase ? { google: 19.99 } : {},
  weekly_report_auto: false,
  weekly_report_dir: '',
  tray: {
    show_percent: true,
    mark: 'number',
    tool_color: false,
    limit: 'auto',
    title: false,
    items: trayDefaults(),
    label: 'short',
    value: 'app',
    reset: 'none',
    style: 'percent',
    separator: ' · ',
    prefix: '',
    suffix: '',
    warn_mark: true,
    hide_icon: false,
  },
  panel: {
    value: 'app',
    modules: [
      pm({ kind: 'provider', provider: 'anthropic', size: 'm', style: 'ring' }),
      pm({ kind: 'provider', provider: 'openai', size: 'm', style: 'ring' }),
      pm({ kind: 'usage', period: 'today', size: 'w' }),
      ...(showcase ? [pm({ kind: 'usage', provider: 'opencode', period: 'today', size: 'w' }), pm({ kind: 'caches', size: scenario.get('cachetile') === 't' ? 't' : 'l' })] : []),
      pm({ kind: 'forecast', provider: 'anthropic', window: 'five_hour', size: showcase ? 'l' : 'w' }),
      ...['open', 'widget', 'rescan', 'settings'].map((action) => pm({ kind: 'action', action, size: 's' })),
    ],
  },
  update_check: true,
  price_updates: true,
  account_router: true,
  router_page: true,
  cache_timer: true,
  cache_widget: true,
  cache_menubar: true,
  cache_statusline: false,
  statusline_cost: false,
  cache_projects: 'all' as 'all' | 'picked',
  cache_picked: [] as string[],
  cache_auto: showcase,
  cache_lead: 2 as 1 | 2 | 5,
  limit_resume: scenario.get('resume') === '1',
  limit_handoff: scenario.get('handoff') === '1',
  codex_handoff: scenario.get('handoff') === '1',
  window_opener: { enabled: scenario.get('opener') === '1', minute: 360, days: [1, 2, 3, 4, 5] },
  markers: [
    { id: 'm1', at_ms: new Date().setHours(0, 0, 0, 0) - 9 * 86_400_000, label: scenario.get('lang') === 'en' ? 'Shortened CLAUDE.md' : 'CLAUDE.md kısaltıldı', project_id: 3 as number | null, project_path: null as string | null, tool: 'claude_code' as string | null, days: 7 },
    { id: 'm2', at_ms: new Date().setHours(0, 0, 0, 0) - 2 * 86_400_000, label: scenario.get('lang') === 'en' ? 'Added a new MCP server' : 'Yeni MCP sunucusu eklendi', project_id: null as number | null, project_path: null as string | null, tool: null as string | null, days: 7 },
  ],
  provider_colors: {},
  tint_icons: false,
  show_icons: true,
  account_names: accountNames(),
  account_plans: {},
  account_prices: {},
  renewal_days: {},
  cards: { theme: 'navy', accent: 'theme', format: 'story', hide: [] },
}

// showcase names every account; otherwise one name sits next to the placeholders
function accountNames(): Record<string, string> {
  if (!twoAccounts) return {}
  if (!showcase) return { [ACCOUNT_A]: 'İş' }
  return scenario.get('lang') === 'en'
    ? { [CLAUDE_A]: 'Personal', [CLAUDE_B]: 'Team', [ACCOUNT_A]: 'Work', [ACCOUNT_B]: 'Personal' }
    : { [CLAUDE_A]: 'Kişisel', [CLAUDE_B]: 'Ekip', [ACCOUNT_A]: 'İş', [ACCOUNT_B]: 'Kişisel' }
}

const day = 864e5
const models = [
  ['claude-opus-5', 'claude_code', 0.48, 5, 25, 0.5],
  ['gpt-5.6-sol', 'codex', 0.2, 4, 20, 0.4],
  ['claude-sonnet-5', 'claude_code', 0.12, 2, 10, 0.2],
  ['claude-opus-5-5', 'claude_code', 0.08, 4, 20, 0.2],
  ['gpt-5.6-terra', 'codex', 0.04, 2, 12, 0.2],
  ['codex-auto-review', 'codex', 0.01, 0, 0, 0],
  ['gemini-3.8-flash', 'antigravity', 0.05, 0.75, 3.75, 0.075],
  ['claude-sonnet-4-5', 'opencode', 0.015, 3, 15, 0.3],
  ['big-pickle', 'opencode', 0.005, 0, 0, 0],
] as const
const projects = ['demo-app', 'website', 'notes', 'data-pipeline', 'mobile-client']
const hiddenProjects = new Set([5])

function totals(tokens: number, cost: number, unpriced = false): Totals {
  const input = Math.round(tokens * 0.004)
  const output = Math.round(tokens * 0.006)
  const cw = Math.round(tokens * 0.04)
  const cr = tokens - input - output - cw
  return {
    events: Math.max(1, Math.round(tokens / 120000)),
    tokens: { input, output, cache_read: cr, cache_write: cw, cache_write_1h: cw, reasoning: Math.round(output * 0.3) },
    total_tokens: tokens,
    cost: { input: cost * 0.02, output: cost * 0.12, cache_read: cost * 0.6, cache_write: cost * 0.26, web_search: 0 },
    cost_usd: unpriced ? 0 : cost,
    unpriced_events: unpriced ? 3 : 0,
    unpriced_tokens: unpriced ? tokens : 0,
    cache_savings_usd: unpriced ? 0 : cost * 0.9,
    cache_read_with_writes: Math.round(cr * 0.9),
    cache_write_with_reads: Math.round(cw * 0.9),
  }
}

function rangeDays(p: Period): number {
  return { today: 1, days7: 7, month1: 30, months3: 91, months6: 182, year1: 365, all: 104, custom: 14 }[p.kind]
}

function report(p: Period): Report {
  seed = 11
  const end = p.kind === 'custom' ? new Date(p.to + 'T00:00:00') : new Date()
  end.setHours(0, 0, 0, 0)
  const n = p.kind === 'custom' ? Math.round((end.getTime() - new Date(p.from + 'T00:00:00').getTime()) / day) + 1 : rangeDays(p)
  const daily: DayPoint[] = []
  for (let i = n - 1; i >= 0; i--) {
    const d = new Date(end.getFullYear(), end.getMonth(), end.getDate() - i)
    const active = d.getTime() <= Date.now() && (rnd() > 0.35 || i === 0)
    const cc = active ? Math.round(2e6 + rnd() * 30e6) : 0
    const cx = active && rnd() > 0.5 ? Math.round(rnd() * 8e6) : 0
    const ag = active && i % 3 === 0 ? Math.round(1e6 + rnd() * 3e6) : 0
    const oc = !ocMissing && active && i % 4 === 1 ? Math.round(5e5 + rnd() * 2e6) : 0
    const all = cc + cx + ag + oc
    daily.push({
      date: `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`,
      tokens: all,
      cost_usd: cc * 0.75e-6 + cx * 0.6e-6 + ag * 0.15e-6 + oc * 0.5e-6,
      events: Math.round(all / 120000),
      by_tool: { ...(cc ? { claude_code: cc } : {}), ...(cx ? { codex: cx } : {}), ...(ag ? { antigravity: ag } : {}), ...(oc ? { opencode: oc } : {}) },
      cost_by_tool: { ...(cc ? { claude_code: cc * 0.75e-6 } : {}), ...(cx ? { codex: cx * 0.6e-6 } : {}), ...(ag ? { antigravity: ag * 0.15e-6 } : {}), ...(oc ? { opencode: oc * 0.5e-6 } : {}) },
      prompt_tokens: Math.round(all * 0.99),
      cache_read: Math.round(all * (0.85 + rnd() * 0.12)),
      cache_write: Math.round((cc + cx) * 0.04),
      cache_savings_usd: all * 0.6e-6,
    })
  }
  const total = daily.reduce((a, d) => a + d.tokens, 0)
  const cost = daily.reduce((a, d) => a + d.cost_usd, 0)
  const cc = daily.reduce((a, d) => a + (d.by_tool.claude_code ?? 0), 0)
  const ag = daily.reduce((a, d) => a + (d.by_tool.antigravity ?? 0), 0)
  const oc = daily.reduce((a, d) => a + (d.by_tool.opencode ?? 0), 0)
  const g = (key: string, label: string, share: number, unpriced = false): Group => ({ key, label, hidden: false, totals: totals(Math.round(total * share), cost * share, unpriced) })
  const heat = Array.from({ length: 7 }, (_, d) => Array.from({ length: 24 }, (_, h) => (h > 8 && h < 23 ? Math.round(rnd() * 4e6 * (d < 5 ? 1 : 0.4)) : 0)))
  const heatCost = heat.map((row) => row.map((v) => +(v * (cost / Math.max(1, total))).toFixed(4)))
  const heatEvents = heat.map((row) => row.map((v) => Math.max(0, Math.round(v / 55_000))))
  const rangeFrom = end.getTime() - (n - 1) * day
  const previousFrom = rangeFrom - n * day
  const localYmd = (ms: number) => {
    const dt = new Date(ms)
    return `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, '0')}-${String(dt.getDate()).padStart(2, '0')}`
  }
  const scaleMap = (m: Record<string, number>, f: number, round: boolean) =>
    Object.fromEntries(Object.entries(m).map(([k, v]) => [k, round ? Math.round(v * f) : +(v * f).toFixed(4)]))
  const previousSeries =
    n === 1
      ? mockHours(daily[0]).map((h, idx) => {
          const f = 0.72 + ((idx * 17) % 35) / 100
          return {
            date: localYmd(previousFrom),
            tokens: Math.round(h.tokens * f),
            cost_usd: +(h.cost_usd * f).toFixed(4),
            by_tool: scaleMap(h.by_tool, f, true),
            cost_by_tool: scaleMap(h.cost_by_tool, f, false),
          }
        })
      : daily.map((d, idx) => {
          const f = 0.75 + ((idx * 19) % 30) / 100
          return {
            date: localYmd(previousFrom + idx * day),
            tokens: Math.round(d.tokens * f),
            cost_usd: +(d.cost_usd * f).toFixed(4),
            by_tool: scaleMap(d.by_tool, f, true),
            cost_by_tool: scaleMap(d.cost_by_tool, f, false),
          }
        })
  return {
    range: { from_ms: rangeFrom, to_ms: end.getTime() + day },
    totals: { ...totals(total, cost), unpriced_events: 3, unpriced_tokens: Math.round(total * 0.01) },
    previous: totals(Math.round(total * 0.82), cost * 0.85),
    previous_from_ms: previousFrom,
    previous_series: previousSeries,
    by_tool: [g('claude_code', 'claude_code', cc / total), g('codex', 'codex', 1 - (cc + ag + oc) / total), ...(ag ? [g('antigravity', 'antigravity', ag / total)] : []), ...(oc ? [g('opencode', 'opencode', oc / total)] : [])],
    by_client: [g('claude_code:claude-desktop', 'claude-desktop', 0.57), g('claude_code:cowork', 'cowork', 0.14), g('codex:Codex Desktop', 'Codex Desktop', 0.21), g('antigravity:antigravity_ide', 'antigravity_ide', 0.04), g('antigravity:antigravity_cli', 'antigravity_cli', 0.02), ...(ocMissing ? [] : [g('opencode:openrouter', 'openrouter', 0.008), g('opencode:github-copilot', 'github-copilot', 0.005), g('opencode:opencode', 'opencode', 0.004, true), g('opencode:anthropic', 'anthropic', 0.002), g('opencode:amazon-bedrock', 'amazon-bedrock', 0.001)])],
    by_model: models.filter(([, t]) => !(ocMissing && t === 'opencode')).map(([m, , s]) => g(m, m, s, m === 'codex-auto-review' || m === 'big-pickle')),
    by_effort: (
      [
        ['claude-opus-5-5', [['max', 0.58], ['xhigh', 0.31], ['medium', 0.08], [null, 0.03]]],
        ['claude-sonnet-5', [['medium', 1]]],
        ['gpt-5.6-terra', [['high', 0.7], ['low', 0.3]]],
      ] as [string, [string | null, number][]][]
    ).flatMap(([m, parts]) => {
      const share = models.find(([id]) => id === m)?.[2] ?? 0
      return parts.map(([effort, p]) => ({ model: m, effort, totals: totals(Math.round(total * share * p), cost * share * p) }))
    }),
    // masked as the app masks them: a hidden project has no name
    by_project: projects.map((p, i) => {
      const hidden = i === 4 || settings.hide_project_names
      return { ...g(String(i + 1), hidden ? '' : p, [0.4, 0.25, 0.15, 0.12, 0.08][i]), hidden }
    }),
    daily,
    hourly: n === 1 ? mockHours(daily[0]) : [],
    heatmap: heat,
    heatmap_cost: heatCost,
    heatmap_events: heatEvents,
    peak_day: daily.reduce((a, b) => (b.tokens > a.tokens ? b : a)),
    peak_hour: 15,
    peak_weekday: 2,
    days_in_range: n,
    active_days: daily.filter((d) => d.events > 0).length,
    avg_daily_tokens: total / n,
    avg_daily_cost: cost / n,
    unpriced_models: ocMissing ? ['codex-auto-review'] : ['codex-auto-review', 'big-pickle'],
    catalog_models: ocMissing ? [] : ['deepseek-chat'],
    by_accuracy: { exact: 1200 },
  }
}

function mockAccounts() {
  if (!twoAccounts) return []
  const now = Date.now()
  const day = 864e5
  return [
    { provider: 'anthropic', id: CLAUDE_A, first_ms: now - 60 * day, last_ms: now - 3 * day, requests: 21400, active: false, read_plan: 'pro' },
    { provider: 'anthropic', id: CLAUDE_B, first_ms: now - 9 * day, last_ms: now - 5 * 60000, requests: 6830, active: true, read_plan: 'max' },
    { provider: 'anthropic', id: null, first_ms: now - 70 * day, last_ms: now - 10 * day, requests: 920, active: false, read_plan: null },
    { provider: 'openai', id: ACCOUNT_A, first_ms: now - 40 * day, last_ms: now - 2 * 3600e3, requests: 4180, active: false, read_plan: 'plus' },
    { provider: 'openai', id: ACCOUNT_B, first_ms: now - 12 * day, last_ms: now - 20 * 60000, requests: 1260, active: true, read_plan: 'plus' },
    { provider: 'openai', id: null, first_ms: now - 52 * day, last_ms: now - 41 * day, requests: 312, active: false, read_plan: null },
  ]
}

const knownAccounts = () => mockAccounts().flatMap((a) => (a.id ? [{ provider: a.provider, id: a.id }] : []))

/** With two accounts the one read last (B) leads; A, whose week is nearly used, follows. */
function withAccounts(all: LimitView[]): LimitView[] {
  if (!twoAccounts) return all
  const now = Date.now()
  const split = (provider: 'openai' | 'anthropic', a: string, b: string) => {
    const mine = all.filter((l) => l.provider === provider).map((l) => ({ ...l, account: b }))
    const other = mine.map((l) =>
      l.window === 'five_hour'
        ? { ...l, account: a, active: false, used_pct: 100, state: 'reset' as const, resets_at: Math.round(now / 1000 - 1800), observed_ms: now - 2 * 3600e3, forecast: null, usage_since: totals(0, 0), window_usage: totals(0, 0), projects: [], unlogged_pct: null }
        : { ...l, account: a, active: false, used_pct: 96, state: 'fresh' as const, resets_at: Math.round(now / 1000 + 1.4 * 86400), observed_ms: now - 2 * 3600e3, window_start_ms: now - 5.6 * 86400e3, window_usage: totals(88e6, 41.2), forecast: null, projects: l.projects.map((p, i) => ({ ...p, share: [0.48, 0.3, 0.14][i], estimated_pct: [46.1, 28.8, 13.4][i] })), unlogged_pct: null },
    )
    return [...mine, ...other]
  }
  const order = (x: LimitView, y: LimitView) => (x.provider === y.provider ? 0 : x.provider < y.provider ? -1 : 1)
  return [...all.filter((l) => l.provider !== 'openai' && l.provider !== 'anthropic'), ...split('openai', ACCOUNT_A, ACCOUNT_B), ...split('anthropic', CLAUDE_A, CLAUDE_B)].sort(order)
}

function limits(): LimitView[] {
  const all = withAccounts(allLimits())
  return all.filter((l) => !(claudeMode && l.provider === 'anthropic') && !((agyMissing || agyOut) && l.provider === 'google') && !(codexOut && l.provider === 'openai'))
}

function allLimits(): LimitView[] {
  const now = Date.now()
  const share = (p: string, s: number, used: number | null) => ({ project_id: projects.indexOf(p) + 1, name: p, hidden: false, totals: totals(Math.round(s * 5e7), s * 30), share: s, estimated_pct: used === null ? null : used * s, unknown_account: false })
  const all: LimitView[] = ([
    { provider: 'anthropic', limit_id: '', window: 'five_hour', window_minutes: 300, used_pct: 46, resets_at: Math.round(now / 1000 + 2.3 * 3600), observed_ms: now - 192 * 60000, source: 'cowork_audit', status: 'allowed', plan: null, accuracy: 'exact', state: 'behind', window_start_ms: now - 2.7 * 3600e3, window_usage: totals(41e6, 31.2), usage_since: totals(190e6, 65.9), forecast: null, projects: [share('demo-app', 0.62, 46), share('notes', 0.38, 46)] },
    { provider: 'anthropic', limit_id: '', window: 'seven_day', window_minutes: 10080, used_pct: 73, resets_at: Math.round(now / 1000 + 2.6 * 86400), observed_ms: now - 4 * 60000, source: 'cowork_audit', status: 'allowed_warning', plan: null, accuracy: 'exact', state: 'fresh', window_start_ms: now - 4.4 * 86400e3, window_usage: totals(612e6, 402.5), usage_since: totals(0, 0), forecast: { kind: 'fills', rate_per_hour: 0.9, fills_at_ms: now + 30 * 3600e3, at_reset_pct: null, basis_minutes: 5760 }, projects: [share('demo-app', 0.42, 73), share('website', 0.26, 73), share('notes', 0.17, 73)], unlogged_pct: 10.95 },
    ...(fableNone ? [] : [{ provider: 'anthropic', limit_id: '', window: 'seven_day_fable', window_minutes: 10080, used_pct: 38, resets_at: Math.round(now / 1000 + 2.6 * 86400), observed_ms: now - 4 * 60000, source: 'claude_code_usage', status: null, plan: null, accuracy: 'captured', state: 'fresh', window_start_ms: now - 4.4 * 86400e3, window_usage: totals(208e6, 151.4), usage_since: totals(0, 0), forecast: { kind: 'safe', rate_per_hour: 0.35, fills_at_ms: null, at_reset_pct: 60, basis_minutes: 5760 }, projects: [share('demo-app', 0.71, 38), share('notes', 0.29, 38)] }]),
    { provider: 'openai', limit_id: 'codex', window: 'five_hour', window_minutes: 300, used_pct: 12, resets_at: Math.round(now / 1000 + 4 * 3600), observed_ms: now - 20 * 60000, source: 'codex_rollout', status: null, plan: 'plus', accuracy: 'exact', state: 'fresh', window_start_ms: now - 3600e3, window_usage: totals(5e6, 3.1), usage_since: totals(0, 0), forecast: { kind: 'safe', rate_per_hour: 4.2, fills_at_ms: null, at_reset_pct: 29, basis_minutes: 60 }, projects: [share('data-pipeline', 1, 12)] },
    { provider: 'openai', limit_id: 'codex', window: 'seven_day', window_minutes: 10080, used_pct: 31, resets_at: null, observed_ms: now - 9 * 86400e3, source: 'codex_rollout', status: null, plan: 'plus', accuracy: 'exact', state: 'reset', window_start_ms: now - 7 * 86400e3, window_usage: totals(0, 0), usage_since: totals(0, 0), forecast: null, projects: [] },
    { provider: 'google', limit_id: 'gemini', window: 'five_hour', window_minutes: 300, used_pct: 18, resets_at: Math.round(now / 1000 + 3.1 * 3600), observed_ms: now - 90000, source: 'antigravity_cli_usage', status: null, plan: null, accuracy: 'captured', state: 'fresh', window_start_ms: now - 1.9 * 3600e3, window_usage: totals(2.4e6, 0.6), usage_since: totals(0, 0), forecast: { kind: 'safe', rate_per_hour: 6.1, fills_at_ms: null, at_reset_pct: 37, basis_minutes: 114 }, projects: [share('website', 1, 18)] },
    { provider: 'google', limit_id: 'gemini', window: 'seven_day', window_minutes: 10080, used_pct: 9, resets_at: Math.round(now / 1000 + 4.2 * 86400), observed_ms: now - 90000, source: 'antigravity_cli_usage', status: null, plan: null, accuracy: 'captured', state: 'fresh', window_start_ms: now - 2.8 * 86400e3, window_usage: totals(9e6, 2.1), usage_since: totals(0, 0), forecast: null, projects: [share('website', 1, 9)] },
    { provider: 'google', limit_id: '3p', window: 'five_hour', window_minutes: 300, used_pct: 0, resets_at: Math.round(now / 1000 + 5 * 3600), observed_ms: now - 90000, source: 'antigravity_cli_usage', status: null, plan: null, accuracy: 'captured', state: 'fresh', window_start_ms: now, window_usage: totals(0, 0), usage_since: totals(0, 0), forecast: null, projects: [] },
  ] as (Omit<LimitView, 'account' | 'active' | 'unlogged_pct' | 'blocked' | 'local_usage'> & Partial<Pick<LimitView, 'unlogged_pct'>>)[]).map((l) => ({ unlogged_pct: null, ...l, account: null, active: true, blocked: false, local_usage: true }))
  if (weekFull)
    return all.map((l) =>
      l.provider !== 'anthropic'
        ? l
        : l.window === 'seven_day'
          ? { ...l, used_pct: 100, state: 'fresh', resets_at: Math.round(now / 1000 + 4.5 * 3600), observed_ms: now - 60000, forecast: null }
          : l.window === 'five_hour'
            ? { ...l, used_pct: 0, state: 'fresh', resets_at: null, observed_ms: now - 60000, forecast: null, blocked: true }
            : l,
    )
  if (!showcase) return all
  return all.map((l) => {
    if (l.provider === 'anthropic' && l.window === 'five_hour')
      return { ...l, observed_ms: now - 3 * 60000, state: 'fresh', usage_since: totals(0, 0), forecast: { ...all[2].forecast!, rate_per_hour: 17, at_reset_pct: 85 } }
    if (l.provider === 'openai' && l.window === 'seven_day')
      return { ...l, resets_at: Math.round(now / 1000 + 3.2 * 86400), observed_ms: now - 20 * 60000, state: 'fresh', window_start_ms: now - 3.8 * 86400e3, window_usage: totals(52e6, 13.3), forecast: { ...all[2].forecast!, rate_per_hour: 0.3, at_reset_pct: 56 }, projects: [share('website', 0.58, 31), share('data-pipeline', 0.42, 31)] }
    return l
  })
}

/** A working session: context grows, a pause lets the cache lapse, a subagent runs, the context is compacted. */
function mockParallelTimeline(from: number) {
  const requests: TimelineRequest[] = []
  const pauseMs = (2 * 60 + 55) * 60e3
  const push = (ts: number, context: number, thread: string | null, rewritten = 0) => {
    const write = rewritten ? Math.round(context * 0.9) : 2_000
    const read = Math.max(0, context - write - 300)
    requests.push({ ts_ms: ts, model: 'claude-fable-5-2', agent: thread ? 'general-purpose' : null, thread, context, input: 300, cache_read: read, cache_write: write, output: 800, cost_usd: (read * 0.2 + write * 10 + 300 * 8 + 800 * 40) / 1e6, rewritten, rewrite_extra_usd: rewritten ? rewritten * 9.8e-6 : null, pause_ms: rewritten ? pauseMs : null, compacted: false, compacted_from: null })
  }
  let ts = from
  for (let i = 0; i < 6; i++) push((ts += 9_000), 90_000 + i * 2_000, null)
  for (let i = 0; i < 200; i++) {
    const k = i % 4
    const thread = i % 17 === 0 || (k === 3 && i > 120) ? null : `t${k + 1}`
    push((ts += 5_500), 40_000 + i * 1_050 + k * 4_000, thread)
  }
  push((ts += pauseMs), 160_000, null, 150_000)
  for (let i = 0; i < 14; i++) push((ts += 8_000), 165_000 + i * 6_000, null)
  const names = ['Read', 'Edit', 'Bash', 'Grep']
  const calls = requests.filter((_, i) => i % 2 === 0).map((r, k) => ({ ts_ms: r.ts_ms + 2_000, name: names[k % 4], agent: r.agent, failed: k % 23 === 7 ? true : false }))
  return { requests, calls, calls_hidden: false }
}

function mockTimeline(from: number, to: number) {
  if (parallelTimeline) return mockParallelTimeline(from)
  const n = 46
  const span = Math.max(to - from, 40 * 60e3)
  const requests: TimelineRequest[] = []
  let ctx = 24_000
  for (let i = 0; i < n; i++) {
    const pause = i >= 18 ? 12 * 60e3 : 0
    const ts = from + (i / n) * (span - 12 * 60e3) + pause
    const agent = i >= 26 && i < 31 ? 'general-purpose' : null
    const compacted = i === 38
    const prevCtx = ctx
    if (compacted) ctx = 31_000
    const context = agent ? 9_000 + (i - 26) * 2_500 : ctx
    const rebuilt = i === 18
    const write = rebuilt ? Math.round(context * 0.86) : agent && i === 26 ? context : Math.round(3_000 + (i % 3) * 900)
    const read = Math.max(0, context - write - 400)
    requests.push({ ts_ms: ts, model: 'claude-opus-5-5', agent, thread: agent ? 'a1' : null, context, input: 400, cache_read: read, cache_write: write, output: 600 + (i % 5) * 300, cost_usd: (read * 0.5 + write * 6.25 + 400 * 5 + 900 * 25) / 1e6, rewritten: rebuilt ? Math.round(context * 0.8) : 0, rewrite_extra_usd: rebuilt ? Math.round(context * 0.8) * 5.75e-6 : null, pause_ms: rebuilt ? 12 * 60e3 : null, compacted, compacted_from: compacted ? prevCtx : null })
    if (!agent) ctx += 2_400 + (i % 4) * 900
  }
  const names = ['Read', 'Edit', 'Bash', 'Grep', 'Bash', 'Read']
  const calls = Array.from({ length: 70 }, (_, k) => {
    const r = requests[Math.min(n - 1, Math.floor((k / 70) * n))]
    return { ts_ms: r.ts_ms + 4_000, name: names[k % names.length], agent: r.agent, failed: k % 17 === 5 ? true : k % 9 === 0 ? null : false }
  })
  return { requests, calls, calls_hidden: false }
}

function mockSessions() {
  const now = Date.now()
  const models = [['claude-opus-5-5', 'claude_code'], ['claude-sonnet-5', 'claude_code'], ['gpt-5.6-terra', 'codex'], ['claude-sonnet-4-5', 'opencode']] as const
  const ocClients = ['openrouter', 'github-copilot', 'opencode', 'anthropic']
  const sessions = Array.from({ length: 24 }, (_, i) => {
    const [model, tool] = models[ocMissing ? i % 3 : i % 4]
    const tok = Math.round(2e6 + ((i * 7919) % 13) * 3.1e6)
    const cost = tok / 1e6 * (tool === 'codex' ? 0.6 : 0.9)
    const start = now - i * 5.3 * 3600e3
    return {
      session_id: `${(0x1a2b3c4d + i * 7777).toString(16)}-4e5f-6789-abcd-${(i * 99991).toString(16).padStart(12, '0')}`,
      tool, client: tool === 'codex' ? 'Codex Desktop' : tool === 'opencode' ? ocClients[(i >> 2) % 4] : 'claude-desktop',
      project_id: (i % 5) + 1, project: projects[i % 5], hidden: i % 5 === 4,
      started_ms: start, ended_ms: start + (12 + (i * 37) % 160) * 60000,
      totals: { ...totals(tok, cost), events: 20 + (i * 13) % 140 },
      models: tool === 'opencode' && ocClients[(i >> 2) % 4] === 'opencode'
        ? [{ model: 'big-pickle', events: 20 + (i * 13) % 140, total_tokens: tok, cost_usd: 0, unpriced: true }]
        : [{
            model, events: 20 + (i * 13) % 140, total_tokens: tok, cost_usd: cost, unpriced: false,
            efforts: (tool === 'opencode' ? [[null, 20 + (i * 13) % 140]] : i % 3 === 0 ? [['max', 12 + (i * 13) % 140], ['xhigh', 8]] : [['high', 20 + (i * 13) % 140]]) as [string | null, number][],
          }],
      max_context: 40_000 + ((i * 7) % 11) * 31_000, avg_context: 30_000 + ((i * 5) % 9) * 14_000,
    }
  })
  return { sessions, events_without_session: 3 }
}

function mockMisses() {
  const now = Date.now()
  const hide = settings.hide_project_names
  const ev = (minAgo: number, session_id: string, branch: string | null, model: string, misses: number, rebuilds: number, recached: number, causes: string[]) => ({
    ts_ms: now - minAgo * 60e3, session_id, branch: hide ? null : branch, model, misses, rebuilds, recached_tokens: recached, causes,
  })
  const project = (project_id: number, name: string, cause: string | null, events: ReturnType<typeof ev>[]) => {
    const misses = events.reduce((n, e) => n + e.misses, 0)
    const missed = events.filter((e) => e.misses)
    return {
      project_id, project: hide ? '' : name, hidden: hide, misses, rebuilds: events.reduce((n, e) => n + e.rebuilds, 0),
      recached_tokens: events.reduce((n, e) => n + e.recached_tokens, 0),
      last_ms: Math.max(...(missed.length ? missed : events).map((e) => e.ts_ms)), cause, events, more: 0,
    }
  }
  const projects = [
    project(3, 'website', 'ttl_expired_5m', [ev(180, 'c-web', 'main', 'claude-opus-5-5', 2, 0, 284_000, ['ttl_expired_5m']), ev(27 * 60, 'c-web', 'main', 'claude-opus-5-5', 1, 0, 140_000, ['tools_changed', 'system_prompt_changed'])]),
    project(1, 'notes', 'ttl_expired_5m', [ev(12, 'c-notes', null, 'claude-sonnet-5-5', 1, 0, 64_000, ['ttl_expired_5m']), ev(26 * 60, 'c-notes', null, 'claude-sonnet-5-5', 1, 0, 61_000, ['ttl_expired_5m']), ev(74 * 60, 'c-notes', null, 'claude-sonnet-5-5', 0, 1, 0, [])]),
    project(4, 'data-pipeline', 'likely_server_side', [ev(50 * 60, 'c-api', 'feature/etl', 'claude-opus-5-5', 1, 0, 512_000, ['likely_server_side']), ev(51 * 60, 'c-api', 'feature/etl', 'claude-opus-5-5', 1, 0, 391_000, [])]),
    project(2, 'demo-app', 'tools_changed', [ev(48, 'c-demo', 'cache-refresh', 'claude-opus-5-5', 1, 0, 388_000, ['tools_changed']), ev(95, 'c-demo', 'cache-refresh', 'claude-opus-5-5', 0, 1, 0, [])]),
  ]
  const events = projects.flatMap((p) => p.events)
  const day = (ms: number) => { const d = new Date(ms); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}` }
  const days = new Map<string, { date: string; causes: Map<string, number>; undetermined: number }>()
  for (const e of events.filter((e) => e.misses)) {
    const d = days.get(day(e.ts_ms)) ?? { date: day(e.ts_ms), causes: new Map(), undetermined: 0 }
    if (!e.causes.length) d.undetermined += e.misses
    for (const c of e.causes) d.causes.set(c, (d.causes.get(c) ?? 0) + e.misses)
    days.set(d.date, d)
  }
  const count = (c: string) => events.filter((e) => e.causes.includes(c)).reduce((n, e) => n + e.misses, 0)
  return {
    reported: true,
    sessions: 4,
    misses: events.reduce((n, e) => n + e.misses, 0),
    rebuilds: events.reduce((n, e) => n + e.rebuilds, 0),
    recached_tokens: events.reduce((n, e) => n + e.recached_tokens, 0),
    extra_usd: events.reduce((n, e) => n + e.recached_tokens, 0) * 9.5e-6,
    extra_unknown: null,
    cost_usd: 214.8,
    causes: ['ttl_expired_5m', 'tools_changed', 'likely_server_side', 'system_prompt_changed'].map((cause) => ({ cause, misses: count(cause) })),
    undetermined: events.filter((e) => e.misses && !e.causes.length).reduce((n, e) => n + e.misses, 0),
    days: [...days.values()].sort((a, b) => a.date.localeCompare(b.date)).map((d) => ({ date: d.date, causes: [...d.causes].map(([cause, misses]) => ({ cause, misses })), undetermined: d.undetermined })),
    projects,
  }
}

function mockCompare() {
  const actual = 288.1
  const ids: [string, 'anthropic' | 'openai' | 'google', number][] = [['gpt-5.6-luna', 'openai', 0.07], ['gemini-3.8-flash', 'google', 0.15], ['claude-haiku-4-5', 'anthropic', 0.24], ['gpt-5.3-codex', 'openai', 0.38], ['claude-sonnet-5', 'anthropic', 0.48], ['gpt-5.6-terra', 'openai', 0.52], ['claude-opus-5-5', 'anthropic', 0.9], ['gpt-5.6-sol', 'openai', 1.05], ['claude-opus-5', 'anthropic', 1.21], ['claude-fable-5-1', 'anthropic', 1.63], ['claude-opus-4-1', 'anthropic', 3.6]]
  return {
    basis_events: 1180, basis_tokens: 402_000_000, excluded_events: 3, actual_cost_usd: actual,
    actual_by_model: [['claude-opus-5-5', 221.4], ['gpt-5.6-terra', 51.2], ['claude-sonnet-5', 15.5]],
    targets: ids.map(([model, provider, f]) => ({ model, provider, cost_usd: actual * f, delta_usd: actual * f - actual, verified_at: '2026-10-02', notes: null })),
  }
}

function mockContext() {
  const edges = [0, 10_000, 50_000, 100_000, 200_000, 272_000, 500_000, 1_000_000]
  const counts = [40, 210, 380, 290, 70, 22, 6, 0]
  const now = new Date()
  const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const days = Array.from({ length: 7 }, (_, i) => {
    const d = new Date(todayStart - (6 - i) * 86400e3)
    const pad = (n: number) => String(n).padStart(2, '0')
    return { date: `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`, requests: 120 + i * 11, avg: 70_000 + i * 6_000, p90: 160_000 + i * 9_000, max: 240_000 + i * 20_000 }
  })
  return {
    range: { from_ms: todayStart - 6 * 86400e3, to_ms: todayStart + 86400e3 },
    requests: 1018, avg: 92_400, median: 71_300, p90: 181_000, p99: 290_000, max: 612_000,
    buckets: edges.map((from, i) => ({ from, to: edges[i + 1] ?? null, requests: counts[i], cost_usd: counts[i] * 0.21 })),
    long_context_requests: 22, long_context_extra_usd: 6.84,
    by_model: [
      { model: 'claude-opus-5-5', requests: 640, avg: 98_000, p90: 190_000, max: 612_000, threshold: null, over_threshold: 0, long_context_extra_usd: 0 },
      { model: 'gpt-5.6-terra', requests: 290, avg: 88_000, p90: 230_000, max: 401_000, threshold: 272_000, over_threshold: 22, long_context_extra_usd: 6.84 },
      { model: 'claude-sonnet-5', requests: 88, avg: 41_000, p90: 90_000, max: 140_000, threshold: null, over_threshold: 0, long_context_extra_usd: 0 },
    ],
    daily: days,
  }
}

function mockPlanValue(p?: Period) {
  const last = p?.kind === 'custom' ? new Date(Math.min(new Date(p.to + 'T00:00:00').getTime(), Date.now())) : new Date()
  const n = p?.kind === 'custom' ? Math.max(0, Math.round((last.getTime() - new Date(p.from + 'T00:00:00').getTime()) / 86400e3) + 1) : 30
  const dates = Array.from({ length: n }, (_, i) => new Date(last.getTime() - (n - 1 - i) * 86400e3).toISOString().slice(0, 10))
  const run = (per: number) => { let r = 0; return dates.map((_, i) => (r += per * (0.4 + ((i * 37) % 10) / 8))) }
  const a = run(9.1)
  const o = run(1.2)
  const g = run(0.78)
  const part = (account: string | null, cum: number[], share: number, events: number, unpriced = 0) => {
    const c = cum.map((v) => v * share)
    return { account, cost_usd: c[n - 1] ?? 0, events: Math.round(events * share), unpriced_events: Math.round(unpriced * share), cumulative: c }
  }
  const claude = twoAccounts ? [part(CLAUDE_A, a, 0.32, 9000), part(CLAUDE_B, a, 0.6, 9000), part(null, a, 0.08, 9000)] : []
  const codex = twoAccounts ? [part(ACCOUNT_A, o, 0.7, 1200, 93), part(ACCOUNT_B, o, 0.3, 1200, 93)] : []
  return {
    range: { from_ms: Date.now() - n * 86400e3, to_ms: Date.now() },
    dates,
    providers: [
      { provider: 'anthropic', cost_usd: a[n - 1] ?? 0, events: 9000, unpriced_events: 0, cumulative: a, accounts: claude },
      { provider: 'openai', cost_usd: o[n - 1] ?? 0, events: 1200, unpriced_events: 93, cumulative: o, accounts: codex },
      { provider: 'google', cost_usd: g[n - 1] ?? 0, events: 640, unpriced_events: 0, cumulative: g, accounts: [] },
    ],
  }
}

function mockBranches() {
  const row = (pid: number, branch: string | null, share: number, sessions: number, tools: string[], ago: number) => ({
    project_id: pid, project: pid === 5 ? '' : projects[pid - 1], hidden: pid === 5, branch: pid === 5 ? null : branch, branch_hidden: pid === 5 && branch !== null, totals: totals(Math.round(402_000_000 * share), 288 * share), sessions, tools,
    first_ms: Date.now() - (ago + 3) * day, last_ms: Date.now() - ago * day,
  })
  return {
    rows: [
      row(1, 'main', 0.31, 9, ['claude_code', 'codex'], 0),
      row(1, 'feature/limit-history', 0.18, 4, ['claude_code'], 0.2),
      row(2, 'main', 0.14, 6, ['claude_code'], 1),
      row(3, null, 0.11, 7, ['claude_code'], 2),
      row(1, 'fix/tray-icon', 0.08, 2, ['codex'], 3),
      row(4, 'develop', 0.07, 3, ['claude_code'], 5),
      row(5, 'main', 0.04, 1, ['claude_code'], 9),
    ],
    events_with_branch: 1120,
    events_without_branch: 160,
  }
}

function mockAgentsTools() {
  const t = (tool: string, name: string, calls: number, known: number, failed: number, sub: number) => ({ tool, name, calls, known, failed, by_subagents: sub })
  return {
    agents: [
      { tool: 'claude_code', agent: null, totals: totals(310_000_000, 251.2), runs: 0, sessions: 31 },
      { tool: 'claude_code', agent: 'general-purpose', totals: totals(28_000_000, 19.4), runs: 14, sessions: 6 },
      { tool: 'claude_code', agent: 'Explore', totals: totals(9_000_000, 4.1), runs: 9, sessions: 4 },
      { tool: 'codex', agent: null, totals: totals(52_000_000, 13.3), runs: 0, sessions: 12 },
      { tool: 'codex', agent: 'guardian', totals: { ...totals(1_200_000, 0, true), events: 40, unpriced_events: 40 }, runs: 5, sessions: 3 },
      { tool: 'antigravity', agent: null, totals: totals(21_000_000, 3.2), runs: 0, sessions: 5 },
      ...(ocMissing ? [] : [
        { tool: 'opencode', agent: null, totals: totals(6_400_000, 4.1), runs: 0, sessions: 6 },
        { tool: 'opencode', agent: 'general', totals: totals(1_300_000, 0.9), runs: 4, sessions: 2 },
        { tool: 'opencode', agent: 'explore', totals: totals(600_000, 0.3), runs: 2, sessions: 1 },
        { tool: 'opencode', agent: 'compact', totals: totals(240_000, 0.2), runs: 0, sessions: 1 },
      ]),
    ],
    tools: [
      t('claude_code', 'Bash', 1180, 1176, 41, 160), t('claude_code', 'Edit', 402, 402, 3, 0), t('claude_code', 'Read', 360, 358, 6, 120),
      t('codex', 'shell', 310, 310, 84, 0), t('claude_code', 'Write', 141, 141, 2, 0), t('claude_code', 'mcp__Claude_Browser__navigate', 96, 96, 9, 0),
      t('codex', 'apply_patch', 88, 88, 1, 0), t('claude_code', 'Grep', 64, 64, 1, 30), t('claude_code', 'WebSearch', 37, 37, 0, 21),
      t('codex', 'mcp__node_repl__js', 33, 33, 4, 0), t('codex', 'web_search', 19, 0, 0, 0), t('claude_code', 'TaskUpdate', 17, 17, 0, 0),
      t('antigravity', 'view_file', 188, 188, 0, 0), t('antigravity', 'run_command', 54, 52, 6, 0),
      ...(ocMissing ? [] : [t('opencode', 'bash', 140, 138, 7, 12), t('opencode', 'read', 96, 96, 0, 40), t('opencode', 'edit', 51, 51, 2, 0), t('opencode', 'task', 6, 6, 0, 0)]),
    ],
    tool_calls: 2747,
    filtered_by_session: false,
  }
}

function mockSubagentCache() {
  const share = (requests: number, prompt: number, hit: number) => ({ requests, prompt, cache_read: Math.round(prompt * hit) })
  const tot = (tokens: number, cost: number, hit: number, oneHour: number) => {
    const x = totals(tokens, cost)
    const prompt = tokens - x.tokens.output
    const cr = Math.round(prompt * hit)
    const cw = Math.round((prompt - cr) * 0.97)
    return {
      ...x,
      tokens: { ...x.tokens, cache_read: cr, cache_write: cw, cache_write_1h: Math.round(cw * oneHour), input: prompt - cr - cw },
      cost: { ...x.cost, cache_write: cost * (1 - hit) * 2.4 },
      cache_read_with_writes: cr,
      cache_write_with_reads: cw,
    }
  }
  const main = tot(310_000_000, 251.2, 0.986, 1)
  const general = tot(28_000_000, 19.4, 0.9, 0)
  const explore = tot(9_000_000, 4.1, 0.88, 0)
  const guardian = { ...tot(1_200_000, 0, 0.62, 0), unpriced_events: 40, events: 40, cost_usd: 0 }
  const sum = (a: Totals[]) => a.reduce((s, x) => ({ ...s, events: s.events + x.events, tokens: { input: s.tokens.input + x.tokens.input, output: s.tokens.output + x.tokens.output, cache_read: s.tokens.cache_read + x.tokens.cache_read, cache_write: s.tokens.cache_write + x.tokens.cache_write, cache_write_1h: s.tokens.cache_write_1h + x.tokens.cache_write_1h, reasoning: 0 }, cost: { ...s.cost, cache_write: s.cost.cache_write + x.cost.cache_write }, cache_savings_usd: s.cache_savings_usd + x.cache_savings_usd, cache_read_with_writes: s.cache_read_with_writes + x.cache_read_with_writes, cache_write_with_reads: s.cache_write_with_reads + x.cache_write_with_reads }))
  return {
    main,
    subagents: sum([general, explore, guardian]),
    runs: 28,
    sessions: 9,
    first: share(28, 1_900_000, 0.81),
    main_after_run: share(26, 3_100_000, 0.978),
    main_other: share(1840, 210_000_000, 0.991),
    previous_main: share(1500, 260_000_000, 0.981),
    previous_subagents: share(180, 30_000_000, 0.86),
    rows: [
      { tool: 'claude_code', agent: null, totals: main, runs: 0, first: share(0, 0, 0) },
      { tool: 'claude_code', agent: 'general-purpose', totals: general, runs: 14, first: share(14, 1_100_000, 0.83) },
      { tool: 'claude_code', agent: 'Explore', totals: explore, runs: 9, first: share(9, 620_000, 0.79) },
      { tool: 'codex', agent: null, totals: tot(52_000_000, 13.3, 0.93, 0), runs: 0, first: share(0, 0, 0) },
      { tool: 'codex', agent: 'guardian', totals: guardian, runs: 5, first: share(5, 180_000, 0.7) },
      ...(ocMissing ? [] : [
        { tool: 'opencode' as const, agent: null, totals: tot(6_400_000, 4.1, 0.95, 0), runs: 0, first: share(0, 0, 0) },
        { tool: 'opencode' as const, agent: 'general', totals: tot(1_300_000, 0.9, 0.84, 0), runs: 4, first: share(4, 160_000, 0.77) },
        { tool: 'opencode' as const, agent: 'explore', totals: tot(600_000, 0.3, 0.8, 0), runs: 2, first: share(2, 70_000, 0.74) },
      ]),
    ],
  }
}

function periodDays(p?: Period): number {
  if (!p) return 7
  if (p.kind !== 'custom') return rangeDays(p)
  const from = new Date(p.from + 'T00:00:00').getTime()
  const to = new Date(p.to + 'T00:00:00').getTime()
  return Number.isFinite(from) && Number.isFinite(to) ? Math.max(1, Math.round((to - from) / day) + 1) : 14
}

function mockTips(p?: Period, f?: Filter) {
  const days = periodDays(p)
  const tools = f?.tools?.length ? f.tools : null
  const hasTool = (t: 'claude_code' | 'codex' | 'antigravity' | 'opencode') => !tools || tools.includes(t)
  const toolScale = tools ? Math.min(1, tools.length / 3) : 1
  const scale = (days / 7) * toolScale
  const round2 = (n: number) => Math.round(n * 100) / 100
  const costUsd = round2(288.1 * scale)
  const requests = Math.max(1, Math.round(1180 * scale))
  const toolCalls = Math.max(1, Math.round(2747 * scale))
  const tips: Tip[] = []

  if (hasTool('claude_code') && scale >= 0.12) {
    const extra = round2(11.42 * scale)
    tips.push({
      kind: 'cache_rebuild',
      requests: Math.max(1, Math.round(9 * scale)),
      sessions: Math.max(1, Math.round(6 * scale)),
      tokens: Math.max(40_000, Math.round(1_480_000 * scale)),
      extra_usd: extra,
      cost_share_pct: costUsd > 0 ? round2((extra / costUsd) * 100) : 0,
    })
  }
  if ((hasTool('codex') || hasTool('claude_code')) && days >= 3) {
    const extra = round2(6.84 * scale)
    tips.push({
      kind: 'long_context',
      requests: Math.max(1, Math.round(22 * scale)),
      extra_usd: extra,
      cost_share_pct: costUsd > 0 ? round2((extra / costUsd) * 100) : 0,
      models: ['gpt-5.6-terra'],
    })
  }
  if (hasTool('claude_code') || hasTool('codex')) {
    const largeCost = round2(241.3 * scale)
    tips.push({
      kind: 'large_contexts',
      requests: Math.max(1, Math.round(840 * scale)),
      requests_pct: days <= 1 ? 64.5 : 71.2,
      cost_usd: largeCost,
      cost_share_pct: days <= 1 ? 78.4 : 83.8,
      threshold: 100_000,
    })
  }
  if (hasTool('claude_code') && days >= 7) {
    const fable = { cost: round2(28.69 * scale), alt: round2(21.59 * scale) }
    const opus = { cost: round2(221.92 * scale * 0.08), alt: round2(110.96 * scale * 0.08) }
    const extra = round2(fable.cost - fable.alt + opus.cost - opus.alt)
    tips.push({
      kind: 'smaller_model',
      conversations: Math.max(3, Math.round(9 * scale)),
      of: Math.max(8, Math.round(37 * scale)),
      turns: Math.max(4, Math.round(14 * scale)),
      cost_usd: round2(fable.cost + opus.cost),
      alt_usd: round2(fable.alt + opus.alt),
      extra_usd: extra,
      cost_share_pct: costUsd > 0 ? round2((extra / costUsd) * 100) : 0,
      pairs: [
        { model: 'claude-opus-5-5', alt: 'claude-sonnet-5-5', conversations: Math.max(2, Math.round(6 * scale)), cost_usd: opus.cost, alt_usd: opus.alt },
        { model: 'claude-fable-5-2', alt: 'claude-opus-5-5', conversations: Math.max(1, Math.round(3 * scale)), cost_usd: fable.cost, alt_usd: fable.alt },
      ].sort((a, b) => b.cost_usd - b.alt_usd - (a.cost_usd - a.alt_usd)),
      max_requests: 5,
      max_calls: 4,
    })
  }
  if (hasTool('codex') && days >= 3) {
    const calls = Math.max(20, Math.round(310 * scale))
    const failed = Math.max(5, Math.round(84 * scale))
    tips.push({
      kind: 'tool_errors',
      tool: 'codex',
      name: 'shell',
      calls,
      failed,
      rate_pct: round2((failed / calls) * 100),
    })
  }

  // the core lists the findings with an amount first, the largest first
  tips.sort((a, b) => ('extra_usd' in b ? b.extra_usd : -1) - ('extra_usd' in a ? a.extra_usd : -1))
  const avoidable = tips.reduce((sum, x) => sum + ('extra_usd' in x ? x.extra_usd : 0), 0)
  return { tips, requests, cost_usd: costUsd, tool_calls: toolCalls, avoidable_usd: round2(avoidable) }
}

function mockHistory() {
  const now = Date.now()
  const H = 3600e3
  const five = Array.from({ length: 24 }, (_, i) => {
    const reset = now - (27 - i) * day + ((i * 7) % 10) * H
    const peak = [18, 44, 63, 100, 37, 22, 81, 55, 12, 100, 47, 28, 66, 39, 91, 24, 51, 33, 70, 15, 58, 42, 100, 31][i]
    return { start_ms: reset - 5 * H, resets_at_ms: reset, end_ms: reset, first_ms: reset - 4.5 * H, last_ms: reset - (i % 4 === 1 ? 2 * H : 0.2 * H), peak_pct: peak, peak_ms: reset - 2.5 * H, readings: 30, full: peak >= 99.5, full_at_ms: peak >= 99.5 ? reset - H : null, full_minutes: peak >= 99.5 ? 60 : null, complete: peak >= 99.5 || i % 4 !== 1, in_progress: false, plan: null }
  })
  five[five.length - 1] = { ...five[five.length - 1], resets_at_ms: now + 2 * H, end_ms: now + 2 * H, start_ms: now - 3 * H, last_ms: now - 0.1 * H, in_progress: true, complete: false, full: false, full_at_ms: null, full_minutes: null, peak_pct: 31 }
  const week = Array.from({ length: 8 }, (_, i) => {
    const reset = now - (7 - i) * 7 * day + 2 * day
    const peak = [34, 52, 61, 100, 47, 58, 72, 41][i]
    return { start_ms: reset - 7 * day, resets_at_ms: reset, end_ms: reset, first_ms: reset - 6.8 * day, last_ms: reset - (i === 2 ? 2 * day : 0.3 * day), peak_pct: peak, peak_ms: reset - 3 * day, readings: 400, full: peak >= 99.5, full_at_ms: peak >= 99.5 ? reset - 9 * H : null, full_minutes: peak >= 99.5 ? 540 : null, complete: i !== 2, in_progress: i === 7, plan: null }
  })
  const codexWeek = week.map((w, i) => ({ ...w, peak_pct: [12, 20, 9, 31, 26, 18, 44, 7][i], full: false, full_at_ms: null, full_minutes: null, plan: 'plus' }))
  const codexFive = five.slice(0, 12).map((w, i) => ({ ...w, peak_pct: [8, 22, 15, 41, 5, 13, 29, 18, 9, 36, 12, 7][i], full: false, full_at_ms: null, full_minutes: null, plan: 'plus', complete: i % 3 !== 0, in_progress: false }))
  const geminiFive = five.slice(12).map((w, i) => ({ ...w, peak_pct: [14, 9, 27, 18, 33, 6, 21, 12, 38, 16, 24, 18][i], full: false, full_at_ms: null, full_minutes: null, plan: null }))
  const geminiWeek = week.slice(4).map((w, i) => ({ ...w, peak_pct: [11, 17, 13, 9][i], full: false, full_at_ms: null, full_minutes: null, plan: null }))
  const withLocal = <T extends { peak_pct: number }>(list: T[], perPct: number) =>
    list.map((w, i) => ({ ...w, local: { requests: Math.round(w.peak_pct * 9 + i), tokens: Math.round(w.peak_pct * 2.1e6), cost_usd: w.peak_pct * perPct * (0.85 + ((i * 7) % 5) / 15), unpriced_requests: 0 } }))
  const stats = (w: number, c: number, f: number, fm: number, pc: number | null, ps: number | null) => ({ windows: w, complete: c, full: f, full_minutes: fm, peak_complete: pc, peak_seen: ps })
  return {
    history: {
      from_ms: now - 56 * day,
      to_ms: now,
      series: [
        { provider: 'anthropic', account: twoAccounts ? CLAUDE_B : null, active: true, limit_id: '', window: 'five_hour', window_minutes: 300, windows: withLocal(five, 0.21), capacity: { median_usd: 21.4, min_usd: 17.9, max_usd: 26.2, windows: 14 } },
        { provider: 'anthropic', account: twoAccounts ? CLAUDE_B : null, active: true, limit_id: '', window: 'seven_day', window_minutes: 10080, windows: withLocal(week, 1.6), capacity: { median_usd: 163, min_usd: 139, max_usd: 181, windows: 5 } },
        ...(twoAccounts
          ? [
              { provider: 'anthropic' as const, account: CLAUDE_A, active: false, limit_id: '', window: 'five_hour', window_minutes: 300, windows: withLocal(five.slice(2, 10).map((w) => ({ ...w, peak_pct: Math.min(100, w.peak_pct * 1.4) })), 0.21), capacity: null },
              { provider: 'anthropic' as const, account: CLAUDE_A, active: false, limit_id: '', window: 'seven_day', window_minutes: 10080, windows: withLocal(week.slice(2).map((w) => ({ ...w, peak_pct: Math.min(100, w.peak_pct * 1.3) })), 1.6), capacity: null },
            ]
          : []),
        { provider: 'openai', account: twoAccounts ? ACCOUNT_B : null, active: true, limit_id: 'codex', window: 'five_hour', window_minutes: 300, windows: withLocal(codexFive, 0.05), capacity: { median_usd: 4.9, min_usd: 3.8, max_usd: 6.1, windows: 6 } },
        { provider: 'openai', account: twoAccounts ? ACCOUNT_B : null, active: true, limit_id: 'codex', window: 'seven_day', window_minutes: 10080, windows: withLocal(codexWeek, 0.3), capacity: null },
        ...(twoAccounts
          ? [
              { provider: 'openai' as const, account: ACCOUNT_A, active: false, limit_id: 'codex', window: 'five_hour', window_minutes: 300, windows: withLocal(codexFive.slice(3, 9).map((w) => ({ ...w, peak_pct: Math.min(100, w.peak_pct * 2.4) })), 0.05), capacity: null },
              { provider: 'openai' as const, account: ACCOUNT_A, active: false, limit_id: 'codex', window: 'seven_day', window_minutes: 10080, windows: withLocal(codexWeek.slice(4).map((w) => ({ ...w, peak_pct: Math.min(100, w.peak_pct * 2.2) })), 0.3), capacity: null },
            ]
          : []),
        { provider: 'google', account: null, active: true, limit_id: 'gemini', window: 'five_hour', window_minutes: 300, windows: withLocal(geminiFive, 0.04), capacity: null },
        { provider: 'google', account: null, active: true, limit_id: 'gemini', window: 'seven_day', window_minutes: 10080, windows: withLocal(geminiWeek, 0.2), capacity: null },
      ],
      observed_days: { anthropic: 26, openai: 14, google: 12 },
    },
    advice: twoAccounts
      ? [
          { provider: 'anthropic', account: CLAUDE_A, detected: true, kind: 'upgrade', plan: 'pro', suggested: 'max5x', strong: true, days: 28, observed_days: 21, five_hour: stats(30, 22, 7, 410, 100, 100), weekly: stats(3, 3, 2, 1860, 100, 100), session_ratio: 5, projected_five_hour: null, projected_weekly_if_same_ratio: null, suggested_has_no_five_hour: false, monthly_delta_usd: 80 },
          { provider: 'anthropic', account: CLAUDE_B, detected: false, kind: 'fits', plan: 'max5x', suggested: null, strong: false, days: 28, observed_days: 9, five_hour: stats(14, 9, 0, 0, 58, 58), weekly: stats(2, 1, 0, 0, 47, 47), session_ratio: null, projected_five_hour: null, projected_weekly_if_same_ratio: null, suggested_has_no_five_hour: false, monthly_delta_usd: null },
          { provider: 'openai', account: ACCOUNT_A, detected: true, kind: 'fits', plan: 'plus', suggested: null, strong: false, days: 28, observed_days: 14, five_hour: stats(12, 8, 0, 0, 41, 41), weekly: stats(4, 3, 0, 0, 44, 44), session_ratio: null, projected_five_hour: null, projected_weekly_if_same_ratio: null, suggested_has_no_five_hour: false, monthly_delta_usd: null },
        ]
      : [
          { provider: 'anthropic', account: null, detected: false, kind: 'upgrade', plan: 'max5x', suggested: 'max20x', strong: false, days: 28, observed_days: 26, five_hour: stats(24, 18, 3, 180, 100, 100), weekly: stats(4, 3, 1, 540, 100, 100), session_ratio: null, projected_five_hour: null, projected_weekly_if_same_ratio: null, suggested_has_no_five_hour: true, monthly_delta_usd: 100 },
          { provider: 'openai', account: null, detected: false, kind: 'fits', plan: 'plus', suggested: null, strong: false, days: 28, observed_days: 14, five_hour: stats(12, 8, 0, 0, 41, 41), weekly: stats(4, 3, 0, 0, 44, 44), session_ratio: null, projected_five_hour: null, projected_weekly_if_same_ratio: null, suggested_has_no_five_hour: false, monthly_delta_usd: null },
        ],
  }
}

function scaleHours(hours: HourPoint[], target: number) {
  const raw = hours.reduce((a, h) => a + h.tokens, 0)
  if (target <= 0 || raw <= 0) return
  const f = target / raw
  for (const h of hours) {
    h.tokens = Math.round(h.tokens * f)
    h.cost_usd *= f
    h.events = Math.round(h.tokens / 120000)
    h.prompt_tokens = Math.round(h.prompt_tokens * f)
    h.cache_read = Math.round(h.cache_read * f)
    for (const k of Object.keys(h.by_tool)) h.by_tool[k] = Math.round(h.by_tool[k] * f)
    for (const k of Object.keys(h.cost_by_tool)) h.cost_by_tool[k] *= f
  }
}

/** One day of the report by the hour, up to the current hour today. */
function mockHours(d: DayPoint): HourPoint[] {
  const now = new Date()
  const today = d.date === `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`
  const hours = mockDay(d.date).hourly.filter((h) => !today || h.hour <= now.getHours())
  scaleHours(hours, d.tokens)
  return hours
}

function mockDay(date: string) {
  const seedDay = Number(date.slice(-2))
  const hourly = Array.from({ length: 24 }, (_, h) => {
    const on = h >= 9 && h <= 23 && (h + seedDay) % 5 !== 0
    const cc = on ? Math.round((1 + ((h * 13 + seedDay) % 7)) * 1.9e6) : 0
    const cx = on && h % 3 === 0 ? Math.round(6e5 + (h % 4) * 2e5) : 0
    const oc = !ocMissing && on && h % 4 === 1 ? Math.round(3e5 + (h % 3) * 1e5) : 0
    return {
      hour: h,
      tokens: cc + cx + oc,
      cost_usd: cc * 0.75e-6 + cx * 0.6e-6 + oc * 0.5e-6,
      events: Math.round((cc + cx + oc) / 120000),
      by_tool: { ...(cc ? { claude_code: cc } : {}), ...(cx ? { codex: cx } : {}), ...(oc ? { opencode: oc } : {}) } as Record<string, number>,
      cost_by_tool: { ...(cc ? { claude_code: cc * 0.75e-6 } : {}), ...(cx ? { codex: cx * 0.6e-6 } : {}), ...(oc ? { opencode: oc * 0.5e-6 } : {}) } as Record<string, number>,
      prompt_tokens: Math.round((cc + cx + oc) * 0.99),
      cache_read: Math.round((cc + cx + oc) * (0.8 + ((h * 7 + seedDay) % 9) / 50)),
    }
  })
  // match the day's total in the 30-day chart
  const target = report({ kind: 'month1' } as Period).daily.find((d) => d.date === date)?.tokens ?? 0
  scaleHours(hourly, target)
  const tok = hourly.reduce((a, h) => a + h.tokens, 0)
  const cost = hourly.reduce((a, h) => a + h.cost_usd, 0)
  const g = (key: string, label: string, share: number, hidden = false) => ({ key, label, hidden, totals: totals(Math.round(tok * share), cost * share) })
  return {
    date,
    totals: { ...totals(tok, cost), events: hourly.reduce((a, h) => a + h.events, 0) },
    hourly,
    by_tool: [g('claude_code', 'claude_code', ocMissing ? 0.86 : 0.83), g('codex', 'codex', 0.14), ...(ocMissing ? [] : [g('opencode', 'opencode', 0.03)])],
    by_model: [g('claude-opus-5-5', 'claude-opus-5-5', 0.62), g('claude-sonnet-5', 'claude-sonnet-5', 0.24), g('gpt-5.6-terra', 'gpt-5.6-terra', 0.14)],
    by_project: [g('1', 'demo-app', 0.55), g('2', 'website', 0.3), g('5', '', 0.15, true)].map((p) => (settings.hide_project_names ? { ...p, label: '', hidden: true } : p)),
    sessions: 6,
    first_ms: new Date(date + 'T09:12:00').getTime(),
    last_ms: new Date(date + 'T23:41:00').getTime(),
    limit_peaks: [
      { provider: 'anthropic', account: null, limit_id: '', window: 'five_hour', peak_pct: seedDay % 4 === 0 ? 100 : 71, at_ms: new Date(date + 'T16:20:00').getTime() },
      { provider: 'anthropic', account: null, limit_id: '', window: 'seven_day', peak_pct: 44, at_ms: new Date(date + 'T23:30:00').getTime() },
      { provider: 'openai', account: null, limit_id: 'codex', window: 'five_hour', peak_pct: 18, at_ms: new Date(date + 'T15:05:00').getTime() },
    ],
  }
}

function trayDefaults(): TrayItem[] {
  return (['anthropic', 'openai'] as const).flatMap((provider) => ['five_hour', 'seven_day'].map((window): TrayItem => ({ kind: 'limit', provider, window, pool: '', period: '', account: '' })))
}

function pm(m: Partial<PanelModule>): PanelModule {
  return { kind: 'limit', provider: '', pool: '', window: '', period: '', action: '', size: 's', style: '', account: '', ...m }
}

/** A rough stand-in for the Rust formatter (`tray_text.rs`), enough to try the Menu bar page. */
function mockTrayPreview(tray: TraySettings) {
  const tr = settings.language === 'system' ? navigator.language.startsWith('tr') : settings.language === 'tr'
  const remaining = tray.value === 'remaining' || (tray.value === 'app' && settings.limit_display === 'remaining')
  const found = (it: TrayItem) => {
    const mine = (l: LimitView) => (it.account ? l.account === it.account : l.active)
    const l = limits().find((l) => l.provider === it.provider && l.window === it.window && mine(l) && (it.provider !== 'google' || (it.pool === 'gemini') === (l.limit_id === 'gemini')))
    return l && l.used_pct !== null && (l.state === 'fresh' || l.state === 'behind') ? l : null
  }
  const pct = (v: number | string) => (tr ? `%${v}` : `${v}%`)
  const bar = (v: number) => '▰'.repeat(Math.min(5, Math.round(v / 20))) + '▱'.repeat(5 - Math.min(5, Math.round(v / 20)))
  const dot = (v: number) => ['○', '◔', '◑', '◕', '●'][Math.min(4, Math.floor((v + 12) / 25))]
  const clock = (ms: number) => new Date(ms).toTimeString().slice(0, 5)
  const short: Record<string, string> = { anthropic: 'Cl', openai: 'Cx', gemini: 'Gm', '3p': 'AG' }
  const name = (it: TrayItem) => (it.provider === 'google' ? (it.pool === 'gemini' ? 'Antigravity Gemini' : tr ? 'Antigravity Claude ve GPT' : 'Antigravity Claude and GPT') : it.provider === 'anthropic' ? 'Claude' : 'Codex')
  const usage: Record<string, [string, string, number, number]> = { today: ['18,4 Mn', '$12,84', 4, 81], days7: ['412 Mn', '$286,10', 23, 84], month1: ['1,9 Mr', '$1.204', 96, 86] }
  const ocUsage: Record<string, [string, string, number, number]> = { today: ['552 B', '$0,26', 1, 64], days7: ['2,9 Mn', '$1,43', 3, 71], month1: ['12 Mn', '$5,76', 9, 73] }
  const periods: Record<string, [string, string]> = { today: [tr ? 'Bugün' : 'Today', tr ? 'Bugün' : 'Today'], days7: [tr ? '7g' : '7d', tr ? '7 gün' : '7 days'], month1: [tr ? '30g' : '30d', tr ? '30 gün' : '30 days'] }
  const label = (it: TrayItem, cfg: TraySettings) => {
    if (cfg.label === 'none') return ''
    if (it.kind === 'scan') return tr ? 'Tarama ' : 'Scan '
    if (it.period && it.provider === 'opencode') return cfg.label === 'short' ? `OC ${periods[it.period][0]} ` : `OpenCode ${periods[it.period][1].toLocaleLowerCase(tr ? 'tr' : 'en')} `
    if (it.period) return `${periods[it.period][cfg.label === 'short' ? 0 : 1]} `
    const w5 = it.window === 'five_hour'
    const acct = it.account ? ` ${settings.account_names[it.account] ?? mockAccounts().filter((a) => a.id && a.provider === it.provider).findIndex((a) => a.id === it.account) + 1}` : ''
    const fable = it.window === 'seven_day_fable'
    return cfg.label === 'name' ? `${name(it)}${acct} ${fable ? 'Fable' : w5 ? (tr ? '5 sa' : '5h') : tr ? 'hafta' : 'week'} ` : `${short[it.provider === 'google' ? it.pool : it.provider]}${acct} ${fable ? 'F' : w5 ? (tr ? '5s' : '5h') : tr ? 'H' : 'W'} `
  }
  const part = (it: TrayItem, cfg: TraySettings) => {
    if (it.kind === 'scan') return `${label(it, cfg)}${clock(Date.now() - 42000)}`
    if (it.kind !== 'limit' && it.kind !== 'forecast') {
      if (it.provider === 'opencode' && ocMissing) return ''
      const [tok, cost, sess, hit] = (it.provider === 'opencode' ? ocUsage : usage)[it.period]
      const v = it.kind === 'tokens' ? tok : it.kind === 'cost' ? cost : it.kind === 'sessions' ? (tr ? `${sess} oturum` : `${sess} sessions`) : tr ? `önbellek ${pct(hit)}` : `cache ${pct(hit)}`
      return `${label(it, cfg)}${v}`
    }
    const l = found(it)
    if (!l) return ''
    if (it.kind === 'forecast') {
      const f = l.forecast
      if (f?.fills_at_ms) return `${label(it, cfg)}⇡${clock(f.fills_at_ms)}`
      return f?.at_reset_pct != null ? `${label(it, cfg)}→${pct(Math.round(remaining ? 100 - f.at_reset_pct : f.at_reset_pct))}` : ''
    }
    const used = Math.round(l.used_pct!)
    const v = remaining ? 100 - used : used
    const warn = cfg.warn_mark && used >= settings.widget.warn_at ? '⚠︎' : ''
    const sign = l.state === 'behind' ? '~' : ''
    const value = cfg.style === 'bar' ? bar(v) : cfg.style === 'bar_percent' ? `${bar(v)} ${sign}${pct(v)}` : cfg.style === 'dot' ? dot(v) : `${sign}${pct(v)}`
    const at = l.resets_at ? l.resets_at * 1000 : 0
    const left = at ? Math.max(1, Math.round((at - Date.now()) / 60000)) : 0
    const cd = left >= 1440 ? `${Math.floor(left / 1440)}${tr ? 'g' : 'd'}${Math.floor((left % 1440) / 60)}${tr ? 'sa' : 'h'}` : `${Math.floor(left / 60)}${tr ? 'sa' : 'h'}${left % 60}${tr ? 'dk' : 'm'}`
    const r = !at ? '' : cfg.reset === 'countdown' ? ` ↻${cd}` : cfg.reset === 'time' ? ` ↻${clock(at)}` : ''
    return `${label(it, cfg)}${warn}${value}${r}`
  }
  const parts = tray.items.map((it) => part(it, tray))
  const shown = parts.filter(Boolean)
  const bare = { ...tray, label: 'none' as const }
  const catalog = trayCatalog().map((it) => part(it, bare))
  const [p, w] = tray.limit.split(':')
  const c = limits()
    .filter((l) => l.active && l.used_pct !== null && (l.state === 'fresh' || l.state === 'behind') && (tray.limit === 'auto' || (l.provider === p && l.window === w)))
    .sort((a, b) => b.used_pct! - a.used_pct!)[0]
  const level = !c ? 'normal' : c.used_pct! >= settings.widget.high_at ? 'high' : c.used_pct! >= settings.widget.warn_at ? 'warn' : 'normal'
  const used = c ? Math.round(c.used_pct!) : 0
  const tool = tray.mark === 'number' || tray.mark === 'dial' || tray.mark === 'tool' ? c?.provider : tray.mark
  const own: Record<string, string> = { anthropic: '#d97757', openai: '#10a37f', google: '#4285f4', opencode: '#52514e' }
  const tint = tray.tool_color && tool ? settings.provider_colors[tool as Provider]?.toLowerCase() || own[tool] : ''
  const [bg, fg] = level === 'high' ? ['#dc2626', '#ffffff'] : level === 'warn' ? ['#f59e0b', '#111111'] : tint ? [tint, '#ffffff'] : ['#334155', '#ffffff']
  const shownPct = settings.limit_display === 'remaining' ? 100 - used : used
  const dialBg = platform === 'macos' && level === 'normal' ? '' : '#161e3e'
  const dialFg = dialBg ? (level === 'high' ? '#dc2626' : level === 'warn' ? '#f59e0b' : '#3884ff') : ''
  const icon = !tray.show_percent
    ? null
    : tray.mark === 'number'
      ? c && { text: String(shownPct), logo: '' as const, bg, fg, dial: null, opacity: 1 }
      : tray.mark === 'dial'
        ? c && { text: '', logo: '' as const, bg: dialBg, fg: dialFg, dial: shownPct / 100, opacity: 1 }
        : tray.mark === 'tool'
          ? c && { text: '', logo: c.provider, bg, fg, dial: null, opacity: 1 }
          : { text: '', logo: tray.mark, bg, fg, dial: null, opacity: 1 }
  const soonest = settings.cache_menubar ? mockCaches()[0] : undefined
  const fit = (name: string) => ([...name].length <= 16 ? name : `${[...name].slice(0, 15).join('').replace(/[ \-_.]+$/, '')}…`)
  const cache = soonest ? `${soonest.project ? fit(soonest.project) : tr ? 'Önbellek' : 'Cache'} ${Math.ceil((soonest.expires_ms - Date.now()) / 60_000)}${tr ? ' dk' : 'm'}` : ''
  const text = tray.title && shown.length ? `${tray.prefix}${shown.join(tray.separator)}${tray.suffix}` : ''
  return { title: platform !== 'windows' ? [text, cache].filter(Boolean).join('  ') : '', parts, catalog, icon: icon || null }
}

function trayCatalog(): TrayItem[] {
  const blank = { provider: '', window: '', pool: '', period: '', account: '' }
  return [
    ...(['limit', 'forecast'] as const).flatMap((kind) =>
      [['anthropic', ''], ['openai', ''], ['google', 'gemini'], ['google', '3p']].flatMap(([provider, pool]) => ['five_hour', 'seven_day'].map((window) => ({ ...blank, kind, provider, pool, window }))),
    ),
    ...['', 'opencode'].flatMap((provider) => (['tokens', 'cost', 'sessions', 'cache'] as const).flatMap((kind) => ['today', 'days7', 'month1'].map((period) => ({ ...blank, kind, provider, period })))),
    { ...blank, kind: 'scan' as const },
  ]
}

let mockScanning = false
/** A scan that ends as the worker's does, so the panel's check mark shows in the preview. */
function mockScan() {
  mockScanning = true
  setTimeout(() => {
    mockScanning = false
    emit('scan-finished', { running: false, done: 0, total: 0, last_scan_ms: Date.now(), last_new_events: 0, files_seen: 122, warnings: 0, errors: 0 })
  }, 2500)
}

// conversations keep working in the preview: each cache starts again once it runs out
const cacheStart = Date.now()
const droppedCaches = new Set<string>()
// the preview's refresh side: the hook is added on first use, as in the app
// the showcase shows refresh at work: the hook added and automatic refresh on
let refreshHook = scenario.get('refresh') === '1' || showcase
const refreshedAt = new Map<string, number>()
// the limit hook is added on first use too; `?resume=1` shows it at work
let resumeHook = scenario.get('resume') === '1'
const resumeCancelled = new Set<string>()
// the window opener's last runs: one sent this morning, one that found a window open
const morning = new Date().setHours(6, 0, 0, 0)
const openerRuns = [
  { at_ms: morning, day: 'today' as string | null, outcome: 'sent', resets_ms: morning + 5 * 3_600_000, tokens: 1054 as number | null, error: null as string | null, account: null as string | null },
  { at_ms: morning - 86_400_000, day: 'yesterday', outcome: 'open', resets_ms: morning - 86_400_000 + 2 * 3_600_000, tokens: null as number | null, error: null as string | null, account: null as string | null },
]
const autoOverride = new Map<string, boolean>()
const refreshLog: { at: number; usd: number; session: string }[] = []
function mockCaches(dropped = false) {
  if (!settings.cache_timer || scenario.get('cache') === '0') return []
  const at = (offset: number, ttl: number, id: string) => {
    // a refresh starts the lifetime again from when it reached the cache
    const done = refreshedAt.get(id)
    if (done && Date.now() >= done) return done + ttl
    const left = (((offset - (Date.now() - cacheStart)) % ttl) + ttl) % ttl
    return Date.now() + (left || ttl)
  }
  const one = (session_id: string, project: string, branch: string | null, title: string | null, model: string, client: string, ttl: number, offset: number, tokens: number, read: number, write: number) => ({
    session_id,
    project,
    branch,
    title,
    model,
    client,
    ttl_ms: ttl,
    expires_ms: at(offset, ttl, session_id),
    started_ms: cacheStart - 44 * 60e3,
    tokens,
    refresh_usd: (tokens * read) / 1e6,
    rewrite_usd: (tokens * write) / 1e6,
    refreshable: refreshHook && session_id !== 'c-demo-main' && !((refreshedAt.get(session_id) ?? 0) > Date.now()),
    refreshing: (refreshedAt.get(session_id) ?? 0) > Date.now(),
    refresh_failed: false,
    unasked: false,
    auto: refreshHook && (autoOverride.get(session_id) ?? settings.cache_auto),
    auto_capped: false,
    refreshes: refreshLog.filter((r) => r.session === session_id).length,
    refreshes_usd: refreshLog.filter((r) => r.session === session_id).reduce((n, r) => n + r.usd, 0),
  })
  const all = [
    one('c-notes', 'notes', null, null, 'claude-sonnet-5-5', 'cli', 300_000, 96_000, 64_000, 0.1, 2.5),
    one('c-web', 'website', 'main', 'Landing page copy', 'claude-opus-5-5', 'claude-desktop', 3_600_000, 228_000, 142_000, 0.2, 8),
    one('c-demo', 'demo-app', 'cache-refresh', 'Cache refresh hook', 'claude-opus-5-5', 'claude-desktop', 3_600_000, 2_472_000, 388_000, 0.2, 8),
    one('c-demo-main', 'demo-app', 'main', null, 'claude-sonnet-5-5', 'cli', 3_600_000, 3_150_000, 96_000, 0.1, 4),
    one('c-web-2', 'website', 'main', 'Pricing table fixes', 'claude-opus-5-5', 'claude-desktop', 3_600_000, 1_380_000, 121_000, 0.2, 8),
  ]
  const long = [
    ['customer-portal-backend-services-monorepo-2026', 'Rework the onboarding flow so the first setup screen explains every source and asks only once', 'feature/onboarding-sources-explained-with-a-single-question'],
    ['ai-usage-tracker', 'Önbellek listesinde aynı projedeki iki konuşmanın ayırt edilmesi ve menü çubuğu kısaltmaları', 'fix/cache-list-conversation-names-in-the-menu-bar'],
    ['AVeryLongProjectNameWithoutAnySpacesOrDashesThatNeverBreaks', 'AVeryLongConversationTitleWithoutAnySpacesThatCouldBreakTheLayoutIfItWereNotCut', 'refactor/AVeryLongBranchNameWithoutAnySeparators0123456789'],
    ['customer-portal-backend-services-monorepo-2026', 'Rework the onboarding flow so the first setup screen explains every source and asks twice', 'feature/onboarding-sources-explained-with-a-single-question'],
    ['notes', null, null],
  ]
  const named = longNames ? all.map((c, i) => ({ ...c, project: long[i][0]!, title: long[i][1], branch: long[i][2] })) : all
  // `?caches=2` keeps only that many, to see how the views look with fewer
  return named
    .slice(0, Number(scenario.get('caches') ?? all.length))
    .filter((c) => droppedCaches.has(c.session_id) === dropped)
    .filter((c) => settings.cache_projects !== 'picked' || settings.cache_picked.includes(`C:\\Projects\\${c.project}`))
    .map((c) => (settings.hide_project_names ? { ...c, project: '', branch: null, title: null } : c))
    .sort((a, b) => a.expires_ms - b.expires_ms)
}

function mockPanelData() {
  const usage = (tokens: number, cost: number, sessions: number, hit: number) => ({ tokens, cost_usd: cost, sessions, prompt: 1_000_000, cache_read: hit * 10_000 })
  return {
    limits: limits().map((l) => ({ provider: l.provider, limit_id: l.limit_id, window: l.window, window_minutes: l.window_minutes, used_pct: l.used_pct, state: l.state, resets_at: l.resets_at, forecast: l.forecast, account: l.account, active: l.active, blocked: l.blocked })),
    usage: [usage(18_400_000, 12.84, 4, 81), usage(412_000_000, 286.1, 23, 84), usage(1_900_000_000, 1204, 96, 86)],
    opencode: ocMissing ? null : [usage(552_000, 0.26, 1, 64), usage(2_900_000, 1.43, 3, 71), usage(12_000_000, 5.76, 9, 73)],
    last_scan_ms: Date.now() - 42_000,
    scanning: mockScanning,
    widget_visible: settings.widget.visible,
    update: scenario.get('update') === '1' ? '0.6.1' : null,
    providers: ['anthropic', 'google', 'openai'],
    signed_out: scenario.get('claude') === 'nologin' ? ['anthropic'] : [],
    accounts: knownAccounts(),
    caches: mockCaches(),
    cache_refresh: refreshHook,
  }
}

const update = { current: '2.0.1', configured: true, checking: false, last_check_ms: Date.now() - 3600e3, last_error: null, available: null as null | { version: string; notes: string | null; date: string | null }, installing: false, downloaded: 0, total: null }

let pricingOrigin = 'bundled'
const pricing = {
  schema_version: 1,
  updated_at: '2026-10-02',
  currency: 'USD',
  unit: 'per_million_tokens',
  sources: { anthropic: 'https://platform.claude.com/docs/en/about-claude/pricing', openai: 'https://developers.openai.com/api/docs/pricing', google: 'https://ai.google.dev/gemini-api/docs/pricing', vertex_ai: 'https://cloud.google.com/vertex-ai/generative-ai/pricing', deepseek: 'https://api-docs.deepseek.com/quick_start/pricing/', moonshotai: 'https://platform.kimi.ai/docs/pricing/chat', zai: 'https://docs.z.ai/guides/overview/pricing', alibaba: 'https://www.alibabacloud.com/help/en/model-studio/model-pricing', xai: 'https://docs.x.ai/developers/pricing', mistral: 'https://docs.mistral.ai/inference/pricing', minimax: 'https://platform.minimax.io/docs/guides/pricing-paygo' },
  notes: [],
  models: models.filter((m) => m[3] > 0).map(([id, tool, , i, o, cr]) => ({ id, provider: tool === 'codex' ? 'openai' : tool === 'antigravity' ? 'google' : 'anthropic', input: i, output: o, cache_read: cr, cache_write_5m: i * 1.25, cache_write_1h: tool === 'codex' ? null : i * 2, verified_at: '2026-10-02' })),
  user_aliases: {},
}
// the list the user's prices sit on, before any of their edits
const priceBase = pricing.models.map((m) => ({ ...m }))

export function installMock() {
  mockIPC(
    (cmd, args) => {
      const a = args as Record<string, unknown>
      switch (cmd) {
        case 'app_info':
          return { version: '2.0.1', data_dir: 'C:\\Users\\you\\AppData\\Local\\AIUsageTracker', pricing_origin: 'bundled', pricing_updated_at: '2026-10-26', platform, supports_mica: false, accent_color: null, started_hidden: false, reports_dir: 'C:\\Users\\you\\Documents\\AI Usage Tracker' }
        case 'get_settings':
          return settings
        case 'cli_command':
          return platform === 'windows' ? "& 'C:/Users/you/AppData/Local/AI Usage Tracker/ai-usage-tracker.exe' --json | Out-String" : "'/Applications/AI Usage Tracker.app/Contents/MacOS/ai-usage-tracker' --json"
        case 'save_settings':
          if (onb === 'savefail' && (a.settings as Partial<Settings>).onboarded) throw 'No space left on device (os error 28)'
          Object.assign(settings, a.settings)
          return settings
        case 'scan_status':
          return { running: false, done: 0, total: 0, last_scan_ms: Date.now() - 42000, last_new_events: 0, files_seen: 122, warnings: 0, errors: 0 }
        case 'get_report':
          return report(a.period as Period)
        case 'get_sessions':
          return mockSessions()
        case 'get_session_timeline':
          return mockTimeline(Number(a.fromMs), Number(a.toMs))
        case 'compare_models':
          return mockCompare()
        case 'context_stats':
          return mockContext()
        case 'get_time_series': {
          const kind = String(a.kind)
          const shiftDays = Number(a.shiftDays ?? 0)
          const shiftMs = shiftDays > 0 ? shiftDays * 86400e3 : 0
          const fromMs = Number(a.fromMs) - shiftMs
          const toMs = Number(a.toMs) - shiftMs
          const span = Math.max(60_000, toMs - fromMs)
          const res = span > 8 * 86400e3 ? 'day' : span > 4 * 86400e3 ? '6h' : span > 12 * 3600e3 ? '1h' : span > 3 * 3600e3 ? '15m' : span > 45 * 60e3 ? '5m' : '1m'
          const step = res === 'day' ? 86400e3 : res === '6h' ? 6 * 3600e3 : res === '1h' ? 3600e3 : res === '15m' ? 15 * 60e3 : res === '5m' ? 5 * 60e3 : 60e3
          const start = Math.floor(fromMs / step) * step
          const points = []
          for (let t = start, i = 0; t < toMs && i < 400; t += step, i++) {
            const h = new Date(t).getHours()
            const active = res === 'day' || (h >= 9 && h <= 22 && (i % 5 !== 0 || res === '1h'))
            if (!active) {
              points.push({ start_ms: t, end_ms: t + step, events: 0 })
              continue
            }
            const wave = Math.sin(i * 0.7) * 0.25 + 1
            if (kind === 'context') {
              const avg = Math.round((130_000 + (i % 7) * 14_000) * wave)
              const p90 = Math.round(avg * 1.65)
              points.push({ start_ms: t, end_ms: t + step, events: 8 + (i % 9), avg_context: avg, p90_context: p90, max_context: Math.round(p90 * 1.15) })
            } else if (kind === 'cache') {
              const prompt = Math.round(250_000 * wave)
              const hit = 0.88 + ((i * 7) % 11) * 0.01
              points.push({ start_ms: t, end_ms: t + step, events: 6 + (i % 8), prompt_tokens: prompt, cache_read: Math.round(prompt * Math.min(0.99, hit)) })
            } else {
              const cc = Math.round(180_000 * wave)
              const cx = Math.round(90_000 * (1.2 - (wave - 1)))
              points.push({ start_ms: t, end_ms: t + step, events: 10 + (i % 12), by_tool: { claude_code: cc, codex: cx }, cost_by_tool: { claude_code: cc * 1.4e-6, codex: cx * 1.1e-6 } })
            }
          }
          return { from_ms: start, to_ms: points.at(-1)?.end_ms ?? toMs, resolution: res, bucket_ms: step, points }
        }
        case 'experiments': {
          const side = (from: number, to: number, sessions: number, cost: number, start: number | null, calls: number, failed: number, hit: number) => ({ from_ms: from, to_ms: to, sessions, requests: sessions * 31, cost_usd: cost * sessions, unpriced_requests: 0, cost_per_session: sessions ? cost : null, started: sessions, starting_load: sessions ? start : null, tool_calls: calls, tool_failed: failed, tool_error_pct: calls ? (failed * 100) / calls : null, cache_hit_pct: sessions ? hit : null })
          const names: Record<number, string> = { 1: 'demo-app', 2: 'website', 3: 'notes' }
          return settings.markers.map((m, i) => {
            const span = m.days * 86_400_000
            const end = Math.min(m.at_ms + span, Date.now())
            const fresh = end - m.at_ms < 3 * 86_400_000
            return {
              ...m,
              project: m.project_id === null || settings.hide_project_names ? '' : (names[m.project_id] ?? ''),
              project_hidden: m.project_id !== null && settings.hide_project_names,
              project_gone: false,
              before: i % 2 ? side(m.at_ms - span, m.at_ms, 14, 3.42, 74_300, 412, 37, 93.1) : side(m.at_ms - span, m.at_ms, 11, 2.86, 38_400, 240, 22, 91.4),
              after: fresh ? side(m.at_ms, end, 2, 4.1, 86_400, 61, 9, 90.2) : side(m.at_ms, end, 12, 2.21, 29_500, 265, 15, 95.8),
            }
          })
        }
        case 'turn_costs': {
          if (scenario.get('turns') === 'none') return { turns: [], tracked: true, requests_outside: 0 }
          const all = mockSessions().sessions.filter((x) => x.tool === 'claude_code' || x.tool === 'codex')
          const origins = ['human', 'human', 'human', 'task_notification', 'human', 'human', 'peer', 'human', 'scheduled', 'human']
          const turns = Array.from({ length: 46 }, (_, i) => {
            const s = all[i % all.length]
            const agents = i % 4 === 0 ? 1 + (i % 3) : 0
            const main = 0.18 + ((i * 53) % 17) * (i % 9 === 0 ? 1.9 : 0.21)
            const sub = agents ? 1.4 + ((i * 31) % 11) * 1.7 : 0
            const requests = 3 + ((i * 7) % 41)
            const agentRequests = agents * (14 + ((i * 5) % 60))
            const unpriced = s.models[0].unpriced || i === 13
            const hidden = settings.hide_project_names || s.hidden
            const parts = [{ agent: null as string | null, threads: 0, requests, cost_usd: unpriced ? 0 : main }]
            if (agents) parts.push({ agent: i % 8 === 0 ? 'Explore' : 'general-purpose', threads: agents, requests: agentRequests, cost_usd: unpriced ? 0 : sub })
            return {
              id: `cc:${i}`, tool: s.tool, client: s.client, session_id: s.session_id, ordinal: 1 + ((i * 3) % 28), origin: origins[i % origins.length],
              project_id: s.project_id, project: hidden ? '' : s.project, hidden,
              started_ms: Date.now() - i * 47 * 60000, ended_ms: Date.now() - i * 47 * 60000 + (20 + ((i * 37) % 1500)) * 1000,
              requests: requests + agentRequests, agents, tool_calls: i % 11 === 5 ? 0 : requests + agentRequests + ((i * 3) % 30), tool_failed: i % 3 === 0 ? (i % 7) + 1 : 0, calls_hidden: false,
              total_tokens: Math.round((main + sub) * 2.4e6), cost_usd: unpriced ? 0 : main + sub, unpriced_requests: unpriced ? requests + agentRequests : 0,
              models: i % 6 === 0 ? [s.models[0].model, 'claude-haiku-5-5'] : [s.models[0].model], parts,
            }
          })
          return { turns, tracked: true, requests_outside: 214 }
        }
        case 'starting_loads': {
          const day = 86_400_000
          const load = (id: number, project: string, tool: string, client: string, sizes: number[], cost: number | null, step: number | null) => {
            const starts = sizes.map((tokens, i) => ({ ts_ms: Date.now() - (sizes.length - i) * day, tokens }))
            const hidden = settings.hide_project_names || project === 'client-x'
            const recent = [...sizes.slice(-5)].sort((a, b) => a - b)
            return { project_id: id, project: hidden ? '' : project, hidden, tool, client, conversations: sizes.length, typical: recent[Math.floor((recent.length - 1) / 2)], smallest: Math.min(...sizes), cost_usd: cost, change: step === null ? null : { at_ms: starts[step].ts_ms, before: sizes[step - 1], after: sizes[step + 1] }, starts }
          }
          return [
            load(1, 'demo-app', 'claude_code', 'claude-desktop', [74_200, 73_900, 74_600, 74_100, 75_000, 86_400, 86_900, 86_200, 87_100], 0.52, 5),
            load(2, 'website', 'claude_code', 'cli', [41_100, 41_300, 44_000, 41_200, 62_500, 41_400, 41_100], 0.26, null),
            load(3, 'notes', 'claude_code', 'cli', [38_400, 38_100, 38_600, 29_200, 29_500, 29_100], 0.18, 3),
            load(1, 'demo-app', 'codex', 'codex-cli', [19_000, 19_600, 21_300, 20_900], 0.04, null),
            load(5, 'client-x', 'claude_code', 'cli', [52_000], null, null),
          ]
        }
        case 'get_month_spend': {
          const d = new Date()
          const starts = new Date(d.getFullYear(), d.getMonth(), 1).getTime()
          const ends = new Date(d.getFullYear(), d.getMonth() + 1, 1).getTime()
          const share = (Date.now() - starts) / (ends - starts)
          const spent = 412.37 * Math.min(1, share / 0.55)
          return { month: new Date(starts - d.getTimezoneOffset() * 60e3).toISOString().slice(0, 10), starts_ms: starts, ends_ms: ends, spent_usd: spent, projected_usd: share >= 0.1 ? spent / share : null }
        }
        case 'get_project_details': {
          const r = report(a.period as Period)
          const d = new Date()
          const starts = new Date(d.getFullYear(), d.getMonth(), 1).getTime()
          const ends = new Date(d.getFullYear(), d.getMonth() + 1, 1).getTime()
          const share = (Date.now() - starts) / (ends - starts)
          return {
            month: new Date(starts - d.getTimezoneOffset() * 60e3).toISOString().slice(0, 10),
            month_starts_ms: starts,
            month_ends_ms: ends,
            rows: r.by_project.map((g, i) => ({
              key: g.key,
              project_id: g.key === 'none' ? null : Number(g.key),
              totals: g.totals,
              active_days: Math.max(1, Math.min(r.days_in_range, 18 - i * 3)),
              sessions: Math.max(1, 24 - i * 4),
              last_seen_ms: Date.now() - i * 3_600_000,
              by_tool: r.by_tool.map((t) => ({ ...t, totals: { ...t.totals, cost_usd: t.totals.cost_usd * 0.2, total_tokens: Math.round(t.totals.total_tokens * 0.2) } })),
              top_models: r.by_model.slice(0, 3),
              month_spent_usd: g.totals.cost_usd,
              month_projected_usd: share >= 0.1 ? g.totals.cost_usd / share : null,
            })),
          }
        }
        case 'plan_value':
          return mockPlanValue(a.period as Period | undefined)
        case 'save_image':
          console.info('save image', a.path, (a.bytes as number[]).length)
          return null
        case 'open_last_image':
        case 'open_last_report':
          return null
        case 'save_images':
          console.info('save images', a.dir, (a.images as { name: string }[]).map((i) => i.name))
          return (a.images as { name: string }[]).map((i) => `${a.dir}/${i.name}`)
        case 'copy_image':
          console.info('copy image', (a.bytes as number[]).length)
          return null
        case 'earlier_totals': {
          const r = report(a.previous as Period)
          return { totals: totals(Math.round(r.totals.total_tokens * 0.78), r.totals.cost_usd * 0.8), covered: true }
        }
        case 'plugin:dialog|open':
          return (a.options as { directory?: boolean } | undefined)?.directory ? '/Users/you/Desktop' : null
        case 'plugin:dialog|save':
          return `/Users/you/Desktop/${(a.options as { defaultPath?: string } | undefined)?.defaultPath ?? 'file'}`
        case 'plugin:dialog|message': {
          // the browser's own dialogs stand in for the system's; `ask` and `confirm` compare the label returned
          const b = a.buttons as string | { OkCancelCustom?: [string, string]; OkCustom?: string } | undefined
          const text = String(a.message)
          if (b === 'YesNo') return window.confirm(text) ? 'Yes' : 'No'
          if (b === 'OkCancel') return window.confirm(text) ? 'Ok' : 'Cancel'
          if (typeof b === 'object' && b.OkCancelCustom) return window.confirm(text) ? b.OkCancelCustom[0] : b.OkCancelCustom[1]
          window.alert(text)
          return typeof b === 'object' && b.OkCustom ? b.OkCustom : 'Ok'
        }
        case 'get_limits':
          return limits()
        case 'account_routes':
          return twoAccounts ? [{ provider: 'anthropic', from: CLAUDE_B, from_room: 0, to: CLAUDE_A, to_room: 88, five_hour: 0, seven_day: 12, renewed: false, observed_ms: Date.now() - 2 * 3600e3, behind: false }] : []
        case 'get_accounts':
          return mockAccounts()
        case 'tray_preview':
          return mockTrayPreview(a.tray as TraySettings)
        case 'panel_data':
          return mockPanelData()
        case 'set_widget_visible':
          settings.widget.visible = !!a.visible
          return null
        case 'rescan':
          mockScan()
          return null
        case 'panel_action':
          if (a.action === 'widget') settings.widget.visible = !settings.widget.visible
          if (a.action === 'rescan') mockScan()
          console.info('panel action', a.action)
          return null
        case 'get_widget_data': {
          const per = (tok: number, cost: number) => ({ tokens: tok, cost_usd: cost, has_unpriced: false, tools: [{ tool: 'claude_code', tokens: tok * 0.75, cost_usd: cost * 0.83, has_unpriced: false }, { tool: 'codex', tokens: tok * 0.15, cost_usd: cost * 0.12, has_unpriced: false }, { tool: 'antigravity', tokens: tok * 0.07, cost_usd: cost * 0.03, has_unpriced: false }, ...(ocMissing ? [] : [{ tool: 'opencode', tokens: tok * 0.03, cost_usd: cost * 0.02, has_unpriced: false }])] })
          return { today: per(18_400_000, 12.84), days7: per(96_000_000, 71.3), month1: per(402_000_000, 288.1), limits: limits().map((l) => ({ provider: l.provider, limit_id: l.limit_id, window: l.window, window_minutes: l.window_minutes, used_pct: l.used_pct, state: l.state, accuracy: l.accuracy, resets_at: l.resets_at, observed_ms: l.observed_ms, account: l.account, active: l.active, blocked: l.blocked })), providers: ['anthropic', 'openai', 'google'], opencode: !ocMissing, accounts: knownAccounts(), updated_ms: Date.now() - 60000, cache: settings.cache_widget ? (([c, ...more]) => (c ? { project: c.project, expires_ms: c.expires_ms, ttl_ms: c.ttl_ms, more: more.length } : null))(mockCaches()) : null }
        }
        case 'live_caches':
          return mockCaches()
        case 'drop_cache':
          droppedCaches.add(a.sessionId as string)
          return null
        case 'dropped_caches':
          return mockCaches(true)
        case 'restore_cache':
          droppedCaches.delete(a.sessionId as string)
          return null
        case 'refresh_cache': {
          const c = mockCaches().find((x) => x.session_id === a.sessionId)
          if (!refreshHook) throw 'not_installed'
          if (!c?.refreshable) throw 'not_waiting'
          refreshedAt.set(c.session_id, Date.now() + 2500)
          refreshLog.push({ at: Date.now(), usd: c.refresh_usd, session: c.session_id })
          return null
        }
        case 'set_cache_auto':
          autoOverride.set(a.sessionId as string, !!a.on)
          return null
        case 'cache_refresh_info':
        case 'set_cache_refresh': {
          if (cmd === 'set_cache_refresh') refreshHook = !!a.on
          const today = refreshLog.filter((r) => new Date(r.at).toDateString() === new Date().toDateString())
          return { installed: refreshHook, hooks_off: null, settings_file: platform === 'windows' ? 'C:\\Users\\you\\.claude\\settings.json' : '/Users/you/.claude/settings.json', today: today.length, today_usd: today.reduce((n, r) => n + r.usd, 0) }
        }
        case 'window_opener_info':
        case 'open_window_now': {
          if (cmd === 'open_window_now') openerRuns.unshift({ at_ms: Date.now(), day: null, outcome: 'sent', resets_ms: Date.now() + 5 * 3_600_000, tokens: 1054, error: null, account: null })
          const o = settings.window_opener
          const at = (days: number) => new Date(new Date().setHours(0, o.minute, 0, 0) + days * 86_400_000)
          const next = [0, 1, 2, 3, 4, 5, 6, 7].map(at).find((d) => d.getTime() > Date.now() && o.days.includes(((d.getDay() + 6) % 7) + 1))
          return { available: claudeMode !== 'missing', running: false, next_ms: o.enabled && next ? next.getTime() : null, runs: openerRuns.slice(0, 5), day: { first_minute: 9 * 60 + 5, last_minute: 18 * 60 + 40, days: 17, open_minute: 6 * 60 + 15, windows: 3 } }
        }
        case 'limit_resume_info':
        case 'set_limit_resume': {
          if (cmd === 'set_limit_resume') {
            resumeHook = !!a.on
            settings.limit_resume = !!a.on
          }
          const waiting = [
            { session_id: 'c-demo', project: settings.hide_project_names ? '' : 'demo-app', branch: settings.hide_project_names ? null : 'cache-refresh', client: 'claude-desktop', stopped_ms: Date.now() - 42 * 60_000, window: 'five_hour', resumes_ms: Date.now() + 78 * 60_000, held: false },
            { session_id: 'c-notes', project: settings.hide_project_names ? '' : 'notes', branch: null, client: 'cli', stopped_ms: Date.now() - 5 * 60_000, window: null, resumes_ms: null, held: false },
          ].filter((w) => resumeHook && !resumeCancelled.has(w.session_id))
          const resumed = resumeHook ? [{ session_id: 'c-web', project: settings.hide_project_names ? '' : 'website', branch: settings.hide_project_names ? null : 'main', at_ms: Date.now() - 5 * 3_600_000 }] : []
          return { installed: resumeHook, hooks_off: null, settings_file: platform === 'windows' ? 'C:\\Users\\you\\.claude\\settings.json' : '/Users/you/.claude/settings.json', waiting, resumed }
        }
        case 'cancel_limit_resume':
          resumeCancelled.add(a.sessionId as string)
          return null
        case 'handoff_info':
        case 'set_limit_handoff':
        case 'set_codex_handoff': {
          if (cmd === 'set_limit_handoff') settings.limit_handoff = !!a.on
          if (cmd === 'set_codex_handoff') settings.codex_handoff = !!a.on
          const hidden = settings.hide_project_names
          const notes = [
            ...(settings.limit_handoff ? [{ id: '0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c', project: hidden ? '' : 'demo-app', written_ms: Date.now() - 18 * 60_000, agent: 'claude' }] : []),
            ...(settings.codex_handoff ? [{ id: '0199c4d2-7e8f-7a1b-9c2d-3e4f5a6b7c8d', project: hidden ? '' : 'api', written_ms: Date.now() - 3 * 3_600_000, agent: 'codex' }] : []),
            ...(settings.limit_handoff ? [{ id: '9e8d7c6b-5a4f-4e3d-8c2b-1a0f9e8d7c6b', project: hidden ? '' : 'website', written_ms: Date.now() - 26 * 3_600_000, agent: 'claude' }] : []),
          ]
          const mac = platform === 'macos'
          const win = platform === 'windows'
          return {
            installed: settings.limit_handoff,
            hooks_off: null,
            settings_file: win ? 'C:\\Users\\you\\.claude\\settings.json' : '/Users/you/.claude/settings.json',
            folder: win ? 'C:\\Users\\you\\AppData\\Local\\AIUsageTracker\\handoff\\notes' : mac ? '/Users/you/Library/Application Support/AIUsageTracker/handoff/notes' : '/home/you/.local/share/AIUsageTracker/handoff/notes',
            codex_found: !codexMissing,
            claude_found: true,
            antigravity_found: !agyMissing,
            codex_here: !codexMissing,
            codex_installed: settings.codex_handoff,
            codex_hooks_file: win ? 'C:\\Users\\you\\.codex\\hooks.json' : mac ? '/Users/you/.codex/hooks.json' : '/home/you/.codex/hooks.json',
            codex_seen: scenario.get('codexseen') !== '0',
            codex_moved: 0,
            codex_folder: win ? 'C:\\Users\\you\\AppData\\Local\\Temp\\ai-usage-tracker-handoff' : mac ? '/var/folders/7n/xx/T/ai-usage-tracker-handoff-501' : '/tmp/ai-usage-tracker-handoff-1000',
            notes,
          }
        }
        case 'open_handoff_note':
          return null
        case 'continue_handoff':
          if (scenario.get('handoff') === 'fail') throw 'terminal_failed'
          if (a.to === 'antigravity') {
            if (agyMissing) throw 'antigravity_not_found'
            return null
          }
          if (codexMissing && a.id !== '0199c4d2-7e8f-7a1b-9c2d-3e4f5a6b7c8d') throw 'codex_not_found'
          return null
        case 'cache_project_choices':
          return [...(longNames ? ['customer-portal-backend-services-monorepo-2026', 'AVeryLongProjectNameWithoutAnySpacesOrDashesThatNeverBreaks'] : []), 'demo-app', 'website', 'notes', 'data-pipeline', 'client-x'].map((p, i) => ({ id: i + 1, path: `C:\\Projects\\${p}`, name: p === 'client-x' || settings.hide_project_names ? '' : p, hidden: p === 'client-x' || settings.hide_project_names }))
        case 'capture_status':
          return { claude_poll: settings.capture.claude_poll, claude: { binary: claudeMode === 'missing' ? null : 'C:/claude.exe', last_ok_ms: claudeMode ? null : Date.now() - 40000, last_error: claudeMode === 'nologin' ? 'claude_no_plan_limits' : claudeMode === 'missing' ? 'claude_not_found' : null }, claude_candidates_found: claudeMode !== 'missing', codex_poll: settings.capture.codex_poll, codex: { binary: codexMissing ? null : 'C:/codex.exe', last_ok_ms: codexMissing ? null : Date.now() - 120000, last_error: codexMissing ? 'codex_not_found' : codexOut ? 'codex_not_signed_in' : null }, codex_candidates_found: !codexMissing, antigravity_poll: settings.capture.antigravity_poll, antigravity: { binary: agyMissing ? null : 'C:/Users/you/AppData/Local/agy/bin/agy.exe', last_ok_ms: agyMissing ? null : Date.now() - 90000, last_error: agyMissing ? 'agy_not_found' : agyOut ? 'agy_not_signed_in' : null }, antigravity_candidates_found: !agyMissing, statusline: settings.capture.statusline, statusline_file: 'C:\\Users\\you\\.claude\\settings.json', statusline_chained: false, statusline_last_ms: Date.now() - 30000, otel: settings.capture.otel, otel_port: 43180, otel_listening: settings.capture.otel, otel_events: 42, otel_last_ms: Date.now() - 5000, otel_error: null, settings_file: 'C:\\Users\\you\\.claude\\settings.json' }
        case 'install_cli':
          return new Promise((done) =>
            setTimeout(() => {
              if (a.kind === 'claude') claudeMode = null
              if (a.kind === 'codex') codexMissing = false
              if (a.kind === 'antigravity') agyMissing = false
              settings.capture[a.kind === 'claude' ? 'claude_poll' : a.kind === 'codex' ? 'codex_poll' : 'antigravity_poll'] = true
              done(`${a.kind === 'antigravity' ? 'agy' : a.kind}_installed`)
            }, 1500),
          )
        case 'set_capture': {
          const k = a.kind as 'claude' | 'codex' | 'antigravity' | 'statusline' | 'otel'
          if (a.enabled && k === 'codex') codexOut = false
          if (a.enabled && k === 'antigravity') agyOut = false
          if (a.enabled && k === 'claude' && claudeMode === 'nologin') claudeMode = null
          if (k === 'codex') settings.capture.codex_poll = !!a.enabled
          else if (k === 'antigravity') settings.capture.antigravity_poll = !!a.enabled
          else if (k === 'claude') settings.capture.claude_poll = !!a.enabled
          else settings.capture[k] = !!a.enabled
          return a.enabled ? 'enabled' : 'restored'
        }
        case 'set_read_interval': {
          const k = a.kind as 'claude' | 'codex' | 'antigravity'
          settings.capture[`${k}_poll_minutes`] = Math.min(120, Math.max(k === 'claude' ? 5 : 1, Number(a.minutes)))
          return settings
        }
        case 'place_widget':
          return null
        case 'list_fonts':
          return ['Arial', 'Bahnschrift', 'Calibri', 'Cascadia Mono', 'Consolas', 'Georgia', 'Segoe UI', 'Segoe UI Variable Display', 'Times New Roman', 'Verdana']
        case 'detect_sources':
          if (onb === 'loading') return new Promise(() => {})
          if (onb === 'error') throw 'Permission denied (os error 13)'
          if (onb === 'none') return ['claude_code', 'cowork', 'claude_desktop', 'codex', 'antigravity', 'opencode'].map((id) => ({ id, found: false, supported: true, roots: [], file_count: 0, cloud_only: false, enabled: false }))
          return [
            { id: 'claude_code', found: true, supported: true, roots: ['C:\\Users\\you\\.claude'], file_count: 27, cloud_only: false, enabled: true },
            { id: 'cowork', found: true, supported: true, roots: ['C:\\Users\\you\\AppData\\Roaming\\Claude\\local-agent-mode-sessions'], file_count: onb === 'cloud' ? 0 : 39, cloud_only: onb === 'cloud', enabled: true },
            { id: 'claude_desktop', found: true, supported: true, roots: ['C:\\Users\\you\\AppData\\Roaming\\Claude'], file_count: 1, cloud_only: false, enabled: true },
            { id: 'codex', found: true, supported: true, roots: ['C:\\Users\\you\\.codex'], file_count: 55, cloud_only: false, enabled: true },
            { id: 'antigravity', found: true, supported: true, roots: ['C:\\Users\\you\\.gemini\\antigravity', 'C:\\Users\\you\\.gemini\\antigravity-ide', 'C:\\Users\\you\\.gemini\\antigravity-cli'], file_count: 12, cloud_only: false, enabled: true },
            ocMissing
              ? { id: 'opencode', found: false, supported: true, roots: [], file_count: 0, cloud_only: false, enabled: false }
              : { id: 'opencode', found: true, supported: true, roots: ['C:\\Users\\you\\.local\\share\\opencode'], file_count: 1, cloud_only: false, enabled: true },
            { id: 'chatgpt_desktop', found: false, supported: false, roots: [], file_count: 0, cloud_only: false, enabled: false },
          ]
        case 'parser_warnings':
          return ocMissing ? [] : [{ path: 'C:\\Users\\you\\.local\\share\\opencode\\opencode.db', parser: 'opencode_db', count: 1, last: 'opencode_old_sessions:3' }]
        case 'list_projects':
          return projects.map((p, i) => {
            const hidden = settings.hide_project_names || hiddenProjects.has(i + 1)
            return { id: i + 1, name: hidden ? '' : p, path: hidden ? '' : `C:\\Projects\\${p}`, hidden }
          })
        case 'list_projects_for_settings':
          return projects.map((p, i) => ({ id: i + 1, name: p, path: `C:\\Projects\\${p}`, hidden: hiddenProjects.has(i + 1) }))
        case 'set_project_hidden':
          if (a.hidden) hiddenProjects.add(Number(a.id))
          else hiddenProjects.delete(Number(a.id))
          return null
        case 'list_models':
          return [...models.map((m) => m[0]), ...(ocMissing ? [] : ['deepseek-chat'])]
        case 'get_pricing':
          return { file: pricing, origin: pricingOrigin, base: priceBase, status: { last_check_ms: Date.now() - 2 * 3600e3, last_error: null }, can_update: true }
        case 'save_pricing': {
          // the page sends only the edited models; the rest come from the list, as the app does
          const file = a.file as typeof pricing
          const edited = new Map(file.models.map((m) => [m.id, m]))
          const listed = new Set(priceBase.map((m) => m.id))
          Object.assign(pricing, file, { models: [...priceBase.map((m) => ({ ...(edited.get(m.id) ?? m) })), ...file.models.filter((m) => !listed.has(m.id))] })
          pricingOrigin = 'user'
          return null
        }
        case 'reset_pricing':
          Object.assign(pricing, { models: priceBase.map((m) => ({ ...m })), user_aliases: {} })
          pricingOrigin = 'bundled'
          return null
        case 'export_data':
          console.info('export', a.path, a.granularity, a.format)
          return a.granularity === 'daily' ? 90 : 1180
        case 'wipe_all_data':
          console.info('wipe all data')
          return null
        case 'check_prices':
          return new Promise((done) => setTimeout(() => done(false), 800))
        case 'catalog_prices':
          return (a.models as string[]).includes('deepseek-chat') && !ocMissing ? [{ id: 'deepseek-chat', provider: 'deepseek', aliases: [], input: 0.14, output: 0.28, cache_read: 0.028, verified_at: null, notes: 'OpenCode model catalog' }] : []
        case 'get_plans':
          return plansJson
        case 'get_branches':
          return mockBranches()
        case 'get_agents_tools':
          return mockAgentsTools()
        case 'get_subagent_cache':
          return mockSubagentCache()
        case 'get_cache_misses':
          // `?misses=0`: Claude Code has reported nothing yet
          return scenario.get('misses') === '0'
            ? { reported: false, sessions: 0, misses: 0, rebuilds: 0, recached_tokens: 0, extra_usd: 0, extra_unknown: null, cost_usd: 0, causes: [], undetermined: 0, days: [], projects: [] }
            : mockMisses()
        case 'get_tips':
          return mockTips(a.period as Period | undefined, a.filter as Filter | undefined)
        case 'get_limit_history':
          return mockHistory()
        case 'early_restart':
          return early && !twoAccounts ? { at_ms: Date.now() - 2 * 86_400_000, resets_at_ms: Date.now() + 86_400_000, peak_pct: 100 } : null
        case 'get_day_detail':
          return mockDay(String(a.date))
        case 'hotkey_status':
          return { hotkey: settings.widget.hotkey, error: null, desktop: false }
        case 'set_hotkey':
          settings.widget.hotkey = String(a.hotkey)
          return { hotkey: settings.widget.hotkey, error: null, desktop: false }
        case 'update_status':
          return update
        case 'test_notification':
          return 'shown'
        case 'install_update':
          update.installing = true
          return new Promise((done) =>
            setTimeout(() => {
              update.installing = false
              done(null)
            }, 1500),
          )
        case 'open_url': {
          const url = String(a.url ?? '')
          if (url.startsWith('https://')) window.open(url, '_blank', 'noopener,noreferrer')
          return null
        }
        case 'check_update':
          update.last_check_ms = Date.now()
          update.available = new URLSearchParams(location.search).get('update') === '1' ? { version: '0.3.1', notes: 'Bug fixes', date: null } : null
          return update
        default:
          return null
      }
    },
    { shouldMockEvents: true },
  )
}
