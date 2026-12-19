// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppInfo, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  saveSettings: vi.fn(),
  cliCommand: vi.fn(),
  projects: vi.fn(),
  pricing: vi.fn(),
  savePricing: vi.fn(),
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

  it('clears the unsaved note when an edit is typed back, and drops a match to a price that is removed', async () => {
    const listed = { id: 'claude-x', provider: 'anthropic', aliases: [], input: 3, output: 15, cache_read: 0.3, cache_write_5m: 3.75, cache_write_1h: 6, verified_at: null, notes: null }
    const own = { ...listed, id: 'my-model', provider: 'custom' }
    mocks.pricing.mockResolvedValue({ file: { updated_at: '2026-11-01', models: [listed, own], sources: {}, user_aliases: { 'other-model': 'my-model' } }, origin: 'user', base: [listed], status: null, can_update: false })
    mocks.savePricing.mockResolvedValue(undefined)
    navigate('settings:pricing')
    const t = await render()
    const note = () => t.querySelector('.bar-note')?.textContent ?? ''
    const cell = t.querySelector<HTMLInputElement>('input[aria-label="claude-x: Input"]')!

    cell.value = '4'
    cell.dispatchEvent(new Event('change', { bubbles: true }))
    flushSync()
    expect(note()).toBe('You have unsaved changes.')
    cell.value = '3'
    cell.dispatchEvent(new Event('change', { bubbles: true }))
    flushSync()
    expect(note()).toBe('')

    t.querySelector<HTMLButtonElement>('button[aria-label="Remove: my-model"]')!.click()
    flushSync()
    ;[...t.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Save prices')!.click()
    await settle()
    expect(mocks.savePricing.mock.calls[0][0].user_aliases).toEqual({})
  })

  it('saves a price typed into a cell before the cell is left, keeps edits across tabs, and holds a cell that is not a price', async () => {
    const listed = { id: 'claude-x', provider: 'anthropic', aliases: [], input: 3, output: 15, cache_read: 0.3, cache_write_5m: 3.75, cache_write_1h: 6, verified_at: null, notes: null }
    mocks.pricing.mockResolvedValue({ file: { updated_at: '2026-11-01', models: [listed], sources: {}, user_aliases: {} }, origin: 'bundled', base: [listed], status: null, can_update: false })
    mocks.savePricing.mockResolvedValue(undefined)
    navigate('settings:pricing')
    const t = await render()
    const save = () => [...t.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Save prices')!
    const cell = (k: string) => t.querySelector<HTMLInputElement>(`input[aria-label="claude-x: ${k}"]`)!
    expect(save().disabled).toBe(true)
    cell('Input').value = '4'
    cell('Input').dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(save().disabled, 'Save works while the cell still has the focus').toBe(false)
    cell('Input').dispatchEvent(new Event('change', { bubbles: true }))
    flushSync()

    t.querySelector<HTMLButtonElement>('[data-tab="general"]')!.click()
    await settle()
    t.querySelector<HTMLButtonElement>('[data-tab="pricing"]')!.click()
    await settle()
    expect(cell('Input').value).toBe('4')
    expect(t.querySelector('#settings-pricing .bar-note')?.textContent).toBe('You have unsaved changes.')

    cell('Output').value = 'x'
    cell('Output').dispatchEvent(new Event('change', { bubbles: true }))
    flushSync()
    expect(cell('Output').value, 'the text stays so it can be fixed').toBe('x')
    expect(cell('Output').getAttribute('aria-invalid')).toBe('true')
    expect(document.getElementById(cell('Output').getAttribute('aria-describedby')!)?.textContent).toContain('claude-x (Output)')
    expect(save().disabled).toBe(true)
    cell('Cache read').value = 'y'
    cell('Cache read').dispatchEvent(new Event('change', { bubbles: true }))
    flushSync()
    expect(document.getElementById(cell('Cache read').getAttribute('aria-describedby')!)?.textContent, 'each cell names itself').toContain('claude-x (Cache read)')

    t.querySelector<HTMLButtonElement>('[data-tab="general"]')!.click()
    await settle()
    t.querySelector<HTMLButtonElement>('[data-tab="pricing"]')!.click()
    await settle()
    expect([cell('Output').value, cell('Cache read').value], 'the text that is not a price outlives the tab').toEqual(['x', 'y'])
    expect(cell('Output').getAttribute('aria-invalid')).toBe('true')
    expect(save().disabled).toBe(true)
    cell('Cache read').value = '0.3'
    cell('Cache read').dispatchEvent(new Event('change', { bubbles: true }))
    // typed back to a price, Save works before the cell is left (a click there does not always take the focus)
    cell('Output').focus()
    cell('Output').value = '16'
    cell('Output').dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(save().disabled).toBe(false)
    cell('Output').addEventListener('blur', () => cell('Output').dispatchEvent(new Event('change', { bubbles: true })), { once: true })
    save().click()
    await settle()
    const sent = mocks.savePricing.mock.calls[0][0].models[0]
    expect([sent.input, sent.output]).toEqual([4, 16])
  })

  it('keeps a price typed into a cell when the tab is left before the cell is', async () => {
    const listed = { id: 'claude-y', provider: 'anthropic', aliases: [], input: 3, output: 15, cache_read: 0.3, cache_write_5m: 3.75, cache_write_1h: 6, verified_at: null, notes: null }
    mocks.pricing.mockResolvedValue({ file: { updated_at: '2026-11-01', models: [listed], sources: {}, user_aliases: {} }, origin: 'bundled', base: [listed], status: null, can_update: false })
    navigate('settings:pricing')
    const t = await render()
    const cell = (k: string) => t.querySelector<HTMLInputElement>(`input[aria-label="claude-y: ${k}"]`)!
    // as WebKit does when a tab is clicked: no change event reaches the cell
    cell('Input').value = '5'
    cell('Input').dispatchEvent(new Event('input', { bubbles: true }))
    t.querySelector<HTMLButtonElement>('[data-tab="general"]')!.click()
    await settle()
    t.querySelector<HTMLButtonElement>('[data-tab="pricing"]')!.click()
    await settle()
    expect(cell('Input').value).toBe('5')
    expect(t.querySelector('#settings-pricing .bar-note')?.textContent).toBe('You have unsaved changes.')

    // a cell marked as no price, fixed and left the same way
    cell('Output').value = 'x'
    cell('Output').dispatchEvent(new Event('change', { bubbles: true }))
    flushSync()
    cell('Output').value = '16'
    cell('Output').dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(cell('Output').getAttribute('aria-invalid'), 'no longer marked once it is a price').toBeNull()
    t.querySelector<HTMLButtonElement>('[data-tab="general"]')!.click()
    await settle()
    t.querySelector<HTMLButtonElement>('[data-tab="pricing"]')!.click()
    await settle()
    expect([cell('Output').value, cell('Output').getAttribute('aria-invalid')]).toEqual(['16', null])
    const save = [...t.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Save prices')!
    expect(save.disabled).toBe(false)
  })

  it('opens the tab and its section from the list with Home and End', async () => {
    const t = await render()
    const general = t.querySelector<HTMLButtonElement>('[data-tab="general"]')!
    general.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }))
    flushSync()
    expect(app.settingsTab).toBe('about')
    const panel = t.querySelector('[role=tabpanel]')!
    expect(panel.getAttribute('aria-labelledby')).toBe('settings-tab-about')
    expect(t.querySelector('#settings-tab-about')?.getAttribute('aria-controls')).toBe(panel.id)
  })

  it('shows the full-archive backup note in Privacy and data', async () => {
    navigate('settings:data')
    const t = await render()
    const text = t.querySelector('#settings-data')?.textContent ?? ''
    expect(text).toContain('independent of period and filters')
  })

  it('formats updater last_error in AboutSection without raw URLs and toggles technical details', async () => {
    const raw = 'error sending request for url (https://github.com/efekoca/ai-usage-tracker/releases/latest/download/latest.json)'
    app.update = {
      current: '1.9.0',
      configured: true,
      checking: false,
      last_check_ms: Date.now() - 5000,
      last_error: raw,
      available: null,
      installing: false,
      downloaded: 0,
      total: null,
    }
    navigate('settings:about')
    const t = await render()
    const updates = t.querySelector('#settings-updates')!
    expect(updates.textContent).toContain('No connection to the server')
    expect(updates.textContent).not.toContain('https://')
    expect(updates.querySelector('.err-detail')).toBeNull()

    const detailsBtn = updates.querySelector<HTMLButtonElement>('.err-toggle')!
    expect(detailsBtn.getAttribute('aria-expanded')).toBe('false')
    detailsBtn.click()
    flushSync()
    expect(detailsBtn.getAttribute('aria-expanded')).toBe('true')
    expect(updates.querySelector('.err-detail')?.textContent).toBe(raw)
  })

  it('keeps Settings header error notices formatted, collapsible, and dismissible', async () => {
    const rawSave = 'failed to write /Users/alice/Library/Application Support/ai-usage-tracker/settings.json: Permission denied (os error 13)'
    mocks.saveSettings.mockRejectedValueOnce(rawSave)
    navigate('settings:data')
    const t = await render()
    const hideSwitch = t.querySelector<HTMLButtonElement>('#settings-privacy button[role=switch]')!
    hideSwitch.click()
    await settle()

    const headerNotice = t.querySelector('header.bar .notice.error')!
    expect(headerNotice.textContent).toContain('Permission was denied while accessing the file.')
    expect(headerNotice.textContent).not.toContain('/Users/alice/')
    expect(headerNotice.querySelector('.err-detail')).toBeNull()
    headerNotice.querySelector<HTMLButtonElement>('.err-toggle')!.click()
    flushSync()
    expect(headerNotice.querySelector('.err-detail')?.textContent).toBe(rawSave)

    headerNotice.querySelector<HTMLButtonElement>('button[aria-label="Close"]')!.click()
    flushSync()
    expect(t.querySelector('header.bar .notice')).toBeNull()
  })

  it('translates code:detail CLI errors via hookError in DataSection', async () => {
    mocks.cliCommand.mockRejectedValueOnce('settings_unparseable:unexpected token at line 2')
    navigate('settings:data')
    const t = await render()
    const data = t.querySelector('#settings-data')!
    expect(data.textContent).toContain('settings.json is not valid JSON (unexpected token at line 2)')
    expect(data.textContent).not.toContain('settings_unparseable:')
  })
})
