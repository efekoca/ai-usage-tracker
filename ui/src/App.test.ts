// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppInfo, Report, Settings } from './lib/api'

const mocks = vi.hoisted(() => ({
  appInfo: vi.fn(),
  getSettings: vi.fn(),
  scanStatus: vi.fn(),
  pendingView: vi.fn(),
  updateStatus: vi.fn(),
  report: vi.fn(),
  limits: vi.fn(),
  accounts: vi.fn(),
  installUpdate: vi.fn(),
  captureStatus: vi.fn(),
  cacheStatus: vi.fn(),
  handoffInfo: vi.fn(),
  limitResumeInfo: vi.fn(),
  cacheRefreshInfo: vi.fn(),
  openUrl: vi.fn(),
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({ ask: vi.fn(), open: vi.fn() }))
vi.mock('./lib/api', () => ({
  api: mocks,
  on: () => Promise.resolve(() => {}),
  PROVIDERS: ['anthropic', 'openai', 'google'],
  providersOf: () => ['anthropic', 'openai'],
}))

const { app } = await import('./lib/store.svelte')
const { default: App } = await import('./App.svelte')

const baseSettings = (): Settings =>
  ({
    onboarded: true,
    enabled_sources: ['claude_code', 'codex'],
    plans: {},
    language: 'en',
    theme: 'light',
    accent: 'app',
    currency: 'USD',
    fx_rate: 1,
    primary_metric: 'tokens',
    limit_display: 'used',
    monthly_budget_usd: 0,
    autostart: false,
    show_in_dock: true,
    show_icons: true,
    tint_icons: false,
    provider_colors: {},
    hide_project_names: false,
    price_updates: true,
    update_check: true,
    account_router: false,
    router_page: true,
    cache_timer: false,
    cache_widget: false,
    cache_menubar: false,
    cache_statusline: false,
    cache_projects: 'all',
    cache_picked: [],
    cache_auto: false,
    cache_lead: 2,
    limit_resume: false,
    limit_handoff: false,
    codex_handoff: false,
    weekly_report_auto: false,
    weekly_report_dir: '',
    dismissed_unpriced: [],
    capture: { statusline: false },
    widget: { warn_at: 70, high_at: 90, visible: false, hotkey: 'Ctrl+Alt+Shift+W' },
    notify: { enabled: false, early: 'off', full: false, reset: false, five_hour: false, seven_day: false, unused: false, budget: false, resume: false, handoff: false, sign_in: false, cache: false, route: false },
  }) as unknown as Settings

let done: (() => void)[] = []

beforeEach(() => {
  app.ready = false
  app.view = 'settings'
  app.error = ''
  app.update = null
  mocks.appInfo.mockResolvedValue({ version: '1.9.0', platform: 'macos', data_dir: '/tmp/data', reports_dir: '/tmp/reports', accent_color: null, supports_mica: false } as unknown as AppInfo)
  mocks.getSettings.mockResolvedValue(baseSettings())
  mocks.scanStatus.mockResolvedValue({ running: false, done: 0, total: 0, errors: [] })
  mocks.pendingView.mockResolvedValue(null)
  mocks.updateStatus.mockResolvedValue(null)
  mocks.report.mockResolvedValue({} as unknown as Report)
  mocks.limits.mockResolvedValue([])
  mocks.accounts.mockResolvedValue([])
  mocks.captureStatus.mockResolvedValue(null)
  mocks.cacheStatus.mockResolvedValue(null)
  mocks.handoffInfo.mockResolvedValue(null)
  mocks.limitResumeInfo.mockResolvedValue(null)
  mocks.cacheRefreshInfo.mockResolvedValue(null)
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

describe('App error banner', () => {
  it('formats app.error cleanly with collapsible details, retry, and dismiss buttons', async () => {
    const raw = 'error sending request for url (https://example.com/internal/report): operation timed out'
    mocks.report.mockRejectedValueOnce(raw)
    // Open directly on settings so Overview doesn't need full report fixtures
    location.hash = '#settings'

    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(App, { target })
    await settle()
    done.push(() => {
      unmount(c)
      target.remove()
      location.hash = ''
    })

    const banner = target.querySelector('.banner.error')!
    expect(banner).not.toBeNull()
    expect(banner.querySelector('.banner-text')?.textContent).toContain('The request timed out.')
    expect(banner.querySelector('.banner-text')?.textContent).not.toContain('https://')
    expect(banner.querySelector('.err-detail')).toBeNull()

    banner.querySelector<HTMLButtonElement>('.err-toggle')!.click()
    flushSync()
    expect(banner.querySelector('.err-detail')?.textContent).toBe(raw)

    // Retry reloads report and clears the error banner on success
    const before = mocks.report.mock.calls.length
    const retryBtn = [...banner.querySelectorAll<HTMLButtonElement>('.banner-actions button')][0]
    expect(retryBtn.textContent?.trim()).toBe('Try again')
    retryBtn.click()
    await settle()
    expect(mocks.report.mock.calls.length).toBeGreaterThan(before)
    expect(target.querySelector('.banner.error')).toBeNull()

    // Dismiss button clears app.error immediately
    app.error = 'database is locked'
    flushSync()
    expect(target.querySelector('.banner.error')).not.toBeNull()
    target.querySelector<HTMLButtonElement>('.banner.error button[aria-label="Close"]')!.click()
    flushSync()
    expect(app.error).toBe('')
    expect(target.querySelector('.banner.error')).toBeNull()
  })
})
