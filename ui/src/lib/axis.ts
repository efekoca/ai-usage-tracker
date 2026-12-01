/** About how wide an axis label of the charts' 11px type is. */
export const labelWidth = (text: string) => text.length * 7

/**
 * Which of `n` evenly spaced points along `iw` pixels get a label `wide` pixels across: the first
 * set flush left, the rest centred on their point, and the last one flush right when it fits
 * beside the one before it.
 */
export function axisPicks(n: number, iw: number, wide: number, least = 90): number[] {
  if (n <= 0) return []
  // a centred label needs half its width clear of the flush-left first one, and the gap between
  const slot = Math.max(least, wide * 1.5 + 8)
  const step = Math.max(1, Math.ceil(n / Math.max(2, Math.floor(iw / slot))))
  const out: number[] = []
  for (let i = 0; i < n; i += step) out.push(i)
  const last = out[out.length - 1]
  const gap = n > 1 ? ((n - 1 - last) * iw) / (n - 1) : 0
  if (last !== n - 1 && gap >= wide * 1.5 + 8) out.push(n - 1)
  return out
}

/** How many of a column chart's labels to step over: as many as fit, a multiple of `step` when one is asked for, so hours stay on 0, 3, 6 or 0, 6, 12. */
export function labelEvery(n: number, iw: number, wide: number, step = 0): number {
  // dates keep at least 70px apart; labels on a set step only need their own width
  const slot = step > 0 ? wide + 10 : Math.max(70, wide + 10)
  const fit = Math.max(1, Math.ceil(n / Math.max(2, Math.floor(iw / slot))))
  return step > 0 ? step * Math.ceil(fit / step) : fit
}

const STEPS: Record<string, number> = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 10, PageDown: -10 }

/** The point of `n` a chart's keyboard cursor moves to from `at`, as the session timeline moves it; `null` for a key that does not move it. */
export function stepIndex(key: string, at: number, n: number): number | null {
  if (n <= 0) return null
  if (key in STEPS) return Math.min(n - 1, Math.max(0, at + STEPS[key]))
  if (key === 'Home') return 0
  if (key === 'End') return n - 1
  return null
}
