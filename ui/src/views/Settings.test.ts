// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppInfo, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  saveSettings: vi.fn(),
  cliCommand: vi.fn(),
  projects: vi.fn(),
  pricing: vi.fn(),
  models: vi.fn(),
  catalogPrices: vi.fn(),
  cacheProjectChoices: vi.fn(),
  cacheRefreshInfo: vi.fn(),
  testNotification: vi.fn(),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({ ask: vi.fn(), open: vi.fn() }))
vi.mock('../lib/dialogs', () => ({ saveAs: vi.fn() }))
vi.mock('../lib/api', () => ({
  api: mocks,
  on: () => Promise.resolve(() => {}),
  PROVIDERS: ['anthropic', 'openai', 'google'],
  providersOf: () => ['anthropic', 'openai'],
}))

const { app, navigate } = await import('../lib/store.svelte')
const { default: SettingsView } = await import('./Settings.svelte')

const baseSettings = (): Settings =>
  ({
    onboarded: true,
    enabled_sources: ['claude_code', 'codex'],
    language: 'en',
    theme: 'system',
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
    cache_timer: true,
    cache_widget: true,
    cache_menubar: true,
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
    widget: { warn_at: 70, high_at: 90, visible: true, hotkey: 'Ctrl+Alt+Shift+W' },
    notify: { enabled: true, early: 'warn', full: true, reset: true, five_hour: true, seven_day: true, unused: true, budget: true, resume: true, handoff: true, sign_in: true, cache: true, route: true },
  }) as unknown as Settings

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'settings'
  app.settingsTab = 'general'
  app.period = { kind: 'days7' }
  app.filter = { tools: ['codex'] }
  app.info = { version: '1.7.4', platform: 'macos', data_dir: '/tmp/data', reports_dir: '/tmp/reports', accent_color: null, supports_mica: false } as unknown as AppInfo
  app.settings = baseSettings()
  app.accounts = []
  mocks.saveSettings.mockImplementation(async (s: Settings) => s)
  mocks.cliCommand.mockResolvedValue('ai-usage-tracker --json')
  mocks.projects.mockResolvedValue([])
  mocks.pricing.mockResolvedValue({ file: { updated_at: '2026-11-01', models: [], sources: {}, user_aliases: {} }, origin: 'bundled', base: [], status: null, can_update: false })
  mocks.models.mockResolvedValue([])
  mocks.catalogPrices.mockResolvedValue([])
  mocks.cacheProjectChoices.mockResolvedValue([])
  mocks.cacheRefreshInfo.mockResolvedValue({ installed: false, settings_file: '', hooks_off: null, today: 0, today_usd: 0 })
})
afterEach(() => {
  done.forEach((d) => d())
  done = []
  vi.clearAllMocks()
})

const settle = async () => {
  for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}

async function render() {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(SettingsView, { target })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('the Settings page', () => {
  it('shows six sections in the list and switches between them', async () => {
    const t = await render()
    const tabs = [...t.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    expect(tabs).toHaveLength(6)
    expect(t.querySelector('#settings-general')).not.toBeNull()
    expect(t.querySelector('#settings-notify')).toBeNull()

    tabs.find((b) => b.dataset.tab === 'notify')!.click()
    await settle()
    expect(t.querySelector('#settings-notify-thresholds')).not.toBeNull()
    expect(t.querySelector('#settings-notify')).not.toBeNull()
  })

  it('shows the active export scope and full-archive backup note in Privacy and data', async () => {
    navigate('settings:data')
    const t = await render()
    const text = t.querySelector('#settings-data')?.textContent ?? ''
    expect(text).toContain('7 days')
    expect(text).toContain('Codex')
    expect(text).toContain('independent of period and filters')
  })
})
