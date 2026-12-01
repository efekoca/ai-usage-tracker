import { describe, expect, it } from 'vitest'
import { axisPicks, labelEvery, labelWidth, stepIndex } from './axis'

// each picked label's left and right edge, placed as the chart sets them
function spans(picks: number[], n: number, iw: number, wide: number) {
  return picks.map((i) => {
    const x = n > 1 ? (i * iw) / (n - 1) : 0
    return i === 0 ? [x, x + wide] : i === n - 1 ? [x - wide, x] : [x - wide / 2, x + wide / 2]
  })
}

describe('axisPicks', () => {
  it('keeps twelve-hour times apart, the last one included', () => {
    const wide = labelWidth('04:00 PM')
    for (const iw of [300, 340, 420, 560, 700, 900]) {
      for (const n of [7, 13, 17, 24]) {
        const s = spans(axisPicks(n, iw, wide), n, iw, wide)
        for (let k = 1; k < s.length; k++) expect(s[k][0], `${n} points in ${iw}px`).toBeGreaterThanOrEqual(s[k - 1][1])
      }
    }
  })

  it('shows the last point when there is room for it', () => {
    const picks = axisPicks(24, 900, labelWidth('16:00'))
    expect(picks[0]).toBe(0)
    expect(picks.at(-1)).toBe(23)
  })
})

describe('labelEvery', () => {
  it('keeps hour labels on a multiple of the asked step and apart from each other', () => {
    for (const iw of [260, 340, 480, 700]) {
      const wide = labelWidth('12:00 AM')
      const every = labelEvery(24, iw, wide, 3)
      expect(every % 3).toBe(0)
      expect((iw / 24) * every, `${iw}px`).toBeGreaterThanOrEqual(wide)
    }
    expect(labelEvery(24, 900, labelWidth('16:00'), 3)).toBe(3)
  })
})

describe('stepIndex', () => {
  it('moves by one, by ten with the page keys, and to either end', () => {
    expect(stepIndex('ArrowLeft', 5, 10)).toBe(4)
    expect(stepIndex('ArrowUp', 5, 10)).toBe(6)
    expect(stepIndex('PageUp', 5, 10)).toBe(9)
    expect(stepIndex('PageDown', 5, 10)).toBe(0)
    expect(stepIndex('Home', 5, 10)).toBe(0)
    expect(stepIndex('End', 5, 10)).toBe(9)
    expect(stepIndex('Enter', 5, 10)).toBeNull()
    expect(stepIndex('ArrowRight', 0, 0)).toBeNull()
  })
})
