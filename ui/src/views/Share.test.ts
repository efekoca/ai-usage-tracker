// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppInfo, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  projects: vi.fn(),
  models: vi.fn(),
  exportData: vi.fn(),
  report: vi.fn(),
  planValue: vi.fn(),
  plans: vi.fn(),
  sessions: vi.fn(),
  earlierTotals: vi.fn(),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }))
vi.mock('../lib/dialogs', () => ({ saveAs: vi.fn() }))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}), providersOf: () => [] }))

const { app } = await import('../lib/store.svelte')
const { default: Share } = await import('./Share.svelte')

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'share'
  app.shareTab = 'export'
  app.period = { kind: 'days7' }
  app.filter = { tools: ['codex'] }
  app.accounts = []
  app.info = { platform: 'macos', reports_dir: '/tmp/reports' } as unknown as AppInfo
  app.settings = { hide_project_names: false, weekly_report_auto: false, weekly_report_dir: '', enabled_sources: ['codex'] } as unknown as Settings
  mocks.projects.mockResolvedValue([])
  mocks.models.mockResolvedValue([])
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

describe('the Share page', () => {
  it('shows three ARIA tabs and initializes Export data with the active period and filter scope', async () => {
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(Share, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    const tabs = [...target.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    expect(tabs.map((b) => b.textContent?.trim())).toEqual(['Summary cards', 'PDF report', 'Export data'])

    const scope = target.querySelector('#share-export .scope')?.textContent ?? ''
    expect(scope).toContain('7 days')
    expect(scope).toContain('Codex')

    app.filter = { tools: ['opencode'], clients: ['openrouter'] }
    const target2 = document.body.appendChild(document.createElement('div'))
    const c2 = mount(Share, { target: target2 })
    done.push(() => {
      unmount(c2)
      target2.remove()
    })
    await settle()
    const scope2 = target2.querySelector('#share-export .scope')?.textContent ?? ''
    expect(scope2).toContain('OpenCode')
    expect(scope2).toContain('OpenRouter')

    tabs[1].click()
    await settle()
    expect(app.shareTab).toBe('pdf')
    expect(target.textContent).toContain('PDF report')
  })

  it('keeps the card when the plan value cannot be read', async () => {
    app.shareTab = 'cards'
    const totals = {
      events: 3,
      tokens: { input: 10, cache_read: 0, cache_write: 0, cache_write_1h: 0, output: 5, reasoning: 0 },
      total_tokens: 15,
      cost: { input: 0, output: 0, cache_read: 0, cache_write: 0, web_search: 0 },
      cost_usd: 0,
      unpriced_events: 0,
      unpriced_tokens: 0,
      cache_read_with_writes: 0,
      cache_write_with_reads: 0,
      cache_savings_usd: 0,
    }
    mocks.report.mockResolvedValue({ totals, days_in_range: 30, active_days: 2, by_model: [], by_project: [], by_tool: [{ key: 'codex', label: 'codex', hidden: false, totals }], daily: [], heatmap: [], hourly: [] })
    mocks.planValue.mockRejectedValue('plan service down')
    mocks.plans.mockResolvedValue(null)
    mocks.sessions.mockResolvedValue({ sessions: [] })
    mocks.earlierTotals.mockResolvedValue(null)
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(Share, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()
    expect(mocks.planValue).toHaveBeenCalled()
    expect(target.textContent).not.toContain('plan service down')
    expect(target.querySelector('canvas')).not.toBeNull()
  })

  it('asks for one file at a time and says why a save dialog failed', async () => {
    const { saveAs } = await import('../lib/dialogs')
    let answer: (v: string | null) => void = () => {}
    vi.mocked(saveAs).mockReturnValueOnce(new Promise((r) => (answer = r)))
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(Share, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()
    const save = () => [...target.querySelectorAll<HTMLButtonElement>('#share-export button')].find((b) => b.textContent?.trim() === 'Save')!
    save().click()
    save().click()
    flushSync()
    expect(saveAs).toHaveBeenCalledTimes(1)
    expect(save().disabled).toBe(true)
    answer(null)
    await settle()
    expect(save().disabled).toBe(false)
    expect(mocks.exportData).not.toHaveBeenCalled()

    vi.mocked(saveAs).mockRejectedValueOnce('dialog unavailable')
    save().click()
    await settle()
    expect(target.querySelector('#share-export [role="alert"]')?.textContent).toContain('dialog unavailable')
    expect(save().disabled).toBe(false)
  })
})
