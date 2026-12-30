import { describe, expect, it } from 'vitest'
import type { EffortGroup } from './api'
import { byLevel, effortParts, mainEfforts } from './effort'

const g = (model: string, effort: string | null, total_tokens: number, cost_usd: number, unpriced_events = 0) => ({ model, effort, totals: { total_tokens, cost_usd, unpriced_events } }) as unknown as EffortGroup

describe('efforts', () => {
  it('orders levels from the highest, then unknown names, then requests without one', () => {
    expect([null, 'low', 'turbo', 'max', 'medium', 'persistent', 'xhigh', 'ultra', 'high'].sort(byLevel)).toEqual(['persistent', 'ultra', 'max', 'xhigh', 'high', 'medium', 'low', 'turbo', null])
  })

  it('shares only the model asked for, by the chosen metric', () => {
    const groups = [g('a', 'xhigh', 300, 6), g('a', 'max', 700, 4), g('b', 'low', 5, 5)]
    expect(effortParts(groups, 'a', 'tokens').map((p) => [p.effort, p.share])).toEqual([['max', 70], ['xhigh', 30]])
    expect(effortParts(groups, 'a', 'cost').map((p) => [p.effort, p.share])).toEqual([['max', 40], ['xhigh', 60]])
    expect(effortParts(groups, 'c', 'tokens')).toEqual([])
  })

  it('gives no cost share while a price is missing', () => {
    const parts = effortParts([g('a', 'max', 700, 0, 2), g('a', 'low', 300, 0, 1)], 'a', 'cost')
    expect(parts.map((p) => p.share)).toEqual([null, null])
    expect(mainEfforts(parts)).toEqual([])
  })

  it('names the largest levels and leaves out what would read as 0%', () => {
    const parts = effortParts([g('a', 'low', 4, 0), g('a', 'max', 300, 0), g('a', 'xhigh', 600, 0), g('a', null, 96, 0)], 'a', 'tokens')
    expect(mainEfforts(parts).map((e) => e.effort)).toEqual(['xhigh', 'max'])
  })
})
