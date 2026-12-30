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
  compareModels: vi.fn(),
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
  mocks.compareModels.mockResolvedValue({ basis_events: 0, basis_tokens: 0, excluded_events: 0, actual_cost_usd: 0, actual_by_model: [], targets: [] })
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

  it('opens a model to show its use by effort and offers nothing for a model without any', async () => {
    const totals = (events: number, total_tokens: number, cost_usd: number) => ({ ...report.totals, events, total_tokens, cost_usd })
    const group = (key: string, t: Report['totals']) => ({ key, label: key, hidden: false, totals: t })
    const motion = vi.spyOn(window, 'matchMedia').mockImplementation((q) => ({ matches: q.includes('reduce'), addEventListener() {}, removeEventListener() {} }) as unknown as MediaQueryList)
    done.push(() => motion.mockRestore())
    app.usageTab = 'models'
    app.report = {
      ...report,
      by_model: [group('claude-opus-5-6', totals(4, 90_000, 3)), group('claude-haiku-4-5', totals(1, 10_000, 1))],
      by_effort: [
        { model: 'claude-opus-5-6', effort: 'xhigh', totals: totals(1, 27_000, 2) },
        { model: 'claude-opus-5-6', effort: 'max', totals: totals(2, 54_000, 0.7) },
        { model: 'claude-opus-5-6', effort: null, totals: totals(1, 9_000, 0.3) },
      ],
    }
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(Usage, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()
    const buttons = [...target.querySelectorAll<HTMLButtonElement>('.table-card .toggle-col button')]
    expect(buttons.map((b) => b.getAttribute('aria-label'))).toEqual(['By effort: claude-opus-5-6'])
    expect(target.querySelector('.main-efforts')?.textContent).toBe('max\u00a060%, xhigh\u00a030%')
    buttons[0].click()
    flushSync()
    expect(buttons[0].getAttribute('aria-expanded')).toBe('true')
    const rows = [...target.querySelectorAll('.efforts tbody tr')].map((r) => [...r.children].map((d) => d.textContent?.trim()))
    expect(rows).toEqual([
      ['max', '2', '54K', '$0.70', '60.0%'],
      ['xhigh', '1', '27K', '$2.00', '30.0%'],
      ['Not recorded', '1', '9,000', '$0.30', '10.0%'],
    ])
  })
})
