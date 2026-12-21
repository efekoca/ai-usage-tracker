// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ProjectRow, Report, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  projectsForSettings: vi.fn(),
  projectDetails: vi.fn(),
  setProjectHidden: vi.fn(),
  saveSettings: vi.fn(),
  branches: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: Projects } = await import('./Projects.svelte')

const report = {
  totals: { events: 5, total_tokens: 100_000, cost_usd: 4, unpriced_events: 0, tokens: { input: 20_000, cache_read: 70_000, cache_write: 10_000, output: 0 } },
  by_project: [
    {
      key: '1',
      label: 'alpha',
      hidden: false,
      totals: { events: 5, total_tokens: 100_000, cost_usd: 4, unpriced_events: 0, cache_savings_usd: 1.5, tokens: { input: 20_000, cache_read: 70_000, cache_write: 10_000, output: 0 } },
    },
  ],
} as unknown as Report

let done: (() => void)[] = []
beforeEach(() => {
  app.settings = { onboarded: true, hide_project_names: false, currency: 'USD', fx_rate: 1, project_budgets: {} } as unknown as Settings
  app.report = report
  mocks.projectsForSettings.mockResolvedValue([{ id: 1, name: 'alpha', path: '/work/alpha', hidden: false } satisfies ProjectRow])
  mocks.projectDetails.mockResolvedValue({
    month: '2026-12-01',
    month_starts_ms: 0,
    month_ends_ms: 86_400_000 * 31,
    rows: [
      {
        key: '1',
        project_id: 1,
        totals: report.by_project[0].totals,
        active_days: 4,
        sessions: 6,
        last_seen_ms: Date.now() - 60_000,
        by_tool: [{ key: 'claude_code', label: 'claude_code', hidden: false, totals: report.by_project[0].totals }],
        top_models: [{ key: 'claude-sonnet-4-5', label: 'claude-sonnet-4-5', hidden: false, totals: report.by_project[0].totals }],
        month_spent_usd: 42,
        month_projected_usd: 84,
      },
    ],
  })
  mocks.saveSettings.mockImplementation(async (next: Settings) => next)
  mocks.branches.mockResolvedValue({ rows: [], events_with_branch: 0, events_without_branch: 0 })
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
async function show() {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Projects, { target })
  done.push(() => {
    unmount(c)
    target.remove()
  })
  await settle()
  return target
}

describe('the Projects list', () => {
  it('keeps focus on the row menu button when hiding a name fails', async () => {
    mocks.setProjectHidden.mockRejectedValue('locked')
    const target = await show()
    const trigger = target.querySelector<HTMLButtonElement>('.menu-wrap > button')!
    trigger.click()
    flushSync()
    target.querySelector<HTMLButtonElement>('[role="menuitem"]')!.click()
    await settle()

    expect(target.querySelector('[role="alert"]')?.textContent).toContain('locked')
    expect(target.querySelector('[role="menuitem"]')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('offers no per-project name menu while every name is hidden', async () => {
    app.settings = { onboarded: true, hide_project_names: true } as unknown as Settings
    const target = await show()
    expect(target.querySelector('.list-card')?.textContent).toContain('Hidden project #1')
    expect(target.querySelector('.menu-wrap')).toBeNull()
  })

  it('shows only the error when the projects cannot be read', async () => {
    app.report = { ...report, by_project: [] } as unknown as Report
    mocks.projectsForSettings.mockRejectedValue('no archive')
    const target = await show()
    expect(target.querySelector('[role="alert"]')?.textContent).toContain('no archive')
    expect(target.querySelector('.list-card')).toBeNull()
  })

  it('shows rich metrics, expands project details and saves a monthly project budget', async () => {
    const target = await show()
    expect(target.querySelector('.list-card')?.textContent).toContain('70.0%')
    expect(target.querySelector('.list-card')?.textContent).toContain('4')

    target.querySelector<HTMLButtonElement>('button.name')!.click()
    flushSync()
    const pane = target.querySelector('.detail-pane')!
    expect(pane.textContent).toContain('claude-sonnet-4-5')
    expect(pane.textContent).toContain('6')

    const input = pane.querySelector<HTMLInputElement>('.budget-form input')!
    input.value = '100'
    input.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    pane.querySelector<HTMLFormElement>('.budget-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    await settle()

    expect(mocks.saveSettings).toHaveBeenCalled()
    expect(app.settings?.project_budgets?.['1']).toBe(100)
    expect(target.querySelector('.mini-budget')?.textContent).toContain('$42.00 / $100')
  })
})
