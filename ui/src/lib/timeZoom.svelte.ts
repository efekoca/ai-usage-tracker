import { api, type Filter, type TimeResolution, type TimeSeries, type TimeSeriesKind } from './api'
import type { Range } from './chartZoom'
import { fmtClock, fmtDate, fmtDateTime, localDate, t } from './i18n.svelte'

export const MIN_TIME_SPAN_MS = 5 * 60_000

/** Local calendar day bounds `[start_ms, end_ms)` for a `YYYY-MM-DD` date string (DST-safe). */
export function dayBounds(dateStr: string): Range {
  const [y, m, d] = dateStr.split('-').map(Number)
  const start = new Date(y, (m || 1) - 1, d || 1, 0, 0, 0, 0).getTime()
  const end = new Date(y, (m || 1) - 1, (d || 1) + 1, 0, 0, 0, 0).getTime()
  return [start, Math.max(start + 1, end)]
}

/** Caps an in-progress period end near `now` so zooming never stretches into future hours. */
export function effectiveFullRange(range: { from_ms: number; to_ms: number }, nowMs = Date.now()): Range {
  const from = range.from_ms
  let to = Math.max(from + 1, range.to_ms)
  if (nowMs > from && nowMs < to) {
    const nextHour = Math.ceil(nowMs / 3_600_000) * 3_600_000
    to = Math.min(to, Math.max(from + 3_600_000, nextHour))
  }
  return [from, to]
}

export function sameLocalDay(aMs: number, bMs: number): boolean {
  const a = new Date(aMs)
  const b = new Date(bMs)
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate()
}

export function resolutionLabel(res: TimeResolution): string {
  return t(`chart.res.${res}`)
}

/** Formats an X-axis tick timestamp according to the visible window span. */
export function formatTimeTick(ms: number, spanMs: number, multiDay: boolean): string {
  if (spanMs > 4 * 86_400_000) return fmtDate(ms, 'short')
  if (spanMs > 20 * 3_600_000 || multiDay) return fmtDateTime(ms)
  return fmtClock(ms)
}

/** Formats the active zoomed time span plus optional resolution badge (`Dec 15, 00:00 – Dec 16, 23:00 (1h)`). */
export function formatTimeRange(fromMs: number, toMs: number, res?: TimeResolution | null): string {
  const endDisplay = Math.max(fromMs, toMs - 1)
  let base: string
  if (res === 'day') {
    base = `${fmtDate(fromMs, 'short')} – ${fmtDate(endDisplay, 'short')}`
  } else if (sameLocalDay(fromMs, endDisplay)) {
    base = `${fmtDate(fromMs, 'short')}, ${fmtClock(fromMs)} – ${fmtClock(toMs)}`
  } else {
    base = `${fmtDateTime(fromMs)} – ${fmtDateTime(endDisplay)}`
  }
  return res ? `${base} (${resolutionLabel(res)})` : base
}

/** Formats a tooltip header timestamp for one bucket `[startMs, endMs)`. */
export function formatBucketTip(startMs: number, endMs: number, res: TimeResolution): string {
  if (res === 'day') return fmtDate(startMs, 'long')
  if (res === '1m') return `${fmtDate(startMs, 'medium')}, ${fmtClock(startMs)}`
  if (sameLocalDay(startMs, Math.max(startMs, endMs - 1))) {
    return `${fmtDate(startMs, 'medium')}, ${fmtClock(startMs)}–${fmtClock(endMs)}`
  }
  return `${fmtDateTime(startMs)} – ${fmtDateTime(endMs)}`
}

/** Maps a bucket timestamp to its local `YYYY-MM-DD` calendar date (used by day-pick charts). */
export function bucketLocalDate(ms: number): string {
  return localDate(new Date(ms))
}

export interface TimeAxisProps {
  /** Full period bounds `[from_ms, to_ms]` in epoch ms. */
  full: Range
  /** Active zoomed `[from_ms, to_ms]` window, or `null` when unzoomed. */
  view: Range | null
  /** Active bucket resolution (`day` | `6h` | `1h` | `15m` | `5m` | `1m`). */
  resolution: TimeResolution
  /** Exact `[start_ms, end_ms]` of each bucket currently passed in `values`. */
  starts: number[]
  ends: number[]
  /** Full-period overview series for the minimap navigator while zoomed. */
  overviewSeries?: number[]
  /** Optional per-bucket values by series key so the minimap reacts to hidden legend series. */
  overviewRows?: Record<string, number>[]
  /** Called on zoom, brush, pan, minimap scrub, or reset (`null`). */
  onview: (next: Range | null, immediate?: boolean) => void
  /** Optional minimum zoom span in ms (defaults to 5 minutes). */
  minSpanMs?: number
}

export interface TimeZoomInput {
  kind: TimeSeriesKind
  full: Range | null
  filter: Filter
  tick: number
  /** Changes (such as switching Period) clear the active zoom window. */
  resetKey: string
  /** When true (e.g. a 1-day Context view), automatically fetches hourly points even while unzoomed. */
  autoDrill?: boolean
}

export interface TimeZoomHandle {
  readonly view: Range | null
  readonly series: TimeSeries | null
  readonly loading: boolean
  setView: (next: Range | null, immediate?: boolean) => void
  reset: () => void
}

/**
 * Coordinates multi-resolution backend drill-down (`get_time_series`) for a zoomed time chart.
 * Zooming out to `null` immediately restores the caller's base series with zero IPC traffic;
 * continuous drag/wheel updates are debounced and race-guarded so stale replies never overwrite newer views.
 */
export function createTimeZoom(getInput: () => TimeZoomInput): TimeZoomHandle {
  let view = $state<Range | null>(null)
  let series = $state<TimeSeries | null>(null)
  let loading = $state(false)
  let gen = 0
  let timer: ReturnType<typeof setTimeout> | undefined
  let lastResetKey = ''
  let lastFetchSig = ''
  let nextImmediate = true

  function cancel() {
    if (timer !== undefined) {
      clearTimeout(timer)
      timer = undefined
    }
  }

  function runFetch(kind: TimeSeriesKind, fromMs: number, toMs: number, filter: Filter, immediate: boolean) {
    cancel()
    const mine = ++gen
    const exec = () => {
      timer = undefined
      loading = true
      api
        .timeSeries(kind, Math.floor(fromMs), Math.ceil(toMs), filter)
        .then(
          (res) => {
            if (mine !== gen) return
            series = res
            loading = false
          },
          () => {
            if (mine !== gen) return
            loading = false
          },
        )
    }
    if (immediate) exec()
    else timer = setTimeout(exec, 90)
  }

  $effect(() => () => {
    cancel()
    gen++
  })

  $effect(() => {
    const { kind, full, filter, tick, resetKey, autoDrill = false } = getInput()
    if (resetKey !== lastResetKey) {
      lastResetKey = resetKey
      cancel()
      gen++
      view = null
      series = null
      loading = false
      lastFetchSig = ''
    }
    const target: Range | null = view ?? (autoDrill && full ? full : null)
    if (!target || target[1] <= target[0]) {
      cancel()
      gen++
      series = null
      loading = false
      lastFetchSig = ''
      return
    }
    const sig = JSON.stringify([kind, Math.floor(target[0]), Math.ceil(target[1]), filter, tick])
    if (sig === lastFetchSig) return
    lastFetchSig = sig
    const immediate = nextImmediate
    nextImmediate = true
    runFetch(kind, target[0], target[1], filter, immediate)
  })

  return {
    get view() {
      return view
    },
    get series() {
      return series
    },
    get loading() {
      return loading
    },
    setView(next: Range | null, immediate = true) {
      if (next === null && view === null) return
      if (next !== null && view !== null && Math.floor(next[0]) === Math.floor(view[0]) && Math.ceil(next[1]) === Math.ceil(view[1])) {
        return
      }
      nextImmediate = immediate
      view = next
    },
    reset() {
      cancel()
      gen++
      view = null
      series = null
      loading = false
      lastFetchSig = ''
    },
  }
}
