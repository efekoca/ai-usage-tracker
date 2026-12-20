import { scaleLinear, type ScaleLinear } from 'd3-scale'
import { fmtPct } from './i18n.svelte'

export type ScaleMode = 'fit' | 'zero'
export type Range = [number, number]

export interface YDomainOptions {
  mode: ScaleMode
  minBound?: number
  maxBound?: number
  /** Fixed top for `zero` mode (e.g. 100 for limit peak charts). */
  fixedZeroMax?: number
  /** Breathing space added above max and below min in `fit` mode. */
  padRatio?: number
}

/**
 * Computes a clean Y-axis domain for either 0-baseline (`zero`) or min–max (`fit`) scaling,
 * clamped to valid bounds (such as [0, 100] for percentages).
 */
export function computeYDomain(values: number[], opts: YDomainOptions): Range {
  const minBound = opts.minBound ?? 0
  const maxBound = opts.maxBound ?? Infinity
  const padRatio = opts.padRatio ?? 0.14
  const finite = values.filter(Number.isFinite)

  if (!finite.length) {
    if (opts.mode === 'zero' && opts.fixedZeroMax !== undefined) return [minBound, opts.fixedZeroMax]
    return [minBound, Number.isFinite(maxBound) ? maxBound : 1]
  }

  let minVal = Infinity
  let maxVal = -Infinity
  for (const v of finite) {
    if (v < minVal) minVal = v
    if (v > maxVal) maxVal = v
  }

  if (opts.mode === 'zero') {
    if (opts.fixedZeroMax !== undefined) return [minBound, opts.fixedZeroMax]
    if (maxVal <= minBound) return [minBound, Number.isFinite(maxBound) ? Math.min(maxBound, minBound + 100) : minBound + 1]
    const [, niceTop] = scaleLinear().domain([minBound, maxVal]).nice(4).domain()
    const top = Math.min(maxBound, Math.max(maxVal, niceTop))
    return [minBound, top > minBound ? top : minBound + 1]
  }

  const span = maxVal - minVal
  let lo: number
  let hi: number
  if (span <= 1e-9) {
    if (maxVal <= minBound) {
      return [minBound, Number.isFinite(maxBound) ? Math.min(maxBound, minBound + 10) : minBound + 1]
    }
    const pad = Number.isFinite(maxBound) ? Math.min(2, (maxBound - minBound) * 0.02) : Math.max(Math.abs(maxVal) * 0.05, 0.5)
    lo = Math.max(minBound, minVal - pad)
    hi = Math.min(maxBound, maxVal + pad)
    if (hi - lo <= 1e-9) lo = Math.max(minBound, hi - 1)
  } else {
    const pad = span * padRatio
    lo = Math.max(minBound, minVal - pad)
    hi = Math.min(maxBound, maxVal + pad)
  }

  const [niceLo, niceHi] = scaleLinear().domain([lo, hi]).nice(4).domain()
  const finalLo = Math.max(minBound, niceLo)
  const finalHi = Math.min(maxBound, niceHi)
  if (finalHi - finalLo > 1e-9) return [finalLo, finalHi]
  return hi - lo > 1e-9 ? [lo, hi] : [minBound, minBound + 1]
}

export interface YTick {
  value: number
  label: string
}

/**
 * Generates clean, non-duplicate Y ticks. Percentage charts automatically increase decimal places
 * when zoomed tightly (e.g. 98.0%, 98.5%, 99.0%) so adjacent ticks stay distinct.
 */
export function computeYTicks(
  y: ScaleLinear<number, number>,
  format: (v: number) => string,
  opts: { count?: number; pct?: boolean; integerOnly?: boolean } = {},
): YTick[] {
  const [d0, d1] = y.domain()
  let raw = y.ticks(opts.count ?? 4)
  if (opts.integerOnly) {
    const ints = raw.filter((v) => Math.abs(v - Math.round(v)) < 1e-9)
    if (ints.length >= 2) raw = ints
    else {
      const a = Math.ceil(d0)
      const b = Math.floor(d1)
      raw = b > a ? [a, b] : [a]
    }
  }
  if (!raw.length) raw = [d0]

  let fmt = format
  if (opts.pct) {
    let minStep = Infinity
    for (let i = 1; i < raw.length; i++) minStep = Math.min(minStep, Math.abs(raw[i] - raw[i - 1]))
    const hasFraction = raw.some((v) => Math.abs(v - Math.round(v)) > 1e-6)
    const digits = minStep < 0.1 ? 2 : minStep < 1 || hasFraction ? 1 : 0
    fmt = (v) => fmtPct(v, digits)
  }

  const out: YTick[] = []
  const seen = new Set<string>()
  for (const value of raw) {
    // avoid "-0" formatting artifacts near zero
    const clean = Math.abs(value) < 1e-12 ? 0 : value
    const label = fmt(clean)
    if (seen.has(label)) continue
    seen.add(label)
    out.push({ value: clean, label })
  }
  return out
}

/** True when `cur` covers strictly less than `full`. */
export function isZoomed(cur: Range, full: Range): boolean {
  const fullSpan = full[1] - full[0]
  if (fullSpan <= 0) return false
  return cur[1] - cur[0] < fullSpan * 0.999
}

/** Clamps a `[start, end]` range inside `full` while preserving its width. */
export function clampRange(range: Range, full: Range, minSpan = 0): Range {
  const fullSpan = full[1] - full[0]
  if (fullSpan <= 0) return [full[0], full[1]]
  const loSpan = Math.min(Math.max(0, minSpan), fullSpan)
  const span = Math.min(fullSpan, Math.max(loSpan, range[1] - range[0]))
  if (span >= fullSpan * 0.999) return [full[0], full[1]]
  let start = range[0]
  let end = start + span
  if (start < full[0]) {
    start = full[0]
    end = start + span
  }
  if (end > full[1]) {
    end = full[1]
    start = end - span
  }
  return [start, end]
}

/**
 * Zooms `cur` by `factor` (`< 1` zooms in, `> 1` zooms out) around `anchorRatio` (0..1),
 * clamped cleanly inside `full` and `minSpan`.
 */
export function zoomRange(cur: Range, full: Range, factor: number, anchorRatio: number, minSpan: number): Range {
  const fullSpan = full[1] - full[0]
  if (fullSpan <= 0) return [full[0], full[1]]
  const ratio = Math.max(0, Math.min(1, anchorRatio))
  const curSpan = Math.max(1e-9, cur[1] - cur[0])
  const anchor = cur[0] + curSpan * ratio
  const loSpan = Math.min(Math.max(1e-9, minSpan), fullSpan)
  const nextSpan = Math.min(fullSpan, Math.max(loSpan, curSpan * factor))
  if (nextSpan >= fullSpan * 0.999) return [full[0], full[1]]
  return clampRange([anchor - nextSpan * ratio, anchor + nextSpan * (1 - ratio)], full, loSpan)
}

/** Shifts `cur` by `delta` domain units without changing its span, clamped inside `full`. */
export function panRange(cur: Range, full: Range, delta: number): Range {
  return clampRange([cur[0] + delta, cur[1] + delta], full)
}

/** Clamps a discrete integer `[lo, hi]` range inside `full`, preserving integer boundaries. */
export function clampDiscrete(range: Range, full: Range, minSpan = 1): Range {
  const f0 = Math.round(full[0])
  const f1 = Math.round(full[1])
  const fullSpan = f1 - f0
  if (fullSpan <= 0) return [f0, f1]
  const loSpan = Math.min(Math.max(1, Math.round(minSpan)), fullSpan)
  const rawSpan = Math.round(range[1]) - Math.round(range[0])
  const span = Math.min(fullSpan, Math.max(loSpan, rawSpan))
  if (span >= fullSpan) return [f0, f1]
  let start = Math.round(range[0])
  if (start < f0) start = f0
  if (start + span > f1) start = f1 - span
  return [start, start + span]
}

/**
 * Zooms a discrete integer `[lo, hi]` range around `anchorRatio` (0..1), guaranteeing at least
 * one discrete step of change when possible so `+` / `−` always respond cleanly on small series.
 */
export function zoomDiscrete(cur: Range, full: Range, factor: number, anchorRatio: number, minSpan: number): Range {
  const f0 = Math.round(full[0])
  const f1 = Math.round(full[1])
  const fullSpan = f1 - f0
  if (fullSpan <= 0) return [f0, f1]
  const loSpan = Math.min(Math.max(1, Math.round(minSpan)), fullSpan)
  const curC = clampDiscrete(cur, [f0, f1], loSpan)
  const curSpan = curC[1] - curC[0]
  const ratio = Math.max(0, Math.min(1, anchorRatio))
  const anchor = curC[0] + curSpan * ratio

  let nextSpan = Math.round(curSpan * factor)
  if (factor < 1 && curSpan > loSpan) nextSpan = Math.min(curSpan - 1, nextSpan)
  else if (factor > 1 && curSpan < fullSpan) nextSpan = Math.max(curSpan + 1, nextSpan)
  nextSpan = Math.min(fullSpan, Math.max(loSpan, nextSpan))
  if (nextSpan >= fullSpan) return [f0, f1]

  const start = Math.round(anchor - nextSpan * ratio)
  return clampDiscrete([start, start + nextSpan], [f0, f1], loSpan)
}

/** Shifts a discrete integer range by `delta` steps without changing its integer span. */
export function panDiscrete(cur: Range, full: Range, delta: number): Range {
  const f0 = Math.round(full[0])
  const f1 = Math.round(full[1])
  const span = Math.round(cur[1]) - Math.round(cur[0])
  if (span >= f1 - f0) return [f0, f1]
  const start = Math.max(f0, Math.min(f1 - span, Math.round(cur[0] + delta)))
  return [start, start + span]
}

/**
 * Converts a continuous brush selection `[a, b]` into a clean discrete integer range:
 * - `mode: 'points'` (AreaChart, indices `0..n-1`): rounds endpoints to the selected points.
 * - `mode: 'slots'` (Columns / SessionTimeline, slots `[i, i+1]`): includes every touched bar.
 */
export function brushDiscrete(a: number, b: number, full: Range, minSpan: number, mode: 'points' | 'slots'): Range {
  const lo = Math.min(a, b)
  const hi = Math.max(a, b)
  const f0 = Math.round(full[0])
  const f1 = Math.round(full[1])
  const loSpan = Math.min(Math.max(1, Math.round(minSpan)), Math.max(1, f1 - f0))
  let start = mode === 'points' ? Math.round(lo) : Math.floor(lo + 1e-9)
  let end = mode === 'points' ? Math.round(hi) : Math.min(f1, hi > lo ? Math.floor(hi - 1e-9) + 1 : Math.floor(hi) + 1)
  if (end - start < loSpan) {
    const mid = (lo + hi) / 2
    start = Math.round(mid - loSpan / 2)
    end = start + loSpan
  }
  return clampDiscrete([start, end], [f0, f1], loSpan)
}

/** Returns the relative anchor ratio (0..1) of the midpoint of active data indices inside `vx`. */
export function dataMidpointRatio(indices: number[], vx: Range): number {
  const span = vx[1] - vx[0]
  if (span <= 0) return 0.5
  let first = Infinity
  let last = -Infinity
  for (const idx of indices) {
    if (idx >= vx[0] && idx <= vx[1]) {
      if (idx < first) first = idx
      if (idx > last) last = idx
    }
  }
  if (!Number.isFinite(first) || !Number.isFinite(last)) return 0.5
  return Math.max(0, Math.min(1, ((first + last) / 2 - vx[0]) / span))
}

/** Converts a pinch or Ctrl/Cmd+wheel delta into a smooth zoom factor (`< 1` in, `> 1` out). */
export function wheelZoomFactor(e: WheelEvent): number {
  const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 240 : 1
  const px = Math.max(-180, Math.min(180, e.deltaY * unit))
  return Math.exp(px * 0.0045)
}
