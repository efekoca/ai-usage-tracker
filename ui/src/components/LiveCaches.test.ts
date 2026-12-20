// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { LiveCache, RefreshInfo, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  handlers: {} as Record<string, () => void>,
  liveCaches: vi.fn(),
  cacheRefreshInfo: vi.fn(),
  refreshCache: vi.fn(),
  setCacheAuto: vi.fn(),
  dropCache: vi.fn(),
  droppedCaches: vi.fn(),
  restoreCache: vi.fn(),
}))
vi.mock('../lib/api', () => ({
  api: mocks,
  on: (event: string, fn: () => void) => {
    mocks.handlers[event] = fn
    return Promise.resolve(() => {})
  },
}))

const { app } = await import('../lib/store.svelte')
const { default: LiveCaches } = await import('./LiveCaches.svelte')

const now = Date.now()
const cache = (over: Partial<LiveCache>): LiveCache => ({ session_id: 's', project: 'notes', branch: 'main', title: null, model: 'claude-opus-5-5', client: 'cli', ttl_ms: 3_600_000, expires_ms: now + 1_800_000, started_ms: now - 3_600_000, tokens: 1000, refresh_usd: 0.1, rewrite_usd: 1, refreshable: true, refreshing: false, refresh_failed: false, unasked: false, auto: false, auto_capped: false, refreshes: 0, refreshes_usd: 0, ...over })

let done: (() => void)[] = []
beforeEach(() => {
  app.settings = { cache_timer: true, cache_lead: 2 } as unknown as Settings
  mocks.cacheRefreshInfo.mockResolvedValue({ installed: true, settings_file: '', hooks_off: null, today: 0, today_usd: 0 } satisfies RefreshInfo)
  mocks.droppedCaches.mockResolvedValue([])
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

async function render(caches: LiveCache[], strip = false) {
  mocks.liveCaches.mockResolvedValue(caches)
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(LiveCaches, { target, props: { strip } })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  const row = (id: string) => [...target.querySelectorAll('li')].find((li) => li.querySelector('.name')?.textContent === id)!
  return { target, row }
}

describe('the Live caches list', () => {
  it('says what happens to each conversation', async () => {
    const { row } = await render([
      cache({ session_id: 'a', project: 'auto', auto: true }),
      cache({ session_id: 'b', project: 'failed', refresh_failed: true }),
      cache({ session_id: 'c', project: 'unasked', refreshable: false, unasked: true }),
    ])
    expect(row('auto').querySelector('.status')?.textContent).toMatch(/Refreshes at/)
    expect(row('failed').querySelector('.status')?.textContent).toContain('Not refreshed')
    expect(row('unasked').querySelector('.status')?.textContent).toMatch(/Runs out at/)
    expect(row('unasked').querySelector<HTMLButtonElement>('.go')?.title).toContain('bypassPermissions')
    expect(row('unasked').querySelector<HTMLButtonElement>('.go')?.disabled).toBe(true)
  })

  it('tells two conversations of one project and branch apart by when they started', async () => {
    const { target } = await render([
      cache({ session_id: 'a', project: 'site', started_ms: new Date(2026, 10, 26, 9, 5).getTime() }),
      cache({ session_id: 'b', project: 'site', started_ms: new Date(2026, 10, 26, 14, 40).getTime(), expires_ms: now + 600_000 }),
      cache({ session_id: 'c', project: 'notes' }),
    ])
    const meta = [...target.querySelectorAll('li .meta')].map((m) => m.textContent ?? '')
    expect(meta.filter((m) => m.includes('Since'))).toHaveLength(2)
    expect(new Set(meta.filter((m) => m.includes('Since'))).size).toBe(2)
    expect(meta.find((m) => !m.includes('Since'))).toBeDefined()
  })

  it('names a conversation by its title, with its project beside it', async () => {
    const { target } = await render([
      cache({ session_id: 'a', project: 'site', title: 'Landing page copy' }),
      cache({ session_id: 'b', project: 'site', title: 'Pricing table fixes', expires_ms: now + 600_000 }),
    ])
    const names = [...target.querySelectorAll('li .name')].map((n) => n.textContent)
    expect(names).toEqual(['Landing page copy', 'Pricing table fixes'])
    const meta = [...target.querySelectorAll('li .meta')].map((m) => m.textContent ?? '')
    expect(meta.every((m) => m.startsWith('site ') && !m.includes('Since'))).toBe(true)
  })

  it('shows why a refresh could not be asked for', async () => {
    mocks.refreshCache.mockRejectedValue('not_waiting')
    const { row } = await render([cache({ project: 'notes' })])
    row('notes').querySelector<HTMLButtonElement>('.go')!.click()
    await settle()
    expect(mocks.refreshCache).toHaveBeenCalledWith('s')
    expect(row('notes').querySelector('.status.bad')?.textContent).toContain("Claude Code isn't waiting")
  })

  it('moves the focus through the row menu from the keyboard', async () => {
    const { row } = await render([cache({ project: 'notes' })])
    const trigger = row('notes').querySelector<HTMLButtonElement>('.menu-wrap > button')!
    trigger.click()
    flushSync()
    const items = [...row('notes').querySelectorAll<HTMLElement>('[role^="menuitem"]')]
    expect(document.activeElement).toBe(items[0])
    const key = (k: string) => document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }))
    key('ArrowDown')
    expect(document.activeElement).toBe(items[1])
    key('ArrowDown')
    expect(document.activeElement).toBe(items[0])
    key('Escape')
    flushSync()
    expect(row('notes').querySelector('[role="menu"]')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('does not bring back a row the user stopped following', async () => {
    let answer: (v: LiveCache[]) => void = () => {}
    const { target, row } = await render([cache({ project: 'notes' })])
    // a reload already on its way still holds the row
    mocks.liveCaches.mockReturnValue(new Promise((r) => (answer = r)))
    mocks.dropCache.mockResolvedValue(undefined)
    mocks.handlers['data-changed']()
    row('notes').querySelector<HTMLButtonElement>('.menu-wrap > button')!.click()
    flushSync()
    ;[...row('notes').querySelectorAll<HTMLElement>('[role="menuitem"]')].at(-1)!.click()
    flushSync()
    answer([cache({ project: 'notes' })])
    await settle()
    expect(target.querySelector('li')).toBeNull()
  })

  it('brings back one conversation the user stopped following', async () => {
    const { target, row } = await render([cache({ session_id: 'a', project: 'notes' }), cache({ session_id: 'b', project: 'site' })])
    expect(target.querySelector('.dropped')).toBeNull()
    mocks.dropCache.mockResolvedValue(undefined)
    for (const name of ['notes', 'site']) {
      row(name).querySelector<HTMLButtonElement>('.menu-wrap > button')!.click()
      flushSync()
      ;[...row(name).querySelectorAll<HTMLElement>('[role="menuitem"]')].at(-1)!.click()
      flushSync()
    }
    expect(target.querySelector('li')).toBeNull()
    expect(target.querySelector('.empty')).toBeNull()
    const toggle = target.querySelector<HTMLButtonElement>('.dropped .toggle')!
    await settle()
    expect(document.activeElement, 'the keyboard stays with the rows it left').toBe(toggle)
    expect(toggle.textContent).toContain('2 conversations you stopped following')
    toggle.click()
    flushSync()
    mocks.restoreCache.mockResolvedValue(undefined)
    mocks.liveCaches.mockResolvedValue([cache({ session_id: 'b', project: 'site' })])
    mocks.droppedCaches.mockResolvedValue([cache({ session_id: 'a', project: 'notes' })])
    target.querySelector<HTMLButtonElement>('.gone-row button[aria-label="site: bring back"]')!.click()
    await settle()
    expect(mocks.restoreCache).toHaveBeenCalledWith('b')
    expect(row('site')).toBeDefined()
    expect(document.activeElement).toBe(row('site').querySelector('.menu-wrap > button'))
    expect([...target.querySelectorAll('.gone-row .name')].map((n) => n.textContent)).toEqual(['notes'])
  })

  it('shows live timers or a one-line link in strip mode and opens the Cache page', async () => {
    app.view = 'overview'
    const full = await render([cache({ project: 'notes' })], true)
    expect(full.target.querySelector('.strip-item .cname')?.textContent).toBe('notes')
    full.target.querySelector<HTMLButtonElement>('button.strip')!.click()
    expect([app.view, app.efficiencyTab]).toEqual(['efficiency', 'cache'])

    app.view = 'overview'
    const empty = await render([], true)
    expect(empty.target.querySelector('.strip-item')).toBeNull()
    expect(empty.target.querySelector('.strip-open')?.textContent).toBe('Open cache')
    empty.target.querySelector<HTMLButtonElement>('button.strip')!.click()
    expect([app.view, app.efficiencyTab]).toEqual(['efficiency', 'cache'])
  })

  it('uses action-neutral errors for auto-refresh and untrack failures', async () => {
    mocks.setCacheAuto.mockRejectedValueOnce('busy')
    mocks.dropCache.mockRejectedValueOnce('locked')
    const { row } = await render([cache({ project: 'notes' })])

    row('notes').querySelector<HTMLButtonElement>('.menu-wrap > button')!.click()
    flushSync()
    row('notes').querySelector<HTMLElement>('[role="menuitemcheckbox"]')!.click()
    await settle()
    expect(row('notes').querySelector('.status.bad')?.textContent).toBe('Something went wrong: busy')

    row('notes').querySelector<HTMLButtonElement>('.menu-wrap > button')!.click()
    flushSync()
    ;[...row('notes').querySelectorAll<HTMLElement>('[role="menuitem"]')].at(-1)!.click()
    await settle()
    expect(row('notes').querySelector('.status.bad')?.textContent).toBe('Something went wrong: locked')
  })

  it('resets the 6s error timeout on overwrite and clears timers on unmount', async () => {
    vi.useFakeTimers()
    try {
      mocks.setCacheAuto.mockRejectedValueOnce('first')
      mocks.setCacheAuto.mockRejectedValueOnce('second')
      mocks.liveCaches.mockResolvedValue([cache({ project: 'notes' })])
      const target = document.body.appendChild(document.createElement('div'))
      const c = mount(LiveCaches, { target })
      await vi.advanceTimersByTimeAsync(10)
      flushSync()
      const row = () => target.querySelector('li')!

      row().querySelector<HTMLButtonElement>('.menu-wrap > button')!.click()
      flushSync()
      row().querySelector<HTMLElement>('[role="menuitemcheckbox"]')!.click()
      await vi.advanceTimersByTimeAsync(4000)
      flushSync()
      expect(row().querySelector('.status.bad')?.textContent).toBe('Something went wrong: first')

      row().querySelector<HTMLButtonElement>('.menu-wrap > button')!.click()
      flushSync()
      row().querySelector<HTMLElement>('[role="menuitemcheckbox"]')!.click()
      await vi.advanceTimersByTimeAsync(3000)
      flushSync()
      // 7s since first error, 3s since second: second error must still be visible
      expect(row().querySelector('.status.bad')?.textContent).toBe('Something went wrong: second')

      unmount(c)
      target.remove()
      await vi.advanceTimersByTimeAsync(10_000)
    } finally {
      vi.useRealTimers()
    }
  })

  it('refreshes strip clock immediately when the first live cache arrives after idle time', async () => {
    vi.useFakeTimers()
    try {
      vi.setSystemTime(new Date('2026-12-20T10:00:00Z'))
      mocks.liveCaches.mockResolvedValue([])
      const target = document.body.appendChild(document.createElement('div'))
      const c = mount(LiveCaches, { target, props: { strip: true } })
      await vi.advanceTimersByTimeAsync(10)
      flushSync()
      expect(target.querySelector('.strip-item')).toBeNull()

      // 30 minutes pass with no live caches, then a fresh 5-minute cache arrives
      vi.setSystemTime(new Date('2026-12-20T10:30:00Z'))
      const t1 = Date.now()
      mocks.liveCaches.mockResolvedValue([cache({ project: 'fresh', ttl_ms: 300_000, expires_ms: t1 + 300_000, started_ms: t1 })])
      mocks.handlers['data-changed']()
      await Promise.resolve()
      await Promise.resolve()
      flushSync()
      expect(target.querySelector('.strip-item .time')?.textContent).toBe('5:00')

      unmount(c)
      target.remove()
    } finally {
      vi.useRealTimers()
    }
  })
})
