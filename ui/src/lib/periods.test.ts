import { describe, expect, it } from 'vitest'
import { lastMonthRange, lastWeekRange, periodChoice } from './periods'

describe('calendar period helpers', () => {
  it('computes the previous Monday-to-Sunday calendar week', () => {
    // 2026-11-28 is a Saturday
    expect(lastWeekRange('2026-11-28')).toEqual({ from: '2026-11-16', to: '2026-11-22' })
    // 2026-11-23 is a Monday
    expect(lastWeekRange('2026-11-23')).toEqual({ from: '2026-11-16', to: '2026-11-22' })
    // 2026-11-29 is a Sunday
    expect(lastWeekRange('2026-11-29')).toEqual({ from: '2026-11-16', to: '2026-11-22' })
  })

  it('computes the previous calendar month including across year boundaries', () => {
    expect(lastMonthRange('2026-11-28')).toEqual({ from: '2026-10-01', to: '2026-10-31' })
    expect(lastMonthRange('2026-01-15')).toEqual({ from: '2025-12-01', to: '2025-12-31' })
    expect(lastMonthRange('2024-03-10')).toEqual({ from: '2024-02-01', to: '2024-02-29' })
  })

  it('recognizes lastWeek and lastMonth custom periods', () => {
    expect(periodChoice({ kind: 'custom', from: '2026-11-16', to: '2026-11-22' }, '2026-11-28')).toBe('lastWeek')
    expect(periodChoice({ kind: 'custom', from: '2026-10-01', to: '2026-10-31' }, '2026-11-28')).toBe('lastMonth')
    expect(periodChoice({ kind: 'custom', from: '2026-11-01', to: '2026-11-10' }, '2026-11-28')).toBe('custom')
    expect(periodChoice({ kind: 'days7' }, '2026-11-28')).toBe('days7')
  })
})
