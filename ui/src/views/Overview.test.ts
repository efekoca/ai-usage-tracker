// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { LimitView, PlansFile, PlanValue, Report, Settings, Tips } from '../lib/api'

const mocks = vi.hoisted(() => ({
  captureStatus: vi.fn(),
  liveCaches: vi.fn(),
  tips: vi.fn(),
  plans: vi.fn(),
  planValue: vi.fn(),
  monthSpend: vi.fn(),
  rescan: vi.fn(),
}))
vi.mock('../lib/api', () => ({
  api: mocks,
  on: () => Promise.resolve(() => {}),
  PROVIDERS: ['anthropic', 'openai', 'google'],
  providersOf: () => ['anthropic', 'openai', 'google'],
}))

const { app } = await import('../lib/store.svelte')
const { default: Overview } = await import('./Overview.svelte')

const settings = (over: Partial<Settings> = {}): Settings =>
  ({
    onboarded: true,
    enabled_sources: ['claude_code', 'codex'],
    language: 'en',
    theme: 'system',
    accent: 'default',
    currency: 'USD',
    fx_rate: 1,
    primary_metric: 'tokens',
    limit_display: 'used',
    monthly_budget_usd: 0,
    cache_timer: true,
    plans: { anthropic: 'max_5x' },
    plan_prices: {},
    account_plans: {},
    account_prices: {},
    account_names: {},
    renewal_days: {},
    provider_colors: {},
    tint_icons: false,
    dismissed_unpriced: [],
    widget: { warn_at: 70, high_at: 90 },
    ...over,
  }) as unknown as Settings

const limit = (over: Partial<LimitView>): LimitView =>
  ({
    provider: 'anthropic',
    account: null,
    active: true,
    limit_id: '',
    window: 'five_hour',
    window_minutes: 300,
    used_pct: 40,
    resets_at: Math.floor(Date.now() / 1000) + 3600,
    observed_ms: Date.now() - 3 * 3600e3,
    source: 'claude_usage',
    status: null,
    plan: null,
    accuracy: 'exact',
    state: 'fresh',
    blocked: false,
    local_usage: false,
    window_usage: { events: 0 },
    usage_since: { total_tokens: 0 },
    forecast: null,
    projects: [],
    unlogged_pct: null,
    ...over,
  }) as LimitView

const report = (over: Partial<Report> = {}): Report =>
  ({
    range: { from_ms: 0, to_ms: Date.now() },
    totals: {
      events: 12,
      total_tokens: 1_500_000,
      cost_usd: 25,
      unpriced_events: 0,
      tokens: { input: 500_000, output: 200_000, cache_read: 600_000, cache_write: 200_000, reasoning: 0 },
      cost: { input: 10, output: 10, cache_read: 2, cache_write: 3, web_search: 0 },
    },
    previous: { events: 10, total_tokens: 1_000_000, cost_usd: 20, unpriced_events: 0 },
    avg_daily_tokens: 200_000,
    avg_daily_cost: 3.5,
    active_days: 5,
    days_in_range: 7,
    peak_day: null,
    peak_hour: 14,
    peak_weekday: 2,
    hourly: [],
    daily: [{ date: '2026-11-28', tokens: 1_500_000, cost_usd: 25, events: 12, by_tool: { claude_code: 1_500_000 }, cost_by_tool: { claude_code: 25 } }],
    by_tool: [{ key: 'claude_code', label: 'Claude Code', totals: { events: 12, total_tokens: 1_500_000, cost_usd: 25, unpriced_events: 0 } }],
    by_model: [],
    by_client: [],
    by_accuracy: { exact: 12 },
    unpriced_models: ['mystery-1', 'mystery-2'],
    catalog_models: [],
    heatmap: [],
    ...over,
  }) as unknown as Report

const plansFile: PlansFile = {
  prices_verified_at: '2026-11-01',
  notes: { tr: '', en: '' },
  providers: {
    anthropic: { label: 'Claude', plans: [{ id: 'max_5x', name: 'Max 5x', monthly_usd: 100, source: '' }] },
    openai: { label: 'ChatGPT', plans: [{ id: 'plus', name: 'Plus', monthly_usd: 20, source: '' }] },
    google: { label: 'Antigravity', plans: [] },
  },
} as unknown as PlansFile

const planVal: PlanValue = {
  range: { from_ms: 0, to_ms: Date.now() },
  dates: ['2026-11-28'],
  providers: [{ provider: 'anthropic', events: 12, unpriced_events: 0, cost_usd: 270, cumulative: [270], accounts: [] }],
}

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'overview'
  app.settings = settings()
  app.report = report()
  app.limits = [
    limit({ window: 'five_hour', used_pct: 32 }),
    limit({ window: 'seven_day', window_minutes: 10080, used_pct: 78 }),
    limit({ provider: 'openai', limit_id: 'codex', state: 'behind', used_pct: 46, resets_at: null }),
  ]
  app.accounts = []
  mocks.captureStatus.mockResolvedValue({ claude_poll: true, codex_poll: true, antigravity_poll: true, claude: {}, codex: {}, antigravity: {} })
  mocks.liveCaches.mockResolvedValue([])
  mocks.tips.mockResolvedValue({
    requests: 12,
    tool_calls: 0,
    cost_usd: 25,
    tips: [{ kind: 'fast_mode', requests: 3, extra_usd: 4.5, cost_share_pct: 18 }],
    avoidable_usd: 4.5,
  } satisfies Tips)
  mocks.plans.mockResolvedValue(plansFile)
  mocks.planValue.mockResolvedValue(planVal)
  mocks.monthSpend.mockResolvedValue({ month: '2026-11', spent_usd: 10, projected_usd: 20, ends_ms: Date.now() + 86_400_000 })
})
afterEach(() => {
  done.forEach((d) => d())
  done = []
  vi.clearAllMocks()
})

const settle = async () => {
  for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}

async function render() {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Overview, { target })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('the Overview page', () => {
  it('puts limits first with one row per provider, shows two headline stats, excluded models, plan value line and top tip', async () => {
    const t = await render()
    const rows = [...t.querySelectorAll('.lrow')]
    expect(rows).toHaveLength(2)
    expect(rows[0].querySelector('.ltop')?.textContent).toContain('Weekly limit')
    expect(rows[0].querySelector('.ltop')?.textContent).toContain('78% used')
    expect(rows[0].querySelector('.lsub')?.textContent).toContain('5-hour limit')
    expect(rows[1].querySelector('.ltop')?.textContent).toMatch(/3 h ago 46% used/)

    expect(t.querySelectorAll('.tiles .tile')).toHaveLength(2)
    const excluded = t.querySelector<HTMLButtonElement>('.inline-link')!
    expect(excluded.textContent).toBe('2 models excluded')
    excluded.click()
    expect(app.view).toBe('settings')

    app.view = 'overview'
    const seeProjects = [...t.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'See projects')!
    seeProjects.click()
    expect([app.view, app.usageTab]).toEqual(['usage', 'projects'])

    expect(t.querySelector('.value-strip')?.textContent).toContain('Claude')
    expect(t.querySelector('.value-strip')?.textContent).toContain('2.7×')
    expect(t.querySelector('.tip-card h3')?.textContent).toBeTruthy()
  })

  it('warns about the window that fills first even when a fuller one heads the row', async () => {
    const soon = Date.now() + 40 * 60_000
    app.limits = [
      limit({ window: 'five_hour', used_pct: 60, forecast: { kind: 'fills', rate_per_hour: 30, fills_at_ms: soon, at_reset_pct: 100, basis_minutes: 120 } }),
      limit({ window: 'seven_day', window_minutes: 10080, used_pct: 75 }),
    ]
    const t = await render()
    const row = t.querySelector('.lrow')!
    expect(row.querySelector('.ltop')?.textContent).toContain('Weekly limit')
    expect(row.querySelector('.fills')?.textContent).toMatch(/^5-hour limit fills ≈ /)
  })

  it('names the busiest day next to the busiest hour', async () => {
    app.report = report({ peak_hour: 15, peak_weekday: 2 } as Partial<Report>)
    const t = await render()
    expect(t.querySelector('.facts')?.textContent).toMatch(/Busiest hour: .+\s+Busiest day: Wed/)
  })

  it('still shows limits when the selected period has no usage', async () => {
    app.report = report({ totals: { ...report().totals, events: 0, total_tokens: 0, cost_usd: 0 } })
    const t = await render()
    expect(t.querySelectorAll('.lrow')).toHaveLength(2)
    expect(t.querySelector('.tiles')).toBeNull()
  })

  it('formats unpriced API-equivalent costs as a dash or floor and hides mismatched period deltas', async () => {
    const base = report()
    // all events unpriced -> dash, no delta
    app.report = report({ totals: { ...base.totals, cost_usd: 0, unpriced_events: base.totals.events } })
    const allNone = await render()
    const tile1 = allNone.querySelectorAll('.tiles .tile')[1]
    expect(tile1.querySelector('.value')?.textContent).toBe('—')
    expect(tile1.querySelector('.delta')).toBeNull()

    // some events unpriced -> floor prefix, no delta
    app.report = report({ totals: { ...base.totals, unpriced_events: 3 } })
    const partial = await render()
    const tile2 = partial.querySelectorAll('.tiles .tile')[1]
    expect(tile2.querySelector('.value')?.textContent).toBe('≥ $25.00')
    expect(tile2.querySelector('.delta')).toBeNull()

    // previous period had unpriced events -> exact value, no delta
    app.report = report({ previous: { ...base.previous, unpriced_events: 2 } })
    const prevUnpriced = await render()
    const tile3 = prevUnpriced.querySelectorAll('.tiles .tile')[1]
    expect(tile3.querySelector('.value')?.textContent).toBe('$25.00')
    expect(tile3.querySelector('.delta')).toBeNull()

    // both periods fully priced -> exact value with delta
    app.report = base
    const priced = await render()
    const tile4 = priced.querySelectorAll('.tiles .tile')[1]
    expect(tile4.querySelector('.value')?.textContent).toBe('$25.00')
    expect(tile4.querySelector('.delta')).not.toBeNull()
  })

  it('draws the elapsed-time marker on current limit bars and flips it in remaining mode', async () => {
    const now = Date.now()
    app.limits = [
      limit({ window: 'five_hour', window_minutes: 300, used_pct: 86, resets_at: Math.round((now + 45 * 60_000) / 1000) }),
      limit({ provider: 'openai', limit_id: 'codex', state: 'behind', used_pct: 46, resets_at: Math.round((now + 60 * 60_000) / 1000) }),
    ]
    const usedView = await render()
    const usedRows = [...usedView.querySelectorAll('.lrow')]
    const usedMark = usedRows[0].querySelector<HTMLElement>('.pace-mark')
    expect(usedMark).not.toBeNull()
    expect(usedMark!.classList.contains('mark')).toBe(false)
    expect(Math.round(Number.parseFloat(usedMark!.style.left))).toBe(85)
    expect(usedRows[1].querySelector('.pace-mark')).toBeNull()

    app.settings = settings({ limit_display: 'remaining' })
    const leftView = await render()
    const leftMark = leftView.querySelector<HTMLElement>('.lrow .pace-mark')
    expect(leftMark).not.toBeNull()
    expect(Math.round(Number.parseFloat(leftMark!.style.left))).toBe(15)
  })
})
