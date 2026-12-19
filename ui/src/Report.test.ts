// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { PlansFile, PlanValue, Report, Settings, Totals } from './lib/api'

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(() => Promise.resolve()),
  api: {
    getSettings: vi.fn(),
    report: vi.fn(),
    sessions: vi.fn(),
    contextStats: vi.fn(),
    limits: vi.fn(),
    plans: vi.fn(),
    accounts: vi.fn(),
    planValue: vi.fn(),
  },
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('./lib/api', async (original) => ({ ...(await original<typeof import('./lib/api')>()), api: mocks.api }))

const { default: ReportPage } = await import('./Report.svelte')

const totals = (over: Partial<Totals> = {}): Totals =>
  ({
    events: 10,
    tokens: { input: 100, output: 50, cache_read: 900, cache_write: 0 },
    total_tokens: 1050,
    cost: {},
    cost_usd: 12,
    unpriced_events: 0,
    unpriced_tokens: 0,
    cache_savings_usd: 3,
    ...over,
  }) as unknown as Totals

const report = (t: Totals, previous = totals({ cost_usd: 6 })): Report =>
  ({
    range: { from_ms: 0, to_ms: 1 },
    totals: t,
    previous,
    by_tool: [{ key: 'claude_code', label: 'claude_code', hidden: false, totals: t }],
    by_client: [],
    by_model: [],
    by_project: [],
    daily: [{ date: '2026-11-29', by_tool: { claude_code: t.total_tokens } }],
    hourly: [],
    heatmap: [],
    peak_day: null,
    peak_hour: null,
    peak_weekday: null,
    days_in_range: 7,
    active_days: 1,
    unpriced_models: [],
    catalog_models: [],
    by_accuracy: {},
  }) as unknown as Report

const plans = { notes: { en: '', tr: '' }, providers: { anthropic: { label: 'Claude', plans: [{ id: 'pro', name: 'Pro', windows: [], source: '', monthly_usd: 20, ladder: 1 }] } } } as unknown as PlansFile
const dates = Array.from({ length: 7 }, (_, i) => `2026-11-${23 + i}`)
// Claude's plan carries $2 of the $12: the rest went to a model of another provider through Claude Code
const worth: PlanValue = { range: { from_ms: 0, to_ms: 1 }, dates, providers: [{ provider: 'anthropic', cost_usd: 2, events: 3, unpriced_events: 0, cumulative: dates.map(() => 2), accounts: [] }] }

let done: (() => void)[] = []
beforeEach(() => {
  Object.defineProperty(document, 'fonts', { value: { ready: Promise.resolve() }, configurable: true })
  mocks.invoke.mockClear()
  mocks.api.getSettings.mockResolvedValue({ language: 'en', theme: 'light', accent: 'default', currency: 'USD', fx_rate: 1, limit_display: 'used', plans: { anthropic: 'pro' }, plan_prices: {}, account_plans: {}, account_prices: {}, account_names: {} } as unknown as Settings)
  mocks.api.report.mockResolvedValue(report(totals()))
  mocks.api.sessions.mockResolvedValue({ sessions: [] })
  mocks.api.contextStats.mockResolvedValue({ requests: 0 })
  mocks.api.limits.mockResolvedValue([])
  mocks.api.plans.mockResolvedValue(plans)
  mocks.api.accounts.mockResolvedValue([])
  mocks.api.planValue.mockResolvedValue(worth)
})
afterEach(() => {
  done.forEach((d) => d())
  done = []
})

async function render() {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(ReportPage, { target })
  done.push(() => {
    unmount(c)
    target.remove()
  })
  await vi.waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('report_ready', expect.anything()))
  flushSync()
  return target
}
const kpi = (t: HTMLElement, i: number) => t.querySelectorAll('.kpi')[i]?.textContent ?? ''

describe('the PDF summary', () => {
  it('prints when a part beside the usage cannot be read, and says which', async () => {
    mocks.api.sessions.mockRejectedValue('locked')
    mocks.api.contextStats.mockRejectedValue('locked')
    mocks.api.planValue.mockRejectedValue('locked')
    const t = await render()
    expect(mocks.invoke).toHaveBeenCalledWith('report_ready', { ok: true })
    expect(t.textContent?.match(/This part could not be read/g)).toHaveLength(3)
  })

  it('counts only the use that goes through the plan in its value', async () => {
    const t = await render()
    const line = [...t.querySelectorAll('.line')].map((l) => l.textContent).join(' ')
    expect(line).toContain('$2.00')
    expect(line).not.toContain('$12.00')
  })

  it('shows no figure for a period with nothing priced, and a floor for one partly priced', async () => {
    mocks.api.report.mockResolvedValue(report(totals({ cost_usd: 0, unpriced_events: 10, cache_savings_usd: 0 })))
    const none = await render()
    expect(kpi(none, 1)).toContain('—')
    expect(kpi(none, 1)).not.toContain('$0.00')
    expect(kpi(none, 3)).not.toContain('saving')
    done.forEach((d) => d())
    done = []
    mocks.invoke.mockClear()

    mocks.api.report.mockResolvedValue(report(totals({ unpriced_events: 2 })))
    const part = await render()
    expect(kpi(part, 1)).toContain('≥ $12.00')
    expect(kpi(part, 1), 'no change against a period counted differently').not.toContain('vs the previous period')
  })

  it('includes daily, 30-day and Fable weekly windows in the limits section', async () => {
    const mk = (provider: string, window: string, used_pct: number) => ({
      provider,
      account: null,
      active: true,
      limit_id: '',
      window,
      window_minutes: 1440,
      used_pct,
      resets_at: null,
      observed_ms: Date.now(),
      source: 'test',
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
    })
    mocks.api.limits.mockResolvedValue([
      mk('openai', 'one_day', 22),
      mk('openai', 'thirty_day', 64),
      mk('anthropic', 'seven_day_fable', 41),
    ])
    const t = await render()
    const text = t.textContent ?? ''
    expect(text).toContain('Codex daily limit')
    expect(text).toContain('22%')
    expect(text).toContain('Codex 30-day limit')
    expect(text).toContain('64%')
    expect(text).toContain('Claude Fable weekly limit')
    expect(text).toContain('41%')
  })
})
