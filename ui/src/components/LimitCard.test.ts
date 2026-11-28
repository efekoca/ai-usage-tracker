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

describe('a limit card', () => {
  it('marks the user own estimate and leads to where it is set', () => {
    const t = render(group([view({ window: 'seven_day', window_minutes: 10080, source: 'user_threshold', accuracy: 'estimated', used_pct: 140, observed_ms: null })]))
    expect(text(t, '.wrow .top')).toEqual(['Weekly limit ≈ 100% used Estimated from your own limit'])
    button(t, 'Edit the estimate').click()
    expect([app.view, app.limitsTab]).toEqual(['limits', 'plans'])
  })

  it('says a pool nobody used yet is unused, with no bar that reads as 0 %', () => {
    const t = render(group([view({ provider: 'google', limit_id: '3p', used_pct: 0, resets_at: null })]))
    expect(text(t, '.wrow .top')).toEqual(['5-hour limit Not used yet'])
    expect(t.querySelector('.track')).toBeNull()
  })

  it('waits for the first reading of a provider that has none, and shows where it comes from', () => {
    const t = render(group([], 'openai'))
    expect(text(t, '.wrow .top')).toEqual(['Waiting for the first reading'])
    button(t, 'See the source').click()
    expect(app.view).toBe('sources')
  })

  it('offers to turn on the limit reading beside an old reading, and goes to its switch when that fails', async () => {
    const changed = vi.fn()
    mocks.setCapture.mockResolvedValue('ok')
    const t = render(group([view({ state: 'behind', used_pct: 46 })]), { claude_poll: false }, changed)
    expect(text(t, '.wrow .top')[0]).toMatch(/^5-hour limit 3 h ago 46% used$/)
    expect(t.querySelector('.fill.old')).not.toBeNull()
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
})
