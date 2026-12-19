// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { Settings } from './lib/api'

const mocks = vi.hoisted(() => ({
  handlers: {} as Record<string, (payload: unknown) => void>,
  api: { appInfo: vi.fn(), getSettings: vi.fn(), panelData: vi.fn(), panelAction: vi.fn() },
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ setSize: async () => {} }), LogicalSize: class {} }))
vi.mock('./lib/api', () => ({
  api: mocks.api,
  on: (name: string, f: (payload: unknown) => void) => {
    mocks.handlers[name] = f
    return Promise.resolve(() => {})
  },
}))

const { default: Panel } = await import('./Panel.svelte')

const settings = {
  theme: 'system', accent: 'app', language: 'en', currency: 'USD', fx_rate: 1, limit_display: 'used', provider_colors: {}, account_names: {}, cache_timer: false,
  widget: { warn_at: 70, high_at: 90 },
  panel: { value: 'app', modules: [{ kind: 'action', provider: '', pool: '', window: '', period: '', action: 'rescan', size: 'w', style: '', account: '' }] },
} as unknown as Settings

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
  vi.clearAllMocks()
})

const settle = async () => {
  for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}

async function scan(errors: number) {
  mocks.api.appInfo.mockResolvedValue({ platform: 'macos' })
  mocks.api.getSettings.mockResolvedValue(settings)
  mocks.api.panelData.mockResolvedValue({ limits: [], caches: [], accounts: [], scanning: false, widget_visible: false, signed_out: [], update: null })
  mocks.api.panelAction.mockResolvedValue(undefined)
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Panel, { target })
  done.push(() => {
    unmount(c)
    target.remove()
  })
  await settle()
  const button = () => target.querySelector<HTMLButtonElement>('button.mod.action')!
  button().click()
  await settle()
  mocks.handlers['scan-finished']({ running: false, done: 1, total: 1, last_scan_ms: Date.now(), last_new_events: 0, files_seen: 1, warnings: 0, errors })
  await new Promise((r) => setTimeout(r, 1000))
  await settle()
  return button().classList.contains('done')
}

describe('the panel rescan button', () => {
  it('shows the check mark only for a scan that read everything', async () => {
    expect(await scan(0)).toBe(true)
    expect(await scan(2)).toBe(false)
  })

  it('shows an error fallback when loading settings fails instead of leaving the panel blank', async () => {
    mocks.api.appInfo.mockResolvedValue({ platform: 'macos' })
    mocks.api.getSettings.mockRejectedValue('settings unreadable')
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(Panel, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()
    expect(target.querySelector('[role="alert"]')?.textContent).toContain('settings unreadable')
  })
})
