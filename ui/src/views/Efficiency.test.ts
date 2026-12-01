// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Report, Settings, SubagentCache, Tips } from '../lib/api'

const mocks = vi.hoisted(() => ({
  plans: vi.fn(),
  tips: vi.fn(),
  limitHistory: vi.fn(),
  subagentCache: vi.fn(),
  liveCaches: vi.fn(),
  droppedCaches: vi.fn(),
  cacheRefreshInfo: vi.fn(),
  cacheMisses: vi.fn(),
  contextStats: vi.fn(),
  startingLoads: vi.fn(),
  experiments: vi.fn(),
  projects: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: Efficiency } = await import('./Efficiency.svelte')

const tokens = { input: 1000, output: 500, cache_read: 9000, cache_write: 1000, cache_write_1h: 0, reasoning: 0 }
const totals = { events: 10, tokens, total_tokens: 11_500, cost: { input: 0.1, output: 0.2, cache_read: 0.1, cache_write: 0.3, web_search: 0 }, cost_usd: 0.7, unpriced_events: 0, unpriced_tokens: 0, cache_read_with_writes: 9000, cache_write_with_reads: 1000, cache_savings_usd: 1.2 }

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'efficiency'
  app.efficiencyTab = 'cache'
  app.settings = { onboarded: true, enabled_sources: ['claude_code'], cache_timer: true, capture: { statusline: true }, markers: [] } as unknown as Settings
  app.report = {
    range: { from_ms: 0, to_ms: Date.now() },
    totals,
    previous: totals,
    daily: [],
    hourly: [],
    by_model: [],
    by_client: [],
    by_project: [],
  } as unknown as Report
  mocks.plans.mockResolvedValue({ providers: {}, notes: { en: '', tr: '' } })
  mocks.tips.mockResolvedValue({ requests: 10, tool_calls: 2, cost_usd: 0.7, tips: [], avoidable_usd: 0 } satisfies Tips)
  mocks.limitHistory.mockResolvedValue({ advice: [], rows: [] })
  mocks.subagentCache.mockResolvedValue({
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
  } satisfies SubagentCache)
  mocks.liveCaches.mockResolvedValue([])
  mocks.droppedCaches.mockResolvedValue([])
  mocks.cacheRefreshInfo.mockResolvedValue({ installed: false, settings_file: '', hooks_off: null, today: 0, today_usd: 0 })
  mocks.cacheMisses.mockResolvedValue({ reported: true, misses: 0, rebuilds: 0, recached_tokens: 0, extra_usd: 0, extra_unknown: null, cost_usd: 1, sessions: 0, causes: [], undetermined: 0, days: [], projects: [] })
  mocks.contextStats.mockResolvedValue({ requests: 0, avg: 0, median: 0, p90: 0, max: 0, long_context_requests: 0, long_context_extra_usd: 0, buckets: [], daily: [], by_model: [] })
  mocks.startingLoads.mockResolvedValue({ projects: [], sessions: 0 })
  mocks.experiments.mockResolvedValue([])
  mocks.projects.mockResolvedValue([])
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

describe('the Efficiency page', () => {
  it('opens on Cache, switches across tabs, and shows subagent findings in Tips', async () => {
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(Efficiency, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    const tabs = [...target.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    expect(tabs.map((b) => b.textContent?.trim())).toEqual(['Cache', 'Context', 'Before and after', 'Tips'])
    expect(app.efficiencyTab).toBe('cache')
    expect(target.querySelectorAll('section.card').length).toBeLessThanOrEqual(5)

    tabs[3].click()
    await settle()
    expect(app.efficiencyTab).toBe('tips')
    expect(target.querySelector('.sub-findings')?.textContent).toContain('Subagents do not hurt')

    tabs[2].click()
    await settle()
    expect(app.efficiencyTab).toBe('experiments')
  })
})
