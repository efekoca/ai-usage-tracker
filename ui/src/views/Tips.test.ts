// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { LimitHistoryView, PlansFile, SubagentCache, Tips as TipsData } from '../lib/api'

const mocks = vi.hoisted(() => ({
  plans: vi.fn(),
  tips: vi.fn(),
  limitHistory: vi.fn(),
  subagentCache: vi.fn(),
  openUrl: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { i18n } = await import('../lib/i18n.svelte')
const { default: Tips } = await import('./Tips.svelte')

const tokens = { input: 1000, output: 500, cache_read: 9000, cache_write: 1000, cache_write_1h: 0, reasoning: 0 }
const totals = {
  events: 10,
  tokens,
  total_tokens: 11_500,
  cost: { input: 0.1, output: 0.2, cache_read: 0.1, cache_write: 0.3, web_search: 0 },
  cost_usd: 0.7,
  unpriced_events: 0,
  unpriced_tokens: 0,
  cache_read_with_writes: 9000,
  cache_write_with_reads: 1000,
  cache_savings_usd: 1.2,
}

const sampleTips: TipsData = {
  tips: [
    { kind: 'cache_rebuild', requests: 9, sessions: 6, tokens: 1_480_000, extra_usd: 11.42, cost_share_pct: 4.0 },
    { kind: 'long_context', requests: 22, extra_usd: 6.84, cost_share_pct: 2.4, models: ['gpt-5.6-terra'] },
    { kind: 'large_contexts', requests: 840, requests_pct: 71.2, cost_usd: 241.3, cost_share_pct: 83.8, threshold: 100_000 },
  ],
  requests: 1180,
  cost_usd: 288.1,
  tool_calls: 2747,
  avoidable_usd: 18.26,
}

const samplePlans: PlansFile = {
  providers: {
    anthropic: {
      plans: [
        { id: 'max5x', name: 'Max 5x', monthly_usd: 100, ladder: 1, source: 'https://example.com/plans' },
        { id: 'max20x', name: 'Max 20x', monthly_usd: 200, ladder: 2, source: 'https://example.com/plans' },
      ],
    },
  },
  notes: { en: '', tr: '' },
} as unknown as PlansFile

const sampleHistory: LimitHistoryView = {
  advice: [
    {
      provider: 'anthropic',
      account: null,
      detected: false,
      kind: 'upgrade',
      plan: 'max5x',
      suggested: 'max20x',
      strong: false,
      days: 28,
      observed_days: 26,
      five_hour: { windows: 24, complete: 18, full: 3, full_minutes: 180, peak_complete: 100, peak_seen: 100 },
      weekly: { windows: 4, complete: 3, full: 1, full_minutes: 540, peak_complete: 100, peak_seen: 100 },
      session_ratio: 4,
      projected_five_hour: null,
      projected_weekly_if_same_ratio: null,
      suggested_has_no_five_hour: false,
      monthly_delta_usd: 100,
    },
  ],
} as unknown as LimitHistoryView

const sampleSubcache: SubagentCache = {
  main: totals,
  subagents: totals,
  previous_main: { requests: 5, prompt: 10_000, cache_read: 9000 },
  previous_subagents: { requests: 5, prompt: 10_000, cache_read: 9000 },
  main_after_run: { requests: 8, prompt: 10_000, cache_read: 8800 },
  main_other: { requests: 8, prompt: 10_000, cache_read: 9000 },
  first: { requests: 4, prompt: 5000, cache_read: 3500 },
  runs: 4,
  sessions: 2,
  rows: [],
}

let done: (() => void)[] = []
beforeEach(() => {
  i18n.lang = 'en'
  app.view = 'efficiency'
  app.efficiencyTab = 'tips'
  app.period = { kind: 'days7' }
  app.filter = {}
  app.accounts = []
  mocks.plans.mockResolvedValue(samplePlans)
  mocks.tips.mockResolvedValue(sampleTips)
  mocks.limitHistory.mockResolvedValue(sampleHistory)
  mocks.subagentCache.mockResolvedValue(sampleSubcache)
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

function renderTips() {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Tips, { target })
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('the Tips view', () => {
  it('summarizes avoidable cost, expands the top finding first, and toggles findings and methodology', async () => {
    const target = renderTips()
    await settle()

    expect(target.querySelector('.summary')?.textContent).toContain('$18.26')
    expect(target.querySelector('.summary')?.textContent).toContain('1,180')

    const triggers = [...target.querySelectorAll<HTMLButtonElement>('.ledger-trigger')]
    expect(triggers).toHaveLength(3)
    expect(triggers[0].getAttribute('aria-expanded')).toBe('true')
    expect(triggers[1].getAttribute('aria-expanded')).toBe('false')

    // Expand all and collapse all
    const toggleAll = [...target.querySelectorAll<HTMLButtonElement>('.ledger .sec-head button')][0]
    expect(toggleAll.textContent?.trim()).toBe('Expand all')
    toggleAll.click()
    flushSync()
    expect(triggers.every((b) => b.getAttribute('aria-expanded') === 'true')).toBe(true)
    expect(toggleAll.textContent?.trim()).toBe('Collapse all')

    toggleAll.click()
    flushSync()
    expect(triggers.every((b) => b.getAttribute('aria-expanded') === 'false')).toBe(true)

    // Clicking a cost-mix legend chip re-opens its corresponding row
    const legendBtns = [...target.querySelectorAll<HTMLButtonElement>('.mix-legend .legend-item')]
    expect(legendBtns).toHaveLength(2)
    legendBtns[1].click()
    flushSync()
    expect(triggers[1].getAttribute('aria-expanded')).toBe('true')

    // Inline methodology disclosure
    const howBtns = [...target.querySelectorAll<HTMLButtonElement>('.how-toggle')]
    expect(howBtns[1].getAttribute('aria-expanded')).toBe('false')
    howBtns[1].click()
    flushSync()
    expect(howBtns[1].getAttribute('aria-expanded')).toBe('true')
  })

  it('expands plan rows, links to related pages, and shows subagent findings', async () => {
    const target = renderTips()
    await settle()

    const planBtn = target.querySelector<HTMLButtonElement>('.plan-trigger')!
    expect(planBtn.getAttribute('aria-expanded')).toBe('false')
    planBtn.click()
    flushSync()
    expect(planBtn.getAttribute('aria-expanded')).toBe('true')
    expect(target.querySelector('.plan-detail')?.textContent).toContain('4 times')

    const sourceBtn = target.querySelector<HTMLButtonElement>('.plan-links .inline-link')!
    sourceBtn.click()
    expect(mocks.openUrl).toHaveBeenCalledWith('https://example.com/plans')

    // Direct jump from the top cache tip opens Cache
    const navBtn = target.querySelector<HTMLButtonElement>('.action-cta .nav-btn')!
    navBtn.click()
    flushSync()
    expect(app.view).toBe('efficiency')
    expect(app.efficiencyTab).toBe('cache')

    expect(target.querySelector('.sub-findings')?.textContent).toContain('Subagents do not hurt')
  })

  it('renders a calm healthy state when no tips apply and an error banner when loading fails', async () => {
    mocks.tips.mockResolvedValue({ tips: [], requests: 42, cost_usd: 3.5, tool_calls: 90 })
    const target = renderTips()
    await settle()

    expect(target.querySelector('.summary')).toBeNull()
    expect(target.querySelector('.healthy')?.textContent).toContain('None of the checks below found anything')
    expect(target.querySelector('.sub-findings')).not.toBeNull()

    mocks.tips.mockRejectedValue(new Error('boom'))
    app.tick += 1
    await settle()
    expect(target.querySelector('.banner.error')?.textContent).toContain('boom')
  })

  it('reloads tips and subagent findings when period or filter changes', async () => {
    const target = renderTips()
    await settle()

    mocks.tips.mockResolvedValueOnce({
      tips: [{ kind: 'cache_rebuild', requests: 2, sessions: 1, tokens: 120_000, extra_usd: 1.5, cost_share_pct: 5.0 }],
      requests: 95,
      cost_usd: 30,
      tool_calls: 140,
      avoidable_usd: 1.5,
    })
    app.period = { kind: 'today' }
    app.filter = { tools: ['claude_code'] }
    await settle()

    expect(mocks.tips).toHaveBeenLastCalledWith({ kind: 'today' }, { tools: ['claude_code'] })
    expect(mocks.subagentCache).toHaveBeenLastCalledWith({ kind: 'today' }, { tools: ['claude_code'] })
    expect(target.querySelector('.summary')?.textContent).toContain('$1.50')
    expect(target.querySelector('.summary')?.textContent).toContain('95')
  })
})
