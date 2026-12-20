import { scaleLinear } from 'd3-scale'
import { afterEach, describe, expect, it } from 'vitest'
import { brushDiscrete, clampDiscrete, clampRange, computeYDomain, computeYTicks, dataMidpointRatio, isZoomed, panDiscrete, panRange, zoomDiscrete, zoomRange } from './chartZoom'
import { fmtInt, fmtPct, i18n } from './i18n.svelte'

afterEach(() => {
  i18n.lang = 'en'
})

describe('computeYDomain', () => {
  it('fits a tight percentage series to its min and max within [0, 100]', () => {
    const [lo, hi] = computeYDomain([NaN, NaN, 98.2, 98.6, 99.1, 98.8], { mode: 'fit', minBound: 0, maxBound: 100 })
    expect(lo).toBeGreaterThanOrEqual(97)
    expect(lo).toBeLessThan(98.2)
    expect(hi).toBeGreaterThan(99.1)
    expect(hi).toBeLessThanOrEqual(100)
  })

  it('never exceeds maxBound or drops below minBound when fitting near boundaries', () => {
    const [lo, hi] = computeYDomain([99.8, 99.9, 100], { mode: 'fit', minBound: 0, maxBound: 100 })
    expect(lo).toBeGreaterThanOrEqual(99)
    expect(hi).toBeLessThanOrEqual(100)

    const [lo2, hi2] = computeYDomain([0, 0.2, 0.4], { mode: 'fit', minBound: 0, maxBound: 100 })
    expect(lo2).toBe(0)
    expect(hi2).toBeGreaterThan(0.4)
  })

  it('handles flat values and all-NaN series gracefully in fit mode', () => {
    const [lo, hi] = computeYDomain([98.5, 98.5, 98.5], { mode: 'fit', minBound: 0, maxBound: 100 })
    expect(lo).toBeLessThan(98.5)
    expect(hi).toBeGreaterThan(98.5)
    expect(hi).toBeLessThanOrEqual(100)

    const [zLo, zHi] = computeYDomain([0, 0], { mode: 'fit', minBound: 0, maxBound: 100 })
    expect([zLo, zHi]).toEqual([0, 10])

    const [eLo, eHi] = computeYDomain([NaN, NaN], { mode: 'fit', minBound: 0, maxBound: 100 })
    expect([eLo, eHi]).toEqual([0, 100])
  })

  it('anchors at zero in zero mode and respects fixedZeroMax', () => {
    expect(computeYDomain([98.2, 99.1], { mode: 'zero', minBound: 0, maxBound: 100 })).toEqual([0, 100])
    expect(computeYDomain([12, 34], { mode: 'zero', minBound: 0, fixedZeroMax: 100 })).toEqual([0, 100])
  })
})

describe('computeYTicks', () => {
  it('increases percentage decimals on tight ranges so ticks never duplicate', () => {
    const tight = scaleLinear().domain([98, 99.5]).range([160, 0])
    const ticks = computeYTicks(tight, (v) => fmtPct(v), { pct: true })
    expect(ticks.map((tk) => tk.label)).toEqual(['98.0%', '98.5%', '99.0%', '99.5%'])

    const ultraTight = scaleLinear().domain([99.8, 99.95]).range([160, 0])
    const fine = computeYTicks(ultraTight, (v) => fmtPct(v), { pct: true })
    expect(new Set(fine.map((tk) => tk.label)).size).toBe(fine.length)
    expect(fine[0].label).toMatch(/\.\d{2}%$/)
  })

  it('keeps integer-only ticks without duplicates when requested', () => {
    const s = scaleLinear().domain([0, 3]).range([160, 0])
    const ticks = computeYTicks(s, fmtInt, { integerOnly: true })
    expect(ticks.map((tk) => tk.value)).toEqual([0, 1, 2, 3])
  })
})

describe('zoomRange and panRange', () => {
  it('zooms around the cursor anchor and snaps cleanly back to full on zoom out', () => {
    const full: [number, number] = [0, 100]
    const z1 = zoomRange(full, full, 0.5, 0.25, 4)
    expect(z1[1] - z1[0]).toBeCloseTo(50, 6)
    // anchor was at 25, stays at 25% of [12.5, 62.5]
    expect(z1[0] + (z1[1] - z1[0]) * 0.25).toBeCloseTo(25, 6)
    expect(isZoomed(z1, full)).toBe(true)

    const out = zoomRange(z1, full, 2.5, 0.5, 4)
    expect(out).toEqual(full)
    expect(isZoomed(out, full)).toBe(false)
  })

  it('respects minSpan and clamps panning without shrinking the window', () => {
    const full: [number, number] = [0, 20]
    const tight = zoomRange([8, 12], full, 0.1, 0.5, 2)
    expect(tight[1] - tight[0]).toBeCloseTo(2, 6)

    const right = panRange([10, 14], full, 100)
    expect(right).toEqual([16, 20])
    const left = panRange([10, 14], full, -100)
    expect(left).toEqual([0, 4])
    expect(clampRange([5, 5.2], full, 2)[1] - clampRange([5, 5.2], full, 2)[0]).toBeCloseTo(2, 6)
  })
})

describe('discrete zoom, brush, and pan helpers', () => {
  it('snaps discrete point and slot ranges cleanly to integers without stalling on small series', () => {
    const ptsFull: [number, number] = [0, 6]
    // zooming in on a 7-point chart always reduces span by at least 1
    const z1 = zoomDiscrete(ptsFull, ptsFull, 0.65, 0.75, 1)
    expect(z1[1] - z1[0]).toBeLessThan(6)
    expect(Number.isInteger(z1[0]) && Number.isInteger(z1[1])).toBe(true)

    const zMin = zoomDiscrete([3, 4], ptsFull, 0.5, 0.5, 1)
    expect(zMin).toEqual([3, 4])
    const zOut = zoomDiscrete([3, 4], ptsFull, 1 / 0.65, 0.5, 1)
    expect(zOut[1] - zOut[0]).toBeGreaterThan(1)

    expect(panDiscrete([3, 5], ptsFull, 10)).toEqual([4, 6])
    expect(panDiscrete([3, 5], ptsFull, -10)).toEqual([0, 2])
    expect(clampDiscrete([2.2, 2.4], ptsFull, 1)).toEqual([2, 3])
  })

  it('maps brush drags accurately for point-indexed and slot-indexed charts and finds data midpoints', () => {
    expect(brushDiscrete(2.85, 5.15, [0, 6], 1, 'points')).toEqual([3, 5])
    expect(brushDiscrete(1.2, 3.8, [0, 6], 2, 'slots')).toEqual([1, 4])
    // exact right edge of visible slot 4 must not pull in off-screen slot 5
    expect(brushDiscrete(1.0, 4.0, [0, 6], 2, 'slots')).toEqual([1, 4])
    expect(brushDiscrete(0, 4 + 1e-12, [0, 6], 2, 'slots')).toEqual([0, 4])
    // data only on indices 3..6 -> midpoint is 4.5 -> ratio 4.5 / 6 = 0.75
    expect(dataMidpointRatio([3, 4, 5, 6], [0, 6])).toBeCloseTo(0.75, 6)
    expect(dataMidpointRatio([], [0, 6])).toBe(0.5)
  })
})
