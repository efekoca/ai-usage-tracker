import type { EffortGroup } from './api'

// Codex lists `ultra` and `persistent` after `max`
const LEVELS = ['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent']

/** Highest level first, then the ones this version does not know, then requests without one. */
export function byLevel(a: string | null, b: string | null): number {
  const rank = (e: string | null) => (e === null ? -2 : LEVELS.indexOf(e))
  return rank(b) - rank(a) || (a ?? '').localeCompare(b ?? '')
}

export interface EffortPart {
  effort: string | null
  group: EffortGroup
  /** Percent of the model's tokens or cost; `null` when a price is missing. */
  share: number | null
}

export function effortParts(groups: EffortGroup[], model: string, metric: 'tokens' | 'cost'): EffortPart[] {
  const own = groups.filter((g) => g.model === model)
  const value = (g: EffortGroup) => (metric === 'tokens' ? g.totals.total_tokens : g.totals.cost_usd)
  const total = own.reduce((sum, g) => sum + value(g), 0)
  const priced = metric === 'tokens' || own.every((g) => g.totals.unpriced_events === 0)
  return own
    .map((group) => ({ effort: group.effort, group, share: priced && total > 0 ? (value(group) / total) * 100 : null }))
    .sort((a, b) => byLevel(a.effort, b.effort))
}

/** The levels that made up most of a model's use, largest first; none too small to show as a percent. */
export function mainEfforts(parts: EffortPart[], max = 3): { effort: string; share: number }[] {
  return parts
    .flatMap((p) => (p.effort !== null && p.share !== null && p.share >= 0.5 ? [{ effort: p.effort, share: p.share }] : []))
    .sort((a, b) => b.share - a.share)
    .slice(0, max)
}
