// @vitest-environment happy-dom
import { flushSync } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { api } from './api'
import { createTimeZoom } from './timeZoom.svelte'

afterEach(() => {
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('createTimeZoom reactive effect behavior', () => {
  it('does not cancel a pending debounced fetch when panning against a clamped edge', async () => {
    vi.useFakeTimers()
    const base = Date.UTC(2026, 11, 15, 0, 0, 0)
    const full: [number, number] = [base, base + 7 * 86_400_000]
    const spy = vi.spyOn(api, 'timeSeries').mockResolvedValue({
      from_ms: base,
      to_ms: base + 86_400_000,
      resolution: '1h',
      bucket_ms: 3_600_000,
      points: [],
    })

    let zoom!: ReturnType<typeof createTimeZoom>
    const stop = $effect.root(() => {
      zoom = createTimeZoom(() => ({
        kind: 'usage',
        full,
        filter: {},
        tick: 0,
        resetKey: '7d',
      }))
    })
    flushSync()

    // First pan hits the left boundary (debounced 90 ms)
    zoom.setView([base, base + 86_400_000], false)
    flushSync()
    vi.advanceTimersByTime(40)
    expect(spy).not.toHaveBeenCalled()

    // Subsequent clamped pan frame passes a new array with identical bounds
    zoom.setView([base, base + 86_400_000], false)
    flushSync()
    vi.advanceTimersByTime(60)
    await Promise.resolve()

    expect(spy).toHaveBeenCalledTimes(1)
    expect(spy).toHaveBeenCalledWith('usage', base, base + 86_400_000, {})
    stop()
  })
})
