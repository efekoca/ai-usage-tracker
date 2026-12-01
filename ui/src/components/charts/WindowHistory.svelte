<script lang="ts">
  import { scaleLinear } from 'd3-scale'
  import type { WindowRecord } from '../../lib/api'
  import { fmtDate, fmtDateTime, fmtPct, fmtSpan, t } from '../../lib/i18n.svelte'
  import { labelWidth, stepIndex } from '../../lib/axis'

  let { windows, fromMs, toMs, ariaLabel, height = 150 }: { windows: WindowRecord[]; fromMs: number; toMs: number; ariaLabel: string; height?: number } = $props()

  let width = $state(480)
  let hover: number | null = $state(null)
  const uid = `h${Math.random().toString(36).slice(2, 8)}`
  const m = { top: 10, right: 6, bottom: 22, left: 34 }
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const ih = $derived(height - m.top - m.bottom)
  const x = $derived(scaleLinear().domain([fromMs, toMs]).range([0, iw]).clamp(true))
  const y = $derived(scaleLinear().domain([0, 100]).range([ih, 0]))
  const endOf = (w: WindowRecord) => w.end_ms ?? w.resets_at_ms ?? Math.max(w.last_ms, (w.start_ms ?? w.first_ms) + 60_000)
  // a window that reset early ended before its planned reset, so its end decides whether it is in range
  const shown = $derived(windows.filter((w) => endOf(w) >= fromMs))
  const bars = $derived(
    [...shown].sort((a, b) => (a.start_ms ?? a.first_ms) - (b.start_ms ?? b.first_ms)).map((w, i, all) => {
      // a window starts no earlier than the one before it ended (a reset cannot overlap)
      const prevEnd = i > 0 ? endOf(all[i - 1]) : -Infinity
      const start = Math.max(w.start_ms ?? w.first_ms, Math.min(prevEnd, w.first_ms))
      const end = endOf(w)
      const x0 = x(start)
      const x1 = x(Math.min(end, toMs))
      const bw = Math.max(3, x1 - x0 - 1)
      return { w, x0: x1 - x0 < 3 ? (x0 + x1) / 2 - 1.5 : x0, bw, top: y(w.peak_pct) }
    }),
  )
  const kind = (w: WindowRecord) => (w.full ? 'full' : w.in_progress ? 'running' : w.complete ? 'complete' : 'partial')
  const tickLabel = (ms: number) => (toMs - fromMs < 3 * 864e5 ? fmtDateTime(ms) : fmtDate(ms, 'short'))
  // a centred label keeps half its width clear of the flush-left first one, as `axisPicks` spaces them
  const ticks = $derived.by(() => {
    const n = Math.max(1, Math.min(5, Math.floor(iw / (labelWidth(tickLabel(toMs)) * 1.5 + 8))))
    return Array.from({ length: n + 1 }, (_, i) => fromMs + ((toMs - fromMs) * i) / n)
  })

  const hi = $derived(hover !== null && hover < bars.length ? hover : null)
  /** What the tip says about a window, line by line; a screen reader hears the same. */
  function lines(w: WindowRecord): { text: string; cls: string }[] {
    const out = [
      { text: t('history.tip.span', { from: fmtDateTime(w.start_ms ?? w.first_ms), to: fmtDateTime(w.end_ms ?? w.resets_at_ms ?? w.last_ms) }), cls: 'tip-date' },
      { text: w.complete || w.full ? t('history.tip.peak', { pct: fmtPct(w.peak_pct) }) : t('history.tip.atLeast', { pct: fmtPct(w.peak_pct) }), cls: 'tip-main' },
    ]
    if (w.full) out.push({ text: w.full_minutes !== null ? t('history.tip.full', { d: fmtSpan(w.full_minutes * 60000) }) : t('history.tip.fullOnly'), cls: '' })
    if (w.in_progress) out.push({ text: t('history.tip.running'), cls: '' })
    if (!w.resets_at_ms) out.push({ text: t('history.tip.noReset'), cls: 'subtle' })
    else if (w.end_ms !== null && w.end_ms < w.resets_at_ms) out.push({ text: t('history.tip.earlyReset'), cls: 'subtle' })
    out.push({ text: t('history.tip.readings', { n: w.readings }), cls: 'subtle' })
    return out
  }
  // the arrow keys move along the windows, and a screen reader hears each one
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && hover !== null) {
      hover = null
      return
    }
    const i = stepIndex(e.key, hi ?? bars.length - 1, bars.length)
    if (i === null) return
    e.preventDefault()
    hover = i
  }

  function bar(x0: number, top: number, w: number): string {
    const h = Math.max(1, ih - top)
    const r = Math.min(4, w / 2, h)
    return `M${x0},${ih}V${ih - h + r}Q${x0},${ih - h} ${x0 + r},${ih - h}H${x0 + w - r}Q${x0 + w},${ih - h} ${x0 + w},${ih - h + r}V${ih}Z`
  }
</script>

<div class="wrap" bind:clientWidth={width}>
  <svg
    {width}
    {height}
    role="slider"
    tabindex="0"
    aria-label={ariaLabel}
    aria-valuemin={1}
    aria-valuemax={Math.max(1, bars.length)}
    aria-valuenow={(hi ?? Math.max(0, bars.length - 1)) + 1}
    aria-valuetext={bars.length ? lines(bars[hi ?? bars.length - 1].w).map((l) => l.text).join(', ') : ''}
    onkeydown={key}
    onfocus={() => {
      if (hover === null && bars.length) hover = bars.length - 1
    }}
    onblur={() => (hover = null)}
  >
    <defs>
      <pattern id="{uid}-hatch" width="5" height="5" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
        <rect width="5" height="5" fill="var(--surface)" />
        <line x1="0" y1="0" x2="0" y2="5" stroke="var(--s1)" stroke-width="2" />
      </pattern>
    </defs>
    <g transform="translate({m.left},{m.top})">
      {#each [0, 50, 100] as v (v)}
        <line class:grid={v !== 100} class:full-line={v === 100} x1="0" x2={iw} y1={y(v)} y2={y(v)} />
        <text class="axis" x="-6" y={y(v)} dy="0.32em" text-anchor="end">{fmtPct(v)}</text>
      {/each}
      {#each bars as b, i (b.w.first_ms + ':' + (b.w.resets_at_ms ?? 0))}
        {@const k = kind(b.w)}
        <path
          class="bar {k}"
          class:dim={hi !== null && hi !== i}
          d={bar(b.x0, b.top, b.bw)}
          fill={k === 'partial' ? `url(#${uid}-hatch)` : k === 'full' ? 'var(--critical)' : 'var(--s1)'}
        />
        <rect class="hit" x={b.x0 - 3} y="0" width={b.bw + 6} height={ih} role="presentation" onpointerenter={() => (hover = i)} onpointerleave={() => (hover = null)} />
      {/each}
      {#each ticks as tk, i (tk)}
        <text class="axis" x={x(tk)} y={ih + 16} text-anchor={i === 0 ? 'start' : i === ticks.length - 1 ? 'end' : 'middle'}>{tickLabel(tk)}</text>
      {/each}
      <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
    </g>
  </svg>
  {#if hi !== null}
    {@const b = bars[hi]}
    <div class="tip" style="left:{Math.min(Math.max(m.left + b.x0 + b.bw / 2, 110), width - 110)}px">
      {#each lines(b.w) as l, j (j)}<div class={l.cls}>{l.text}</div>{/each}
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
    min-width: 0;
  }
  svg {
    display: block;
    overflow: visible;
  }
  svg:focus-visible {
    outline-offset: 4px;
  }
  .grid {
    stroke: var(--grid);
  }
  .full-line {
    stroke: var(--axis);
    stroke-dasharray: 3 3;
  }
  .base {
    stroke: var(--axis);
  }
  .axis {
    fill: var(--ink-3);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .bar {
    transition: opacity var(--dur) var(--ease);
  }
  .bar.partial {
    stroke: var(--s1);
    stroke-width: 1;
  }
  .bar.running {
    opacity: 0.55;
  }
  .bar.dim {
    opacity: 0.35;
  }
  .hit {
    fill: transparent;
  }
  .tip {
    position: absolute;
    top: 4px;
    transform: translateX(-50%);
    pointer-events: none;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    box-shadow: var(--shadow-pop);
    border-radius: 10px;
    padding: 8px 10px;
    font-size: 12px;
    min-width: 200px;
    z-index: 5;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .tip-date {
    color: var(--ink-2);
  }
  .tip-main {
    font-weight: 600;
  }
</style>
