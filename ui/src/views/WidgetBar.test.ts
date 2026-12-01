// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppInfo, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  listFonts: vi.fn(),
  hotkeyStatus: vi.fn(),
  widgetData: vi.fn(),
  panelData: vi.fn(),
  trayPreview: vi.fn(),
  saveSettings: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}), PROVIDERS: ['anthropic', 'openai', 'google'] }))

const { app } = await import('../lib/store.svelte')
const { default: WidgetBar } = await import('./WidgetBar.svelte')

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'widget'
  app.widgetTab = 'widget'
  app.info = { platform: 'macos' } as unknown as AppInfo
  app.accounts = []
  app.settings = {
    limit_display: 'used',
    provider_colors: {},
    tint_icons: false,
    account_names: {},
    show_in_dock: true,
    cache_timer: true,
    cache_widget: true,
    cache_menubar: true,
    widget: {
      visible: true, opacity: 0.85, size: 'm', scale: 1, x: null, y: null, points: false, anchor: 'bottom-right', auto_hide_fullscreen: true,
      layout: 'horizontal', items: [{ kind: 'primary', enabled: true }], providers: [], provider_order: ['anthropic', 'google', 'openai'],
      antigravity_pool: 'fullest', accounts: [], primary_period: 'today', primary_metric: 'tokens', limit_style: 'ring', theme: 'system', accent: '',
      corner_radius: 14, border: true, shadow: false, show_labels: true, show_icons: false, show_reset_time: false, warn_at: 70, high_at: 90,
      always_on_top: true, lock_position: false, click_action: 'open_dashboard', font_family: '', text_scale: 1, number_scale: 1, number_weight: 700,
      tabular_nums: true, hotkey: 'Ctrl+Alt+Shift+W',
    },
    tray: { show_percent: false, mark: 'number', tool_color: true, limit: '', title: false, items: [], label: 'short', value: 'app', reset: 'none', style: 'percent', separator: ' · ', prefix: '', suffix: '', warn_mark: true, hide_icon: false },
    panel: { modules: [], value: 'app' },
  } as unknown as Settings
  mocks.listFonts.mockResolvedValue([])
  mocks.hotkeyStatus.mockResolvedValue({ hotkey: 'Ctrl+Alt+Shift+W', error: null, desktop: false })
  mocks.widgetData.mockResolvedValue(null)
  mocks.panelData.mockResolvedValue(null)
  mocks.trayPreview.mockResolvedValue({ title: '', parts: [], catalog: [], icon: null })
  mocks.saveSettings.mockImplementation(async (s: Settings) => s)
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

describe('the Indicators page', () => {
  it('shows two ARIA tabs named for the platform, uses Size for the slider and folds advanced options', async () => {
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(WidgetBar, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    expect(target.querySelector('h1')?.textContent).toBe('Indicators')
    const tabs = [...target.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    expect(tabs.map((b) => b.textContent?.trim())).toEqual(['Widget', 'Menu bar'])
    expect(target.querySelector('input[aria-label="Size"]')).not.toBeNull()
    expect(target.querySelector('details.advanced')?.hasAttribute('open')).toBe(false)

    tabs[1].click()
    await settle()
    expect(app.widgetTab).toBe('menubar')
  })
})

const show = async () => {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(WidgetBar, { target })
  done.push(() => {
    unmount(c)
    target.remove()
  })
  await settle()
  return target
}

describe('the menu bar tab', () => {
  it('adds a text item again after it was removed', async () => {
    app.widgetTab = 'menubar'
    app.settings!.tray.title = true
    const target = await show()
    const picker = () => target.querySelector<HTMLButtonElement>('button.trigger[aria-label="Add an item"]')!
    const pick = async (label?: string) => {
      picker().click()
      await settle()
      const options = [...document.querySelectorAll<HTMLElement>('[role="option"]')]
      const o = label ? options.find((x) => x.querySelector('.lbl')?.textContent === label)! : options[0]
      const name = o.querySelector('.lbl')!.textContent!
      o.click()
      await settle()
      return name
    }

    expect(picker().textContent?.trim()).toBe('Add an item')
    const name = await pick()
    expect([...target.querySelectorAll('.chip .cn')].map((x) => x.textContent)).toEqual([name])
    expect(picker().textContent?.trim(), 'back to its placeholder').toBe('Add an item')

    target.querySelector<HTMLButtonElement>('.chip .cb.x')!.click()
    await settle()
    expect(target.querySelectorAll('.chip')).toHaveLength(0)
    await pick(name)
    expect([...target.querySelectorAll('.chip .cn')].map((x) => x.textContent)).toEqual([name])
  })

  it('puts the panel back and says so when its layout cannot be saved', async () => {
    app.widgetTab = 'menubar'
    mocks.saveSettings.mockRejectedValue('disk_full')
    const target = await show()
    target.querySelector<HTMLButtonElement>('.gallery button.round:not(.on)')!.click()
    await settle()
    expect(target.querySelectorAll('.glass [data-tile]')).toHaveLength(1)

    await new Promise((r) => setTimeout(r, 300))
    await settle()
    expect(target.querySelector('[role="alert"]')?.textContent).toContain('disk_full')
    expect(target.querySelectorAll('.glass [data-tile]')).toHaveLength(0)
  })

  it('moves the size choice with the arrow keys, one Tab stop for the group', async () => {
    app.widgetTab = 'menubar'
    app.settings!.panel.modules = [{ kind: 'usage', provider: '', pool: '', window: '', period: 'today', action: '', size: 'w', style: '', account: '' }]
    const target = await show()
    target.querySelector<HTMLButtonElement>('.glass .hit')!.click()
    await settle()
    const radios = () => [...target.querySelectorAll<HTMLButtonElement>('.sizes [role="radio"]')]
    expect(radios().map((r) => r.tabIndex)).toEqual([-1, 0, -1])
    radios()[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }))
    await settle()
    expect(radios().map((r) => r.getAttribute('aria-checked'))).toEqual(['false', 'false', 'true'])
    expect(document.activeElement).toBe(radios()[2])
  })
})

describe('the widget tab', () => {
  it('puts a provider missing from the saved order last and lists only the providers read', async () => {
    const { t } = await import('../lib/i18n.svelte')
    const period = { tokens: 0, cost_usd: 0, has_unpriced: false, tools: [] }
    mocks.widgetData.mockResolvedValue({ today: period, days7: period, month1: period, limits: [], providers: ['anthropic', 'google'], opencode: false, accounts: [], updated_ms: 0, cache: null })
    app.settings!.widget.provider_order = ['google']
    app.accounts = (['anthropic', 'openai'] as const).map((provider, i) => ({ provider, id: `a${i}`, first_ms: 0, last_ms: 0, requests: 1, active: true, read_plan: null }))
    const target = await show()

    const names = [...target.querySelectorAll(`ul[aria-label="${t('ws.providers')}"] .iname`)].map((x) => x.textContent)
    expect(names).toEqual([t('provider.google'), t('provider.anthropic')])
    expect(target.querySelector(`ul[aria-label="${t('accounts.title.anthropic')}"]`)).not.toBeNull()
    expect(target.querySelector(`ul[aria-label="${t('accounts.title.openai')}"]`), 'Codex is not read').toBeNull()
  })

  it('shows no empty provider list when only OpenCode is read', async () => {
    const { t } = await import('../lib/i18n.svelte')
    const period = { tokens: 0, cost_usd: 0, has_unpriced: false, tools: [] }
    mocks.widgetData.mockResolvedValue({ today: period, days7: period, month1: period, limits: [], providers: [], opencode: true, accounts: [], updated_ms: 0, cache: null })
    const target = await show()
    expect(target.querySelector(`ul[aria-label="${t('ws.providers')}"]`)).toBeNull()
  })
})
