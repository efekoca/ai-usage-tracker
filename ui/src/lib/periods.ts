import type { Period } from './api'
import { localDate } from './i18n.svelte'

export type QuickChoice = 'today' | 'days7' | 'month1'
export type MoreChoice = 'lastWeek' | 'lastMonth' | 'months3' | 'months6' | 'year1' | 'all' | 'custom'
export type PeriodChoice = QuickChoice | MoreChoice

export const QUICK_CHOICES: QuickChoice[] = ['today', 'days7', 'month1']
export const MORE_CHOICES: MoreChoice[] = ['lastWeek', 'lastMonth', 'months3', 'months6', 'year1', 'all', 'custom']

/** Previous calendar week (Monday to Sunday) before `today` (YYYY-MM-DD). */
export function lastWeekRange(today: string): { from: string; to: string } {
  const d = new Date(`${today}T00:00:00`)
  const sinceMonday = (d.getDay() + 6) % 7
  const mon = new Date(d.getFullYear(), d.getMonth(), d.getDate() - sinceMonday - 7)
  const sun = new Date(mon.getFullYear(), mon.getMonth(), mon.getDate() + 6)
  return { from: localDate(mon), to: localDate(sun) }
}

/** Previous calendar month (1st to last day) before `today` (YYYY-MM-DD). */
export function lastMonthRange(today: string): { from: string; to: string } {
  const d = new Date(`${today}T00:00:00`)
  const first = new Date(d.getFullYear(), d.getMonth() - 1, 1)
  const last = new Date(d.getFullYear(), d.getMonth(), 0)
  return { from: localDate(first), to: localDate(last) }
}

export function periodChoice(p: Period, today: string): PeriodChoice {
  if (p.kind !== 'custom') return p.kind
  const lw = lastWeekRange(today)
  if (p.from === lw.from && p.to === lw.to) return 'lastWeek'
  const lm = lastMonthRange(today)
  if (p.from === lm.from && p.to === lm.to) return 'lastMonth'
  return 'custom'
}
