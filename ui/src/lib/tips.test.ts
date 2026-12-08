// @vitest-environment happy-dom
import { describe, expect, it, vi } from 'vitest'
import type { PlanAdvice, PlansFile } from './api'

vi.mock('./api', () => ({ api: {}, on: () => Promise.resolve(() => {}), providersOf: () => [] }))

const { i18n } = await import('./i18n.svelte')
const { buildPlanItems } = await import('./tips')

const plans = {
  providers: {
    anthropic: {
      label: 'Claude',
      plans: [
        { id: 'pro', name: 'Pro', windows: [], source: '', monthly_usd: 20, ladder: 1 },
        { id: 'max5x', name: 'Max 5x', windows: [], source: '', monthly_usd: 100, ladder: 2 },
      ],
    },
  },
} as unknown as PlansFile

const stats = (complete: number, peak: number) => ({ windows: complete, complete, full: 0, full_minutes: 0, peak_complete: peak, peak_seen: peak })
const fits = (over: Partial<PlanAdvice>): PlanAdvice =>
  ({
    provider: 'anthropic',
    account: null,
    detected: false,
    kind: 'fits',
    plan: 'max5x',
    suggested: null,
    strong: false,
    days: 28,
    observed_days: 28,
    five_hour: stats(30, 15),
    weekly: stats(4, 30),
    session_ratio: 5,
    projected_five_hour: 75,
    projected_weekly_if_same_ratio: 150,
    suggested_has_no_five_hour: false,
    monthly_delta_usd: null,
    ...over,
  }) as PlanAdvice

describe('why a plan that fits is not told to go lower', () => {
  it('names the weekly peak, not missing data, when four full weeks are there', () => {
    i18n.lang = 'en'
    const [item] = buildPlanItems([fits({})], plans)
    expect(item.why).toEqual(['On the plan below (Pro) your highest weekly use would have been ≈ 150%. That is over the 80% margin, so it is not recommended.'])
  })

  it('asks for more data only while the readings are short', () => {
    i18n.lang = 'en'
    const calm = { projected_five_hour: 40, projected_weekly_if_same_ratio: 50, five_hour: stats(30, 8), weekly: stats(4, 10) }
    expect(buildPlanItems([fits({ ...calm, observed_days: 9 })], plans)[0].why).toEqual([expect.stringMatching(/^Judging the plan below needs 14 days/)])
    expect(buildPlanItems([fits(calm)], plans)[0].why).toEqual([])
  })
})

describe('quick jobs on a large model', () => {
  it('names the model that would have saved the most and lists every pair', async () => {
    i18n.lang = 'tr'
    const { buildTipItems } = await import('./tips')
    const [item] = buildTipItems([
      {
        kind: 'smaller_model',
        conversations: 4,
        of: 37,
        turns: 6,
        cost_usd: 4.01,
        alt_usd: 1.89,
        extra_usd: 2.12,
        cost_share_pct: 0.05,
        pairs: [
          { model: 'claude-opus-5-5', alt: 'claude-sonnet-5-5', conversations: 3, cost_usd: 3.0, alt_usd: 1.5 },
          { model: 'claude-fable-5-2', alt: 'claude-opus-5-5', conversations: 1, cost_usd: 1.01, alt_usd: 0.39 },
        ],
        max_requests: 5,
        max_calls: 4,
      },
    ])
    expect(item.what).toMatch(/^Kısa sorular ve küçük düzeltmeler için yeni konuşmayı Sonnet 5\.5 ile başlatın \(\/model sonnet\)\./)
    expect(item.body).toContain('büyük bir modelle başlayan 37 Claude Code konuşmasının 4 tanesinde')
    expect(item.facts.map((f) => f.value)).toEqual(['4 / 37', '6', expect.stringContaining('0,1')])
    expect(item.pairs?.map((p) => [p.model, p.alt, p.conversations])).toEqual([
      ['Opus 5.5', 'Sonnet 5.5', '3'],
      ['Fable 5.2', 'Opus 5.5', '1'],
    ])
    expect(item.link?.target).toBe('sessions:turns')
    expect(item.extraUsd).toBe(2.12)
  })
})
