// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { CaptureStatus, LimitView } from '../lib/api'
import type { LimitGroup } from '../lib/limitRows'

const mocks = vi.hoisted(() => ({ setCapture: vi.fn() }))
vi.mock('../lib/api', () => ({
  api: mocks,
  on: () => Promise.resolve(() => {}),
  PROVIDERS: ['anthropic', 'openai', 'google'],
}))

const { app } = await import('../lib/store.svelte')
const { default: LimitCard } = await import('./LimitCard.svelte')

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
  mocks.setCapture.mockReset()
})

const settle = async () => {
  for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}
const view = (over: Partial<LimitView>): LimitView =>
  ({ provider: 'anthropic', account: null, active: true, limit_id: '', window: 'five_hour', window_minutes: 300, used_pct: 40, resets_at: null, observed_ms: Date.now() - 3 * 3600e3, source: 'claude_usage', status: null, plan: null, accuracy: 'exact', state: 'fresh', blocked: false, local_usage: false, window_usage: { events: 0 }, usage_since: { total_tokens: 0 }, forecast: null, projects: [], unlogged_pct: null, ...over }) as LimitView
const group = (rows: LimitView[], provider: LimitView['provider'] = rows[0]?.provider ?? 'anthropic'): LimitGroup => ({ key: provider, provider, account: null, limit_id: rows[0]?.limit_id ?? '', active: true, plan: null, rows })

function render(g: LimitGroup, capture: Partial<CaptureStatus> | null = null, onchanged = () => {}) {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(LimitCard, { target, props: { group: g, capture: capture as CaptureStatus | null, onchanged } })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}
const text = (t: HTMLElement, sel: string) => [...t.querySelectorAll(sel)].map((e) => e.textContent?.replace(/\s+/g, ' ').trim())
const button = (t: HTMLElement, label: string) => [...t.querySelectorAll('button')].find((b) => b.textContent?.trim() === label)!
const pct = (el: Element | null, prop: 'left' | 'width') => Number.parseFloat((el as HTMLElement | null)?.style[prop] ?? 'NaN')

describe('a limit card', () => {
  it('marks the user own estimate and leads to where it is set', () => {
    const t = render(group([view({ window: 'seven_day', window_minutes: 10080, source: 'user_threshold', accuracy: 'estimated', used_pct: 140, observed_ms: null })]))
    expect(text(t, '.wrow .side')).toEqual(['≈ 100%'])
    expect(text(t, '.wrow .caption')).toEqual(['Estimated from your own limit Edit the estimate'])
    button(t, 'Edit the estimate').click()
    expect([app.view, app.limitsTab]).toEqual(['limits', 'plans'])
  })

  it('says a pool nobody used yet is unused, with no bar that reads as 0 %', () => {
    const t = render(group([view({ provider: 'google', limit_id: '3p', used_pct: 0, resets_at: null })]))
    expect(text(t, '.wrow .caption')).toEqual(['Not used yet'])
    expect(t.querySelector('.runway')).toBeNull()
  })

  it('waits for the first reading of a provider that has none, and shows where it comes from', () => {
    const t = render(group([], 'openai'))
    expect(text(t, '.wrow .caption')).toEqual(['Waiting for the first reading See the source'])
    button(t, 'See the source').click()
    expect(app.view).toBe('sources')
  })

  it('offers to turn on the limit reading beside an old reading, and goes to its switch when that fails', async () => {
    const changed = vi.fn()
    mocks.setCapture.mockResolvedValue('ok')
    const t = render(group([view({ state: 'behind', used_pct: 46, usage_since: { total_tokens: 190e6 } as LimitView['usage_since'] })]), { claude_poll: false }, changed)
    expect(text(t, '.wrow .side')).toEqual(['46% Old reading'])
    expect(text(t, '.wrow .caption')[0]).toMatch(/^Read 3 h ago\. 190M tokens used since\. Turn on limit reading$/)
    expect(t.querySelector('.fill.old')).not.toBeNull()
    expect(t.querySelector('.mark')).toBeNull()
    button(t, 'Turn on limit reading').click()
    await settle()
    expect(mocks.setCapture).toHaveBeenCalledWith('claude', true)
    expect(changed).toHaveBeenCalled()

    app.view = 'limits'
    mocks.setCapture.mockRejectedValue('no_cli')
    button(t, 'Turn on limit reading').click()
    await settle()
    expect(app.view).toBe('sources')

    const on = render(group([view({ state: 'behind', used_pct: 46 })]), { claude_poll: true })
    expect(button(on, 'Turn on limit reading')).toBeUndefined()
  })

  it('draws a full window read before later use as full until its reset, and still offers the reading', () => {
    const resets = Math.floor(Date.now() / 1000) + 2 * 3600
    const t = render(group([view({ state: 'behind', used_pct: 100, resets_at: resets, usage_since: { total_tokens: 5e6 } as LimitView['usage_since'] })]), { claude_poll: false })
    expect(text(t, '.wrow .side')).toEqual(['100%'])
    expect(t.querySelector('.val.full')).not.toBeNull()
    expect(t.querySelector('.fill.old')).toBeNull()
    expect(text(t, '.wrow .wname')[0]).toMatch(/Resets in 2 h/)
    expect(button(t, 'Turn on limit reading')).toBeDefined()
  })

  it('runs a window that fills before its reset out to the end, with the time it has run marked', () => {
    const now = Date.now()
    const t = render(
      group([
        view({
          window: 'seven_day',
          window_minutes: 10080,
          used_pct: 73,
          observed_ms: now - 4 * 60e3,
          window_start_ms: now - 4 * 86400e3,
          resets_at: Math.round(now / 1000 + 3 * 86400),
          forecast: { kind: 'fills', rate_per_hour: 0.8, fills_at_ms: now + 35 * 3600e3, at_reset_pct: null, basis_minutes: 5760 },
        }),
      ]),
    )
    expect(text(t, '.wrow .side')).toEqual(['73%'])
    expect(t.querySelector('.val.bad')).not.toBeNull()
    expect(pct(t.querySelector('.fill'), 'width')).toBe(73)
    expect([pct(t.querySelector('.proj'), 'left'), pct(t.querySelector('.proj'), 'width')]).toEqual([73, 27])
    expect(t.querySelector('.cap')).not.toBeNull()
    expect(Math.round(pct(t.querySelector('.mark'), 'left'))).toBe(57)
    expect(text(t, '.caption .ahead')[0]).toMatch(/^At this pace it fills around .+, 37 h before the reset$/)
  })

  it('waits for a new reading in one sentence, with no bar or value', () => {
    const t = render(group([view({ window: 'seven_day', window_minutes: 10080, state: 'reset', used_pct: 31, observed_ms: Date.now() - 9 * 86400e3 })]))
    expect(text(t, '.wrow .caption')).toEqual(['Waiting for a new reading, last read 9 d ago.'])
    expect(t.querySelector('.runway')).toBeNull()
    expect(text(t, '.wrow .side')).toEqual([''])
  })

  it('marks no time and says when it was read for a window whose reset is not known', () => {
    const t = render(group([view({ used_pct: 31, resets_at: null, window_start_ms: Date.now() - 300 * 60e3 })]))
    expect(t.querySelector('.mark')).toBeNull()
    expect(text(t, '.wrow .wname')).toEqual(['5-hour limit Read 3 h ago'])
    expect(text(t, '.wrow .caption')).toEqual([''])
  })

  it('turns the runway around when the page shows what is left', () => {
    app.settings = { limit_display: 'remaining', widget: { warn_at: 70, high_at: 90 } } as never
    const now = Date.now()
    try {
      const t = render(
        group([
          view({
            used_pct: 20,
            window_start_ms: now - 75 * 60e3,
            resets_at: Math.round(now / 1000 + 225 * 60),
            forecast: { kind: 'safe', rate_per_hour: 16, fills_at_ms: null, at_reset_pct: 80, basis_minutes: 75 },
          }),
        ]),
      )
      expect(text(t, '.wrow .side')).toEqual(['80%'])
      expect(t.querySelector('.val.bad')).toBeNull()
      expect(pct(t.querySelector('.fill'), 'width')).toBe(80)
      expect([pct(t.querySelector('.proj'), 'left'), pct(t.querySelector('.proj'), 'width')]).toEqual([20, 60])
      expect(t.querySelector('.proj.eat')).not.toBeNull()
      expect(Math.round(pct(t.querySelector('.mark'), 'left'))).toBe(75)
      expect(text(t, '.caption .num')[0]).toBe('Time left 75%, left 80%')
    } finally {
      app.settings = null
    }
  })

  it('opens the details of each window side by side', () => {
    const share = (name: string, s: number) => ({ project_id: 1, name, hidden: false, totals: { events: 1 }, share: s, estimated_pct: s * 40, unknown_account: false })
    const t = render(
      group([
        view({ local_usage: true, window_usage: { events: 5, total_tokens: 41e6, cost_usd: 31.2 } as LimitView['window_usage'], projects: [share('demo-app', 0.6)] as LimitView['projects'] }),
        view({ window: 'seven_day', window_minutes: 10080, projects: [share('website', 0.3)] as LimitView['projects'] }),
      ]),
    )
    const details = button(t, 'Details')
    expect(details.getAttribute('aria-expanded')).toBe('false')
    expect(t.querySelector('.details')).toBeNull()
    details.click()
    flushSync()
    expect(details.getAttribute('aria-expanded')).toBe('true')
    expect(t.querySelectorAll('.details .part')).toHaveLength(2)
    expect(t.querySelector('.details')?.textContent).toContain('demo-app')
    expect(t.querySelector('.details')?.textContent).toContain('website')
  })

  it('offers no details where there are none', () => {
    const t = render(group([view({ provider: 'google', limit_id: '3p', used_pct: 0, resets_at: null })]))
    expect(button(t, 'Details')).toBeUndefined()
  })
})
