// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it } from 'vitest'
import type { WidgetData, WidgetItemKind, WidgetSettings } from '../lib/api'
import { i18n } from '../lib/i18n.svelte'
import WidgetView from './WidgetView.svelte'

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
  i18n.lang = 'en'
})

const now = Date.now()
const period = { tokens: 0, cost_usd: 0, has_unpriced: false, tools: [] }
const limit = (provider: 'anthropic' | 'openai', window: string, used: number) => ({ provider, limit_id: '', window, used_pct: used, state: 'fresh' as const, accuracy: 'captured' as const, resets_at: Math.round(now / 1000) + 86_400, observed_ms: now, account: null, active: true, blocked: false })

function render(on: WidgetItemKind[], limits = [limit('anthropic', 'five_hour', 12), limit('anthropic', 'seven_day', 9), limit('anthropic', 'seven_day_fable', 38), limit('openai', 'seven_day', 17)]) {
  const kinds: WidgetItemKind[] = ['limit_five_hour', 'limit_seven_day', 'limit_seven_day_fable']
  const ws = { layout: 'horizontal', limit_style: 'text', items: kinds.map((kind) => ({ kind, enabled: on.includes(kind) })), providers: [], provider_order: ['anthropic', 'openai'], antigravity_pool: 'fullest', accounts: [], show_labels: false, show_icons: false, show_reset_time: false, warn_at: 80, high_at: 95, scale: 1, opacity: 1, corner_radius: 14, text_scale: 1, number_scale: 1, number_weight: 700, tabular_nums: true, font_family: '', accent: '', primary_period: 'today', primary_metric: 'tokens' } as unknown as WidgetSettings
  const data: WidgetData = { today: period, days7: period, month1: period, limits, providers: ['anthropic', 'openai'], opencode: false, accounts: [], updated_ms: now, cache: null }
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(WidgetView, { target, props: { data, ws } })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  // the parts sit apart by layout, not by spaces
  return [...target.querySelectorAll('.textlimit')].map((el) => [...el.children].map((x) => x.textContent?.trim()).join(' '))
}

describe("Claude's Fable week on the widget", () => {
  it('joins the Claude line only when its item is on', () => {
    i18n.lang = 'tr'
    expect(render(['limit_five_hour', 'limit_seven_day'])).toEqual(['5 sa %12 · Hafta %9', 'Hafta %17'])
    expect(render(['limit_five_hour', 'limit_seven_day', 'limit_seven_day_fable'])).toEqual(['5 sa %12 · Hafta %9 · Fable %38', 'Hafta %17'])
  })

  it('leaves an account without it as it was', () => {
    expect(render(['limit_seven_day', 'limit_seven_day_fable'], [limit('anthropic', 'seven_day', 9)])).toEqual(['Week 9%'])
    expect(render(['limit_seven_day_fable'], [limit('anthropic', 'seven_day', 9)])).toEqual([])
  })

  it('draws the elapsed-time pace marker on bar-style limit rows in both used and remaining modes', () => {
    const kinds: WidgetItemKind[] = ['limit_five_hour', 'limit_seven_day']
    const baseWs = { layout: 'horizontal', limit_style: 'bar', items: kinds.map((kind) => ({ kind, enabled: true })), providers: [], provider_order: ['anthropic'], antigravity_pool: 'fullest', accounts: [], show_labels: true, show_icons: false, show_reset_time: true, warn_at: 80, high_at: 95, scale: 1, opacity: 1, corner_radius: 14, text_scale: 1, number_scale: 1, number_weight: 700, tabular_nums: true, font_family: '', accent: '', primary_period: 'today', primary_metric: 'tokens' } as unknown as WidgetSettings
    const five = { ...limit('anthropic', 'five_hour', 86), window_minutes: 300, resets_at: Math.round((now + 37 * 60_000) / 1000) }
    const data: WidgetData = { today: period, days7: period, month1: period, limits: [five], providers: ['anthropic'], opencode: false, accounts: [], updated_ms: now, cache: null }

    const mountBar = (mode: 'used' | 'remaining') => {
      const target = document.body.appendChild(document.createElement('div'))
      const c = mount(WidgetView, { target, props: { data, ws: baseWs, mode } })
      flushSync()
      done.push(() => {
        unmount(c)
        target.remove()
      })
      return target.querySelector<HTMLElement>('.bm')
    }

    const usedMark = mountBar('used')
    expect(usedMark).not.toBeNull()
    expect(Math.round(Number.parseFloat(usedMark!.style.left))).toBe(88)

    const leftMark = mountBar('remaining')
    expect(leftMark).not.toBeNull()
    expect(Math.round(Number.parseFloat(leftMark!.style.left))).toBe(12)
  })

  it('falls back to daily and 30-day plan windows when a provider has neither 5-hour nor weekly limits', () => {
    expect(render(['limit_five_hour', 'limit_seven_day'], [limit('openai', 'thirty_day', 42)])).toEqual(['30 days 42%'])
    i18n.lang = 'tr'
    expect(render(['limit_five_hour', 'limit_seven_day'], [limit('openai', 'one_day', 15), limit('openai', 'thirty_day', 42)])).toEqual(['Gün %15 · 30 gün %42'])
    // Fable-only mode stays quiet when the provider has no Fable window
    expect(render(['limit_seven_day_fable'], [limit('openai', 'thirty_day', 42)])).toEqual([])
    // When a provider already has a usual window (e.g. weekly), enabling only 5-hour must not fall back to 30-day
    expect(render(['limit_five_hour'], [limit('openai', 'seven_day', 20), limit('openai', 'thirty_day', 42)])).toEqual([])
  })
})
