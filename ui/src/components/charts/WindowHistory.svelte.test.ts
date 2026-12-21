// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it } from 'vitest'
import type { WindowRecord } from '../../lib/api'
import WindowHistory from './WindowHistory.svelte'

let cleanups: (() => void)[] = []
afterEach(() => {
  cleanups.forEach((fn) => fn())
  cleanups = []
})

describe('WindowHistory zoom preservation', () => {
  const day = 864e5
  const to = Date.UTC(2026, 11, 1)
  const from = to - 28 * day
  const win = (start: number, end: number, resets: number, peak: number): WindowRecord => ({
    start_ms: start,
    resets_at_ms: resets,
    end_ms: end,
    first_ms: start,
    last_ms: end,
    peak_pct: peak,
    peak_ms: start,
    readings: 3,
    full: false,
    full_at_ms: null,
    full_minutes: null,
    complete: true,
    in_progress: false,
    plan: null,
    local: { requests: 0, tokens: 0, cost_usd: 0, unpriced_requests: 0 },
  })

  it('preserves zoom across live toMs ticks while resetting on a real resetKey change', () => {
    const w1 = win(to - 10 * day, to - 9 * day, to - 9 * day, 72)
    const w2 = win(to - 2 * day, to - 1 * day, to - 1 * day, 84)
    const state = $state({ fromMs: from, toMs: to, resetKey: '28:five_hour:all:all' })
    const target = document.body.appendChild(document.createElement('div'))
    const c = mount(WindowHistory, {
      target,
      props: {
        windows: [w1, w2],
        get fromMs() {
          return state.fromMs
        },
        get toMs() {
          return state.toMs
        },
        get resetKey() {
          return state.resetKey
        },
        ariaLabel: 'Weekly',
      },
    })
    flushSync()
    cleanups.push(() => {
      unmount(c)
      target.remove()
    })

    const zoomIn = target.querySelector<HTMLButtonElement>('button[aria-label="Zoom in"]')!
    zoomIn.click()
    flushSync()
    expect(target.querySelector('button[aria-label="Reset"]')).not.toBeNull()

    // Live tick advances both fromMs and toMs by 15 s under the same resetKey: zoom stays intact.
    state.fromMs += 15_000
    state.toMs += 15_000
    flushSync()
    expect(target.querySelector('button[aria-label="Reset"]')).not.toBeNull()

    // Switching range/window updates resetKey: zoom resets cleanly.
    state.resetKey = '90:five_hour:all:all'
    flushSync()
    expect(target.querySelector('button[aria-label="Reset"]')).toBeNull()
  })
})
