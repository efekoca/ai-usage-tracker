// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { api, type SessionRow, type TimelineRequest } from '../lib/api'
import SessionTimeline from './SessionTimeline.svelte'

let cleanups: (() => void)[] = []
afterEach(() => {
  cleanups.forEach((fn) => fn())
  cleanups = []
  vi.restoreAllMocks()
})

const req = (i: number): TimelineRequest => ({
  ts_ms: Date.UTC(2026, 11, 20, 10, i, 0),
  model: 'claude-sonnet-5-6',
  agent: null,
  thread: null,
  context: 10_000 + i * 2_000,
  input: 4_000,
  cache_read: 5_000,
  cache_write: 1_000,
  output: 500,
  cost_usd: 0.01,
  rewritten: 0,
  rewrite_extra_usd: null,
  pause_ms: null,
  compacted: false,
  compacted_from: null,
})

const makeSession = (id: string, endedMs: number): SessionRow => ({
  tool: 'claude_code',
  session_id: id,
  client: 'cli',
  project_id: 1,
  project: 'app',
  hidden: false,
  started_ms: Date.UTC(2026, 11, 20, 10, 0, 0),
  ended_ms: endedMs,
  totals: {
    events: 8,
    tokens: { input: 32_000, cache_read: 40_000, cache_write: 8_000, cache_write_1h: 0, output: 4_000, reasoning: 0 },
    total_tokens: 84_000,
    cost: { input: 0.04, cache_read: 0.01, cache_write: 0.02, output: 0.01, web_search: 0 },
    cost_usd: 0.08,
    unpriced_events: 0,
    unpriced_tokens: 0,
    cache_read_with_writes: 40_000,
    cache_write_with_reads: 8_000,
    cache_savings_usd: 0.02,
  },
  models: [{ model: 'claude-sonnet-5-6', events: 8, total_tokens: 84_000, cost_usd: 0.08, unpriced: false }],
  max_context: 24_000,
  avg_context: 17_000,
})

describe('SessionTimeline zoom preservation', () => {
  it('keeps zoom when live requests arrive for the same session and resets when switching sessions', async () => {
    const baseReqs = Array.from({ length: 8 }, (_, i) => req(i))
    const grownReqs = Array.from({ length: 10 }, (_, i) => req(i))
    const spy = vi
      .spyOn(api, 'sessionTimeline')
      .mockResolvedValueOnce({ requests: baseReqs, calls: [], calls_hidden: false })
      .mockResolvedValueOnce({ requests: grownReqs, calls: [], calls_hidden: false })
      .mockResolvedValueOnce({ requests: baseReqs, calls: [], calls_hidden: false })

    const box = $state({ session: makeSession('sess-1', Date.UTC(2026, 11, 20, 10, 8, 0)) })
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(SessionTimeline, {
      target,
      props: {
        get session() {
          return box.session
        },
      },
    })
    cleanups.push(() => {
      unmount(c)
      target.remove()
    })

    await vi.waitFor(() => expect(target.querySelector('button[aria-label="Zoom in"]')).not.toBeNull())
    target.querySelector<HTMLButtonElement>('button[aria-label="Zoom in"]')!.click()
    flushSync()
    expect(target.querySelector('button[aria-label="Reset"]')).not.toBeNull()

    // New requests arrive in the same open session: zoom stays active.
    box.session = makeSession('sess-1', Date.UTC(2026, 11, 20, 10, 10, 0))
    flushSync()
    await vi.waitFor(() => expect(spy).toHaveBeenCalledTimes(2))
    flushSync()
    expect(target.querySelector('button[aria-label="Reset"]')).not.toBeNull()

    // Switching to another session resets zoom cleanly.
    box.session = makeSession('sess-2', Date.UTC(2026, 11, 20, 10, 8, 0))
    flushSync()
    await vi.waitFor(() => expect(spy).toHaveBeenCalledTimes(3))
    flushSync()
    expect(target.querySelector('button[aria-label="Reset"]')).toBeNull()
  })
})
