// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { SessionRow, Sessions as SessionsReport, Turns as TurnsReport } from '../lib/api'

// the test DOM can't run a row's opening animation, so these tests ask for less motion, as some people do
vi.stubGlobal('matchMedia', (media: string) => ({ matches: media.includes('reduce'), media, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false }))

const mocks = vi.hoisted(() => ({
  sessions: vi.fn(),
  turnCosts: vi.fn(),
  sessionTimeline: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: SessionsView } = await import('./Sessions.svelte')

const now = Date.now()
const row: SessionRow = {
  tool: 'claude_code',
  client: 'cli',
  session_id: 's1',
  project_id: 1,
  project: 'notes',
  hidden: false,
  started_ms: now - 600_000,
  ended_ms: now - 60_000,
  max_context: 40_000,
  avg_context: 20_000,
  totals: { events: 4, tokens: { input: 1000, output: 500, cache_read: 9000, cache_write: 1000, cache_write_1h: 0, reasoning: 0 }, total_tokens: 11_500, cost: { input: 0.1, output: 0.2, cache_read: 0.1, cache_write: 0.2, web_search: 0 }, cost_usd: 0.6, unpriced_events: 0, unpriced_tokens: 0, cache_read_with_writes: 9000, cache_write_with_reads: 1000, cache_savings_usd: 0.5 },
  models: [{ model: 'claude-sonnet-4-5', events: 4, total_tokens: 11_500, cost_usd: 0.6, unpriced: false }],
} as unknown as SessionRow

let done: (() => void)[] = []
beforeEach(() => {
  app.view = 'sessions'
  app.sessionsTab = 'list'
  app.openSession = null
  mocks.sessions.mockResolvedValue({ sessions: [row], events_without_session: 0 } satisfies SessionsReport)
  mocks.turnCosts.mockResolvedValue({ turns: [], tracked: false, requests_outside: 0 } satisfies TurnsReport)
  mocks.sessionTimeline.mockReturnValue(new Promise(() => {}))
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

describe('the Sessions page', () => {
  it('defaults to the sessions list and puts turns in their own tab', async () => {
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(SessionsView, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    const tabs = [...target.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    expect(tabs.map((b) => b.textContent?.trim())).toEqual(['List', 'Turns'])
    expect(target.querySelector('.table-card')?.textContent).toContain('notes')

    tabs[1].click()
    await settle()
    expect(app.sessionsTab).toBe('turns')
    expect(target.textContent).toContain('No turn began in this period.')

    const beforeTick = mocks.sessions.mock.calls.length
    app.tick++
    await settle()
    expect(mocks.sessions.mock.calls.length).toBe(beforeTick)

    tabs[0].click()
    await settle()
    expect(mocks.sessions.mock.calls.length).toBe(beforeTick + 1)
  })
})

describe('the session averages', () => {
  it('average the cost over the sessions that have a price and name the costliest under it', async () => {
    const free = { ...row, session_id: 's2', totals: { ...row.totals, cost_usd: 0, unpriced_events: 4 } } as SessionRow
    const dear = { ...row, session_id: 's3', totals: { ...row.totals, cost_usd: 1.4 } } as SessionRow
    mocks.sessions.mockResolvedValue({ sessions: [row, free, dear], events_without_session: 0 } satisfies SessionsReport)
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(SessionsView, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    const cell = [...target.querySelectorAll('.cell')].find((x) => x.querySelector('.lab-text')?.textContent === 'Average per session')!
    expect(cell.querySelector('.val')?.textContent).toBe('$1.00')
    expect(cell.querySelector('.sub')?.textContent).toBe('Most expensive session: $1.40')
  })

  it('opens a session asked for while the list of a new period still loads', async () => {
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(SessionsView, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    let answer: (v: SessionsReport) => void = () => {}
    mocks.sessions.mockReturnValue(new Promise((r) => (answer = r)))
    app.tick++
    app.openSession = 'claude_codes9'
    await settle()
    expect(app.openSession).toBe('claude_codes9')

    answer({ sessions: [row, { ...row, session_id: 's9' } as SessionRow], events_without_session: 0 })
    await settle()
    expect(app.openSession).toBeNull()
    expect(target.querySelector<HTMLInputElement>('input[type="search"]')?.value).toBe('s9')
    expect(target.querySelector('tr.detail')).not.toBeNull()
  })

  it('shows an unmeasured context as a dash in the summary and the details', async () => {
    mocks.sessions.mockResolvedValue({ sessions: [{ ...row, max_context: 0, avg_context: 0 } as SessionRow], events_without_session: 0 } satisfies SessionsReport)
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(SessionsView, { target })
    done.push(() => {
      unmount(c)
      target.remove()
    })
    await settle()

    const cell = [...target.querySelectorAll('.cell')].find((x) => x.querySelector('.lab-text')?.textContent === 'Largest context')!
    expect(cell.querySelector('.val')?.textContent).toBe('—')
    target.querySelector<HTMLButtonElement>('tbody .btn.icon')!.click()
    flushSync()
    const avg = [...target.querySelectorAll('.stat')].find((x) => x.querySelector('.label')?.textContent === 'Average context')!
    expect(avg.querySelector('.value')?.textContent).toBe('—')
  })

  it('forgets a session asked for before the list loaded once the page closes', async () => {
    mocks.sessions.mockReturnValue(new Promise(() => {}))
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(SessionsView, { target })
    app.openSession = 'claude_codes1'
    await settle()
    unmount(c)
    target.remove()
    expect(app.openSession).toBeNull()
  })
})
