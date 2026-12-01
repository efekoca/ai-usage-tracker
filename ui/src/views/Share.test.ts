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

    tabs[1].click()
    await settle()
    expect(app.shareTab).toBe('pdf')
    expect(target.textContent).toContain('PDF report')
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
