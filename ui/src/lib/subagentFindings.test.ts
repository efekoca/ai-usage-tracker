import { describe, expect, it } from 'vitest'
import type { SubagentCache, Totals } from './api'
import { i18n } from './i18n.svelte'
import { subagentFindings } from './subagentFindings'

const totals = (input: number, cacheRead: number, events = 10): Totals =>
  ({
    events,
    tokens: { input, output: 0, cache_read: cacheRead, cache_write: 0, cache_write_1h: 0, reasoning: 0 },
    total_tokens: input + cacheRead,
    cost: { input: 0, output: 0, cache_read: 0, cache_write: 0, web_search: 0 },
    cost_usd: 0,
    unpriced_events: 0,
    unpriced_tokens: 0,
    cache_read_with_writes: 0,
    cache_write_with_reads: 0,
    cache_savings_usd: 0,
  }) as unknown as Totals

const share = { requests: 0, prompt: 0, cache_read: 0 }
const data = (main: Totals, subagents: Totals, runs = 2): SubagentCache =>
  ({ main, subagents, runs, sessions: 1, first: share, main_after_run: share, main_other: share, previous_main: share, previous_subagents: share, rows: [] }) as unknown as SubagentCache

const line = (d: SubagentCache) => subagentFindings(d).find((f) => /Subagents hit the cache/.test(f.text))

describe('how the subagents hit the cache next to the main conversation', () => {
  it('says close, higher or lower, each only when it is true', () => {
    i18n.lang = 'en'
    expect(line(data(totals(30, 70), totals(28, 72)))?.text).toMatch(/about as often/)
    expect(line(data(totals(30, 70), totals(5, 95)))).toEqual({ tone: 'good', text: 'Subagents hit the cache more often than the main conversation: 95.0% and 70.0%.' })
    expect(line(data(totals(10, 90), totals(40, 60), 0))).toMatchObject({ tone: 'warn', text: expect.stringMatching(/30\.0 points less often/) })
  })

  it('gives the cache write share only when the main conversation has a price too', () => {
    i18n.lang = 'en'
    const writing = (t: Totals, usd: number, unpriced = 0): Totals => ({ ...t, cost: { ...t.cost, cache_write: usd }, unpriced_events: unpriced })
    const shareLine = (d: SubagentCache) => subagentFindings(d).find((f) => /of the cache write cost/.test(f.text))?.text
    expect(shareLine(data(writing(totals(30, 70), 3), writing(totals(28, 72), 1)))).toMatch(/^25\.0%/)
    expect(shareLine(data(writing(totals(30, 70, 4), 0, 4), writing(totals(28, 72), 1)))).toBeUndefined()
  })
})
