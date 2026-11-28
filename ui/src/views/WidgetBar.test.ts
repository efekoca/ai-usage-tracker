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

describe('the Widget and menu bar page', () => {
  it('shows two ARIA tabs named for the platform, uses Size for the slider and folds advanced options', async () => {
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(WidgetBar, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    expect(target.querySelector('h1')?.textContent).toBe('Widget and menu bar')
    const tabs = [...target.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    expect(tabs.map((b) => b.textContent?.trim())).toEqual(['Widget', 'Menu bar'])
    expect(target.querySelector('input[aria-label="Size"]')).not.toBeNull()
    expect(target.querySelector('details.advanced')?.hasAttribute('open')).toBe(false)

    tabs[1].click()
    await settle()
    expect(app.widgetTab).toBe('menubar')
  })
})
