// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  models: vi.fn(),
  projects: vi.fn(),
  report: vi.fn(),
  limits: vi.fn(),
  accounts: vi.fn(),
}))
vi.mock('../lib/api', () => ({
  api: mocks,
  on: () => Promise.resolve(() => {}),
  PROVIDERS: ['anthropic', 'openai', 'google'],
}))

const { app } = await import('../lib/store.svelte')
const { default: Toolbar } = await import('./Toolbar.svelte')

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'overview'
  app.today = '2026-11-28'
  app.period = { kind: 'days7' }
  app.periodPreset = null
  app.filter = {}
  app.accounts = []
  app.settings = { onboarded: false, language: 'en', hide_project_names: false } as unknown as Settings
  mocks.models.mockResolvedValue(['claude-opus-5-5'])
  mocks.projects.mockResolvedValue([{ id: 7, name: 'site', hidden: false }])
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
  const c = mount(Toolbar, { target })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('the Toolbar', () => {
  it('starts Custom from a range that moved on while the window was open', async () => {
    app.period = { kind: 'custom', from: '2026-11-16', to: '2026-11-22' }
    app.periodPreset = 'lastWeek'
    const t = await render()
    // what the store does for "last week" at midnight
    app.today = '2026-11-30'
    app.period = { kind: 'custom', from: '2026-11-23', to: '2026-11-29' }
    flushSync()
    t.querySelector<HTMLButtonElement>('.more-btn')!.click()
    flushSync()
    ;[...t.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')].find((b) => b.textContent?.trim() === 'Custom')!.click()
    flushSync()
    expect(app.period).toEqual({ kind: 'custom', from: '2026-11-23', to: '2026-11-29' })
  })

  it('shows three quick periods and a More menu with Last week and Last month', async () => {
    const t = await render()
    const quick = [...t.querySelectorAll('.periods > button.pbtn')].map((b) => b.textContent?.trim())
    expect(quick).toEqual(['Today', '7 days', '30 days'])

    t.querySelector<HTMLButtonElement>('.more-btn')!.click()
    flushSync()
    const items = [...t.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')]
    expect(items.map((b) => b.textContent?.trim())).toEqual(['Last week', 'Last month', '3 months', '6 months', '1 year', 'All', 'Custom'])

    items[0].click()
    flushSync()
    expect(app.period).toEqual({ kind: 'custom', from: '2026-11-16', to: '2026-11-22' })
    expect(t.querySelector('.more-btn')?.textContent?.trim()).toBe('Last week')
  })

  it('names a typed range by its kind, not by dates that match last week', async () => {
    app.period = { kind: 'custom', from: '2026-11-16', to: '2026-11-22' }
    const t = await render()
    expect(t.querySelector('.more-btn')?.textContent?.trim()).toBe('Custom')
  })

  it('closes the custom range when the period is set from elsewhere', async () => {
    app.period = { kind: 'custom', from: '2026-11-10', to: '2026-11-12' }
    const t = await render()
    expect(t.querySelector('input[type="date"]')).not.toBeNull()
    app.period = { kind: 'all' }
    flushSync()
    expect(t.querySelector('input[type="date"]')).toBeNull()
    expect(t.querySelector('.more-btn')?.textContent?.trim()).toBe('All')
  })

  it('shows each filter as a removable chip that names its kind, and Clear all, while the filter panel is closed', async () => {
    app.filter = { tools: ['codex'], projects: [7] }
    const t = await render()
    const chips = [...t.querySelectorAll<HTMLButtonElement>('.chips .chip')]
    expect(chips.map((c) => [c.querySelector('.kind')?.textContent, c.querySelector('.val')?.textContent])).toEqual([
      ['Tool', 'Codex'],
      ['Project', 'site'],
    ])

    chips[0].click()
    flushSync()
    expect(app.filter.tools).toEqual([])
    expect(app.filter.projects).toEqual([7])

    const clear = [...t.querySelectorAll<HTMLButtonElement>('.chips button')].find((b) => b.textContent?.trim() === 'Clear all')!
    clear.click()
    flushSync()
    expect(app.filter).toEqual({})
  })

  it('includes client filters in the active filter count and removable chips', async () => {
    app.filter = { clients: ['cli'] }
    const t1 = await render()
    expect(t1.querySelector('.filter-btn')?.textContent).toContain('(1)')
    expect([...t1.querySelectorAll<HTMLButtonElement>('.chips .chip')].map((c) => [c.querySelector('.kind')?.textContent, c.querySelector('.val')?.textContent])).toEqual([['Client', 'Terminal (CLI)']])

    app.filter = { tools: ['opencode'], clients: ['openrouter'] }
    const t2 = await render()
    expect(t2.querySelector('.filter-btn')?.textContent).toContain('(2)')
    const chips = [...t2.querySelectorAll<HTMLButtonElement>('.chips .chip')]
    expect(chips.map((c) => [c.querySelector('.kind')?.textContent, c.querySelector('.val')?.textContent])).toEqual([
      ['Tool', 'OpenCode'],
      ['Client', 'OpenRouter'],
    ])

    chips[1].click()
    flushSync()
    expect(app.filter.clients).toEqual([])
  })

  it('opens the More period menu on hover, keeps it open on click-pin, and closes on leave', async () => {
    vi.useFakeTimers()
    try {
      const target = document.body.appendChild(document.createElement('div'))
      const c = mount(Toolbar, { target })
      done.push(() => {
        unmount(c)
        target.remove()
      })
      flushSync()

      const wrap = target.querySelector<HTMLElement>('.more-wrap')!
      const btn = target.querySelector<HTMLButtonElement>('.more-btn')!

      wrap.dispatchEvent(new MouseEvent('mouseenter'))
      vi.advanceTimersByTime(150)
      flushSync()
      expect(target.querySelector('.pmenu')).not.toBeNull()

      // clicking while hovered pins it instead of flashing closed
      btn.click()
      flushSync()
      wrap.dispatchEvent(new MouseEvent('mouseleave'))
      vi.advanceTimersByTime(250)
      flushSync()
      expect(target.querySelector('.pmenu')).not.toBeNull()

      // a second click closes the pinned menu
      btn.click()
      flushSync()
      expect(target.querySelector('.pmenu')).toBeNull()
    } finally {
      vi.useRealTimers()
    }
  })
})
