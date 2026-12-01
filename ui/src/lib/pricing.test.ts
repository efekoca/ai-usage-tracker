import { describe, expect, it } from 'vitest'
import type { ModelPrice } from './api'
import { editedModels, modelKeys, ownPrice } from './pricing'

const fields = (over = {}) => ({ model: 'my-model', input: '3', output: '15', cache_read: '', cache_write_5m: '', ...over })

describe('ownPrice', () => {
  it('needs the input and output prices, and prices an empty cache field as input', () => {
    expect(ownPrice(fields({ output: '' }))).toEqual({ error: 'need' })
    expect(ownPrice(fields({ cache_read: '0,3' }))).toMatchObject({ id: 'my-model', input: 3, output: 15, cache_read: 0.3, cache_write_5m: null })
  })

  it('says so when a cache field holds something that is not a price', () => {
    expect(ownPrice(fields({ cache_read: 'abc' }))).toEqual({ error: 'cache' })
    // above what the price book takes, said as such rather than as a missing price
    expect(ownPrice(fields({ input: '2000000' }))).toEqual({ error: 'range' })
    expect(ownPrice(fields({ input: '1000000' }))).toMatchObject({ input: 1_000_000 })
    expect(ownPrice(fields({ cache_write_5m: '-1' }))).toEqual({ error: 'cache' })
  })
})

describe('modelKeys', () => {
  it('looks a model up lowercased, then without one date suffix', () => {
    expect(modelKeys(' Claude-Opus-5 ')).toEqual(['claude-opus-5'])
    expect(modelKeys('deepseek-chat-20250101')).toEqual(['deepseek-chat-20250101', 'deepseek-chat'])
    expect(modelKeys('gpt-5.6-2026-03-01')).toEqual(['gpt-5.6-2026-03-01', 'gpt-5.6'])
    expect(modelKeys('2026-03-01')).toEqual(['2026-03-01'])
  })
})

describe('editedModels', () => {
  const price = (id: string, input: number): ModelPrice => ({ id, provider: 'openai', aliases: [], input, output: 1, cache_read: null, cache_write_5m: null, cache_write_1h: null, verified_at: null, notes: null })
  it('keeps only what differs from the list the form was opened on', () => {
    const seen = [price('a', 1), price('b', 2)]
    const form = [price('a', 1), price('b', 3), price('mine', 4)]
    expect(editedModels(form, seen).map((m) => m.id)).toEqual(['b', 'mine'])
  })

  it('sends an edited model back with its dated prices and speeds', () => {
    const later = [{ from: '2027-03-01', input: 2, output: 10, speed_multipliers: { ultrafast: 6 } }]
    const edited = { ...price('gpt-6.2-sol', 1), speed_multipliers: { fast: 2, ultrafast: 3 }, later }
    expect(editedModels([edited], [price('gpt-6.2-sol', 2)])).toEqual([edited])
  })
})

