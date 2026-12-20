// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { LiveCache, PanelData, PanelModule, Settings } from '../../lib/api'

const refreshCache = vi.hoisted(() => vi.fn(() => new Promise<void>(() => {})))
vi.mock('../../lib/api', async (orig) => ({ ...(await orig<typeof import('../../lib/api')>()), api: { refreshCache } }))

const { default: PanelGrid } = await import('./PanelGrid.svelte')
const { tileWindows } = await import('../../lib/panelLimits')

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
})

// the tile itself counts down by the real clock
const now = Date.now()
const cache = (i: number) => ({ session_id: `s${i}`, project: `p${i}`, branch: null, title: null, model: 'claude-opus-5-5', client: 'cli', ttl_ms: 3_600_000, expires_ms: now + (i + 1) * 600_000, started_ms: now - 3_600_000, tokens: 1000, refresh_usd: 0.1, rewrite_usd: 1, refreshable: true, refreshing: false, refresh_failed: false, unasked: false, auto: false, auto_capped: false, refreshes: 0, refreshes_usd: 0 }) as LiveCache
const tile = { kind: 'caches', provider: '', pool: '', window: '', period: '', action: '', size: 't', style: '', account: '' } as PanelModule
const settings = { cache_timer: true, limit_display: 'used', panel: { value: 'app' } } as unknown as Settings

function render(caches: number, timer = true) {
  const target = document.body.appendChild(document.createElement('div'))
  const data = { caches: Array.from({ length: caches }, (_, i) => cache(i)), cache_refresh: true } as unknown as PanelData
  const c = mount(PanelGrid, { target, props: { modules: [tile], data, settings: { ...settings, cache_timer: timer }, now } })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  const cell = target.querySelector<HTMLElement>('.cell')!
  return { span: cell.style.getPropertyValue('grid-row'), tall: !!target.querySelector('.mod.caches.t'), rows: target.querySelectorAll('.crow').length }
}

describe('the tall Live caches tile', () => {
  it('is as tall as its conversations, up to three', () => {
    expect(render(0)).toEqual({ span: 'span 1', tall: false, rows: 0 })
    expect(render(1)).toEqual({ span: 'span 1', tall: false, rows: 1 })
    expect(render(2)).toEqual({ span: 'span 2', tall: true, rows: 2 })
    expect(render(3)).toEqual({ span: 'span 3', tall: true, rows: 3 })
    expect(render(5)).toEqual({ span: 'span 3', tall: true, rows: 3 })
  })

  it('takes one row while cache time left is off', () => {
    expect(render(4, false)).toEqual({ span: 'span 1', tall: false, rows: 0 })
  })

  it('sends one refresh for a row while the first is under way', () => {
    render(1)
    const button = document.querySelector<HTMLButtonElement>('.crow .rf')!
    button.click()
    flushSync()
    button.click()
    flushSync()
    expect(refreshCache).toHaveBeenCalledTimes(1)
  })
})

describe('a provider tile', () => {
  const limit = (provider: string, window: string) => ({ provider, limit_id: '', window, used_pct: 10, state: 'fresh', resets_at: null, forecast: null, account: null, active: true, blocked: false })
  const data = (...l: ReturnType<typeof limit>[]) => ({ limits: l }) as unknown as PanelData

  it("shows the plan's own window when it has no 5-hour or weekly one", () => {
    expect(tileWindows(data(limit('openai', 'thirty_day')), 'openai', '')).toEqual(['thirty_day'])
    expect(tileWindows(data(limit('openai', 'thirty_day'), limit('openai', 'one_day')), 'openai', ''), 'shortest first').toEqual(['one_day', 'thirty_day'])
    expect(tileWindows(data(limit('anthropic', 'five_hour'), limit('anthropic', 'seven_day')), 'anthropic', '')).toEqual(['five_hour', 'seven_day'])
    expect(tileWindows(data(), 'openai', ''), 'nothing read yet').toEqual(['five_hour', 'seven_day'])
    expect(tileWindows(data(limit('anthropic', 'five_hour'), limit('anthropic', 'seven_day'), limit('anthropic', 'seven_day_fable')), 'anthropic', '')).toEqual(['five_hour', 'seven_day'])
    expect(tileWindows(data(limit('anthropic', 'seven_day_fable')), 'anthropic', ''), "the Fable week has a tile of its own").toEqual(['five_hour', 'seven_day'])
  })

  it("Claude's Fable week names its model beside the Claude logo", () => {
    const fable = { ...tile, kind: 'limit', provider: 'anthropic', window: 'seven_day_fable', size: 'w', style: 'ring' } as PanelModule
    const target = document.body.appendChild(document.createElement('div'))
    const s = { ...settings, widget: { warn_at: 80, high_at: 95 }, panel: { value: 'app', modules: [fable] }, account_names: {} } as unknown as Settings
    const c = mount(PanelGrid, { target, props: { modules: [fable], data: data(limit('anthropic', 'seven_day_fable')), settings: s, now } })
    flushSync()
    done.push(() => {
      unmount(c)
      target.remove()
    })
    expect(target.querySelector('.mod.limit .lbl')?.textContent).toBe('Fable')
    expect(target.querySelector('.mod.limit .unit')?.textContent).toBe('Week')
  })

  it('tints the brand icon only when tint_icons is enabled', () => {
    const mod = { ...tile, kind: 'limit', provider: 'anthropic', window: 'five_hour', size: 'w', style: 'ring' } as PanelModule
    const renderTint = (tint_icons: boolean) => {
      const target = document.body.appendChild(document.createElement('div'))
      const s = { ...settings, tint_icons, provider_colors: { anthropic: '#d97757' }, widget: { warn_at: 80, high_at: 95 }, panel: { value: 'app', modules: [mod] }, account_names: {} } as unknown as Settings
      const c = mount(PanelGrid, { target, props: { modules: [mod], data: data(limit('anthropic', 'five_hour')), settings: s, now } })
      flushSync()
      done.push(() => {
        unmount(c)
        target.remove()
      })
      return target.querySelector<SVGElement>('.logo svg.brand')?.style.color ?? ''
    }
    expect(renderTint(true)).toBe('#d97757')
    expect(renderTint(false)).toBe('')
  })

  it('resets the 6s refresh error timeout on overwrite and cleans up on unmount', async () => {
    vi.useFakeTimers()
    try {
      const target = document.body.appendChild(document.createElement('div'))
      const d = { caches: [cache(0)], cache_refresh: true } as unknown as PanelData
      const c = mount(PanelGrid, { target, props: { modules: [tile], data: d, settings: { ...settings, cache_timer: true }, now } })
      flushSync()
      const btn = () => target.querySelector<HTMLButtonElement>('.crow .rf')!

      refreshCache.mockRejectedValueOnce('first')
      btn().click()
      await vi.advanceTimersByTimeAsync(4000)
      flushSync()
      expect(target.querySelector('.crow .sub.bad')?.textContent).toContain('first')

      refreshCache.mockRejectedValueOnce('second')
      btn().click()
      await vi.advanceTimersByTimeAsync(3000)
      flushSync()
      expect(target.querySelector('.crow .sub.bad')?.textContent).toContain('second')

      unmount(c)
      target.remove()
      await vi.advanceTimersByTimeAsync(10_000)
    } finally {
      vi.useRealTimers()
    }
  })

  it('draws elapsed-time pace markers on horizontal and vertical limit bar tiles', () => {
    const provBar = { ...tile, kind: 'provider', provider: 'anthropic', size: 'm', style: 'bar' } as PanelModule
    const smallBar = { ...tile, kind: 'limit', provider: 'anthropic', window: 'five_hour', size: 's', style: 'bar' } as PanelModule
    const five = { ...limit('anthropic', 'five_hour'), window_minutes: 300, used_pct: 87, resets_at: Math.round((now + 37 * 60_000) / 1000) }
    const week = { ...limit('anthropic', 'seven_day'), window_minutes: 10080, used_pct: 61, resets_at: Math.round((now + 33 * 3600_000) / 1000) }

    const renderMode = (limit_display: 'used' | 'remaining') => {
      const target = document.body.appendChild(document.createElement('div'))
      const s = { ...settings, limit_display, widget: { warn_at: 80, high_at: 95 }, panel: { value: 'app', modules: [provBar, smallBar] }, account_names: {} } as unknown as Settings
      const c = mount(PanelGrid, { target, props: { modules: [provBar, smallBar], data: { limits: [five, week] } as unknown as PanelData, settings: s, now } })
      flushSync()
      done.push(() => {
        unmount(c)
        target.remove()
      })
      const vmarkVal = target.querySelector<HTMLElement>('.vmark')!.style.getPropertyValue('--mark')
      return {
        marks: [...target.querySelectorAll<HTMLElement>('.bar-wrap .mark')].map((el) => Math.round(Number.parseFloat(el.style.left))),
        vmark: Math.round(Number.parseFloat(vmarkVal)),
      }
    }

    expect(renderMode('used')).toEqual({ marks: [88, 80], vmark: 88 })
    expect(renderMode('remaining')).toEqual({ marks: [12, 20], vmark: 12 })
  })
})
