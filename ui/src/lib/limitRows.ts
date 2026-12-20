import { PROVIDERS, type LimitView, type Provider } from './api'

/**
 * What a limit row can say. `current` has a value read now, `outdated` only an older one,
 * `waiting` none yet (reset since the reading, or no value), `unused` a pool nothing has opened,
 * `locked` five hours held back by a full week, `estimate` the user's own limit.
 */
export type RowKind = 'current' | 'outdated' | 'waiting' | 'unused' | 'locked' | 'estimate'

type Read = Pick<LimitView, 'state' | 'used_pct' | 'resets_at' | 'blocked' | 'source'>

export function rowKind(l: Read): RowKind {
  if (l.blocked && (l.state === 'fresh' || l.state === 'behind')) return 'locked'
  if (l.source === 'user_threshold') return l.used_pct === null ? 'waiting' : 'estimate'
  if (l.state === 'reset' || l.used_pct === null) return 'waiting'
  if (l.state === 'behind' || l.state === 'stale') return 'outdated'
  // an idle Antigravity pool reads 0 with no window open
  if (l.used_pct === 0 && l.resets_at === null) return 'unused'
  return 'current'
}

/** `rowKind` at `now`: an old reading of a full window whose reset is still ahead stays current, since a full window stays full until its reset. */
export function kindAt(l: Read, now: number): RowKind {
  const k = rowKind(l)
  return k === 'outdated' && l.state === 'behind' && l.resets_at !== null && l.resets_at * 1000 > now && (l.used_pct ?? 0) >= 99.5 ? 'current' : k
}

export interface LimitGroup {
  key: string
  provider: Provider
  account: string | null
  limit_id: string
  active: boolean
  plan: string | null
  rows: LimitView[]
}

const minutes = (l: LimitView) => l.window_minutes ?? Number.MAX_SAFE_INTEGER

/** Standard duration in minutes for a known limit window slug, used when `window_minutes` was not supplied. */
export function windowMinutesOf(window?: string): number | null {
  if (!window) return null
  if (window === 'five_hour') return 300
  if (window === 'one_day') return 1440
  if (window === 'seven_day' || window.startsWith('seven_day_')) return 10080
  if (window === 'thirty_day') return 43200
  return null
}

/**
 * How far a window has run, 0 to 100, or null when that is not known. Only a reset still ahead tells:
 * without one, `window_start_ms` is just the earliest the window could have begun.
 */
export function elapsedPct(l: { window_minutes?: number | null; window?: string; resets_at: number | null }, now: number): number | null {
  const mins = l.window_minutes !== undefined ? l.window_minutes : windowMinutesOf(l.window)
  const span = (mins ?? 0) * 60_000
  if (span <= 0 || l.resets_at === null || l.resets_at * 1000 <= now) return null
  return Math.max(0, Math.min(100, ((now - (l.resets_at * 1000 - span)) / span) * 100))
}

/**
 * One card per provider, account and pool, its windows from the shortest; the user's own estimates join the provider's first card.
 * The accounts in use come first, one provider after another, so every provider shows before a second account does.
 */
export function groupLimits(limits: LimitView[]): LimitGroup[] {
  const groups: LimitGroup[] = []
  const add = (l: LimitView, g: LimitGroup | undefined) => {
    if (g) {
      g.rows.push(l)
      g.plan ??= l.plan
      return
    }
    groups.push({ key: `${l.provider}:${l.account ?? ''}:${l.limit_id}`, provider: l.provider, account: l.account, limit_id: l.limit_id, active: l.active, plan: l.plan, rows: [l] })
  }
  for (const l of limits.filter((l) => l.source !== 'user_threshold')) add(l, groups.find((g) => g.provider === l.provider && g.account === l.account && g.limit_id === l.limit_id))
  for (const l of limits.filter((l) => l.source === 'user_threshold')) add(l, groups.find((g) => g.provider === l.provider && g.account === l.account))
  for (const g of groups) g.rows.sort((a, b) => minutes(a) - minutes(b) || a.window.length - b.window.length)
  return sortGroups(groups)
}

/** The accounts in use first, one provider after another, each in the order it came. */
export function sortGroups(groups: LimitGroup[]): LimitGroup[] {
  const rank = (g: LimitGroup) => (g.active ? 0 : 10) + PROVIDERS.indexOf(g.provider)
  return groups.map((g, i) => ({ g, i })).sort((a, b) => rank(a.g) - rank(b.g) || a.i - b.i).map(({ g }) => g)
}

const HEADLINE_RANK: Record<RowKind, number> = { current: 0, estimate: 0, outdated: 1, locked: 2, waiting: 3, unused: 4 }

/** Picks the fullest window to headline a provider's Overview row, leaving the rest in order. */
export function pickHeadline(rows: LimitView[], now = Date.now()): { main: LimitView; rest: LimitView[] } | null {
  if (!rows.length) return null
  const main = rows.reduce((best, r) => {
    const rb = HEADLINE_RANK[kindAt(best, now)]
    const rr = HEADLINE_RANK[kindAt(r, now)]
    if (rr !== rb) return rr < rb ? r : best
    const pb = best.used_pct ?? -1
    const pr = r.used_pct ?? -1
    if (pr !== pb) return pr > pb ? r : best
    return minutes(r) < minutes(best) ? r : best
  })
  return { main, rest: rows.filter((r) => r !== main) }
}
