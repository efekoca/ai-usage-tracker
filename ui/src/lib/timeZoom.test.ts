import { afterEach, describe, expect, it } from 'vitest'
import { i18n } from './i18n.svelte'
import { dayBounds, effectiveFullRange, formatBucketTip, formatTimeRange, formatTimeTick, resolutionLabel } from './timeZoom.svelte'

afterEach(() => {
  i18n.lang = 'en'
})

describe('timeZoom formatting and bounds helpers', () => {
  it('computes DST-safe local day bounds and caps in-progress period end near now', () => {
    const [s, e] = dayBounds('2026-12-15')
    expect(e - s).toBe(86_400_000)

    const now = s + 10 * 3_600_000 + 15 * 60_000 // 10:15 local
    const [f0, f1] = effectiveFullRange({ from_ms: s, to_ms: s + 86_400_000 }, now)
    expect(f0).toBe(s)
    expect(f1).toBe(s + 11 * 3_600_000)

    // Finished periods keep their full end untouched
    const finished = effectiveFullRange({ from_ms: s, to_ms: e }, e + 86_400_000)
    expect(finished).toEqual([s, e])
  })

  it('formats time ranges, bucket tooltips, and ticks cleanly for every resolution in EN and TR', () => {
    const s = new Date(2026, 11, 15, 14, 0, 0, 0).getTime()
    const e1h = s + 3_600_000
    const e15m = s + 15 * 60_000
    const e2d = s + 48 * 3_600_000

    expect(resolutionLabel('1h')).toBe('1h')
    expect(resolutionLabel('15m')).toBe('15m')
    expect(formatTimeRange(s, s + 4 * 3_600_000, '15m')).toContain('(15m)')
    expect(formatTimeRange(s, e2d, '1h')).toContain('(1h)')
    expect(formatBucketTip(s, e1h, '1h')).toMatch(/14:00|2:00/)
    expect(formatBucketTip(s, e15m, '15m')).toMatch(/14:15|2:15/)
    expect(formatBucketTip(s, s + 60_000, '1m')).toMatch(/14:00|2:00/)
    expect(formatTimeTick(s, 3 * 3_600_000, false)).toMatch(/14:00|2:00/)

    i18n.lang = 'tr'
    expect(resolutionLabel('day')).toBe('1 gün')
    expect(resolutionLabel('1h')).toBe('1 sa')
    expect(resolutionLabel('15m')).toBe('15 dk')
    expect(formatTimeRange(s, e2d, '1h')).toContain('(1 sa)')
  })
})
