import { describe, expect, it } from 'vitest'
import type { LimitView } from './api'
import { elapsedPct, groupLimits, kindAt, pickHeadline, rowKind } from './limitRows'

const view = (over: Partial<LimitView>): LimitView =>
  ({ provider: 'anthropic', account: null, active: true, limit_id: '', window: 'five_hour', window_minutes: 300, used_pct: 40, resets_at: 1, observed_ms: 0, source: 'claude_usage', status: null, plan: null, accuracy: 'exact', state: 'fresh', blocked: false, ...over }) as LimitView

describe('a limit row', () => {
  it.each([
    ['a current reading', {}, 'current'],
    ['a reading older than later use', { state: 'behind' }, 'outdated'],
    ['a reading older than its window', { state: 'stale', resets_at: null }, 'outdated'],
    ['a window that reset after its reading', { state: 'reset' }, 'waiting'],
    ['a reading without a value', { used_pct: null }, 'waiting'],
    ['an idle pool', { used_pct: 0, resets_at: null }, 'unused'],
    ['a real 0 in an open window', { used_pct: 0 }, 'current'],
    ['five hours behind a full week', { blocked: true, used_pct: 0, resets_at: null }, 'locked'],
    ['a full week behind an old reading', { blocked: true, state: 'behind' }, 'locked'],
    ['the user own limit', { source: 'user_threshold', accuracy: 'estimated', resets_at: null }, 'estimate'],
  ] as const)('reads %s as %s', (_, over, kind) => {
    expect(rowKind(view(over as Partial<LimitView>))).toBe(kind)
  })

  it('keeps an old reading of a full window current until its reset', () => {
    const now = 1_000_000_000_000
    const full = view({ state: 'behind', used_pct: 100, resets_at: (now + 3600e3) / 1000 })
    expect(kindAt(full, now)).toBe('current')
    expect(kindAt(full, now + 2 * 3600e3), 'its reset has passed').toBe('outdated')
    expect(kindAt({ ...full, used_pct: 80 }, now)).toBe('outdated')
    expect(kindAt({ ...full, resets_at: null }, now)).toBe('outdated')
    expect(kindAt({ ...full, blocked: true }, now)).toBe('locked')
    expect(pickHeadline([view({ resets_at: (now + 3600e3) / 1000 }), { ...full, window: 'seven_day', window_minutes: 10080 }], now)?.main.window).toBe('seven_day')
  })
})

describe('how far a window has run', () => {
  const now = 1_000_000_000_000
  it('counts back from the reset by the window length and stays within 0 and 100', () => {
    expect(elapsedPct({ window_minutes: 300, resets_at: (now + 225 * 60_000) / 1000 }, now)).toBe(25)
    expect(elapsedPct({ window_minutes: 10080, resets_at: (now + 3.5 * 86_400_000) / 1000 }, now)).toBe(50)
    expect(elapsedPct({ window_minutes: 300, resets_at: (now + 400 * 60_000) / 1000 }, now)).toBe(0)
  })

  it('is unknown without a length or a reset still ahead', () => {
    expect(elapsedPct({ window_minutes: null, resets_at: (now + 60_000) / 1000 }, now)).toBeNull()
    expect(elapsedPct({ window_minutes: 300, resets_at: null }, now)).toBeNull()
    expect(elapsedPct({ window_minutes: 300, resets_at: (now - 60_000) / 1000 }, now)).toBeNull()
  })

  it('infers standard window lengths from the window name only when window_minutes is omitted', () => {
    expect(elapsedPct({ window: 'five_hour', resets_at: (now + 150 * 60_000) / 1000 }, now)).toBe(50)
    expect(elapsedPct({ window: 'seven_day_fable', resets_at: (now + 3.5 * 86_400_000) / 1000 }, now)).toBe(50)
    expect(elapsedPct({ window: 'five_hour', window_minutes: null, resets_at: (now + 150 * 60_000) / 1000 }, now)).toBeNull()
  })
})

describe('limit cards', () => {
  it('puts each provider, account and pool on one card with its windows from the shortest, the accounts in use first', () => {
    const g = groupLimits([
      view({ window: 'seven_day', window_minutes: 10080 }),
      view({ window: 'seven_day_opus', window_minutes: 10080 }),
      view({ window: 'five_hour' }),
      view({ provider: 'openai', limit_id: 'codex', window: 'seven_day', window_minutes: 10080 }),
      view({ provider: 'openai', limit_id: 'codex', account: 'b', active: false }),
      view({ provider: 'google', limit_id: 'gemini' }),
      view({ provider: 'google', limit_id: '3p' }),
      view({ provider: 'openai', limit_id: '', window: 'five_hour', source: 'user_threshold' }),
    ])
    expect(g.map((x) => [x.key, x.rows.map((r) => `${r.window}${r.source === 'user_threshold' ? '*' : ''}`)])).toEqual([
      ['anthropic::', ['five_hour', 'seven_day', 'seven_day_opus']],
      ['openai::codex', ['five_hour*', 'seven_day']],
      ['google::gemini', ['five_hour']],
      ['google::3p', ['five_hour']],
      ['openai:b:codex', ['five_hour']],
    ])
  })

  it('picks the fullest current window to headline an overview row', () => {
    const five = view({ window: 'five_hour', window_minutes: 300, used_pct: 32 })
    const week = view({ window: 'seven_day', window_minutes: 10080, used_pct: 78 })
    const opus = view({ window: 'seven_day_opus', window_minutes: 10080, used_pct: 15 })
    expect(pickHeadline([five, week, opus])).toEqual({ main: week, rest: [five, opus] })

    const locked = view({ window: 'five_hour', blocked: true, used_pct: 0, resets_at: null })
    const fullWeek = view({ window: 'seven_day', window_minutes: 10080, used_pct: 100 })
    expect(pickHeadline([locked, fullWeek])?.main).toBe(fullWeek)

    const old = view({ window: 'five_hour', state: 'behind', used_pct: 46 })
    const idle = view({ window: 'seven_day', window_minutes: 10080, used_pct: 0, resets_at: null })
    expect(pickHeadline([old, idle])?.main).toBe(old)
    expect(pickHeadline([])).toBeNull()
  })
})
