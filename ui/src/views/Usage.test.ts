// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ProjectRow, Report, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  dayDetail: vi.fn(),
  agentsTools: vi.fn(),
  projectsForSettings: vi.fn(),
  setProjectHidden: vi.fn(),
  branches: vi.fn(),
  report: vi.fn(),
  limits: vi.fn(),
  accounts: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: Usage } = await import('./Usage.svelte')

const report: Report = {
  range: { from_ms: 0, to_ms: Date.now() },
  totals: { events: 5, total_tokens: 100_000, cost_usd: 4, unpriced_events: 0, tokens: { input: 20_000, output: 10_000, cache_read: 60_000, cache_write: 10_000, cache_write_1h: 0, reasoning: 0 }, cost: { input: 1, output: 1, cache_read: 1, cache_write: 1, web_search: 0 } },
  previous: { events: 0, total_tokens: 0, cost_usd: 0 },
  daily: [{ date: '2026-11-28', tokens: 100_000, cost_usd: 4, events: 5, by_tool: { claude_code: 100_000 }, cost_by_tool: { claude_code: 4 }, prompt_tokens: 90_000, cache_read: 60_000, cache_write: 10_000, cache_savings_usd: 1 }],
  hourly: [],
  by_tool: [],
  by_client: [],
  by_model: [],
  by_project: [{ key: '1', label: 'alpha', hidden: false, totals: { events: 5, total_tokens: 100_000, cost_usd: 4, unpriced_events: 0 } }],
  heatmap: Array.from({ length: 7 }, () => Array(24).fill(0)),
  unpriced_models: [],
  catalog_models: [],
  by_accuracy: {},
} as unknown as Report

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'usage'
  app.usageTab = 'time'
  app.settings = { onboarded: true, primary_metric: 'tokens', hide_project_names: false } as unknown as Settings
  app.report = report
  mocks.dayDetail.mockResolvedValue({ date: '2026-11-28', totals: report.totals, sessions: 1, first_ms: null, last_ms: null, hourly: [], by_tool: [], by_model: [], by_project: [], limit_peaks: [] })
  mocks.agentsTools.mockResolvedValue({ agents: [], tools: [], filtered_by_session: false })
  mocks.projectsForSettings.mockResolvedValue([{ id: 1, name: 'alpha', path: '/work/alpha', hidden: false } satisfies ProjectRow])
  mocks.branches.mockResolvedValue({ rows: [], events_with_branch: 0, events_without_branch: 0 })
  mocks.setProjectHidden.mockResolvedValue(undefined)
  mocks.report.mockResolvedValue(report)
  mocks.limits.mockResolvedValue([])
  mocks.accounts.mockResolvedValue([])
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

describe('the Usage page', () => {
  it('switches between Time, Models and tools, and Projects via ARIA tabs and hides a project via its row menu', async () => {
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(Usage, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    const tabs = [...target.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    expect(tabs.map((b) => b.textContent?.trim())).toEqual(['Time', 'Models and tools', 'Projects'])
    expect(tabs[0].getAttribute('aria-selected')).toBe('true')

    tabs[2].click()
    await settle()
    expect(app.usageTab).toBe('projects')
    expect(target.querySelector('.list-card')?.textContent).toContain('alpha')

    target.querySelector<HTMLButtonElement>('.menu-wrap > button')!.click()
    flushSync()
    const item = target.querySelector<HTMLButtonElement>('[role="menuitem"]')!
    expect(item.textContent?.trim()).toBe('Hide name')
    item.click()
    await settle()
    expect(mocks.setProjectHidden).toHaveBeenCalledWith(1, true)
  })
})
