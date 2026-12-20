<script lang="ts">
  import { scaleLinear } from 'd3-scale'
  import type { WindowRecord } from '../../lib/api'
  import { fmtDate, fmtDateTime, fmtPct, fmtSpan, t } from '../../lib/i18n.svelte'
  import { labelWidth, stepIndex } from '../../lib/axis'
  import { clampRange, computeYDomain, computeYTicks, isZoomed, panRange, wheelZoomFactor, zoomRange, type Range, type ScaleMode } from '../../lib/chartZoom'
  import ChartControls from './ChartControls.svelte'

  let {
    windows,
    fromMs,
    toMs,
    ariaLabel,
    height = 150,
    defaultScale = 'zero',
    interactive = true,
  }: {
    windows: WindowRecord[]
    fromMs: number
    toMs: number
    ariaLabel: string
    height?: number
    defaultScale?: ScaleMode
    interactive?: boolean
  } = $props()

  let width = $state(480)
  let hover: number | null = $state(null)
  let scaleOverride = $state<ScaleMode | null>(null)
  let zoomView = $state<Range | null>(null)
  let drag = $state<
    | { kind: 'brush'; x0: number; x1: number; moved: boolean }
    | { kind: 'pan'; startX: number; range: Range; moved: boolean }
    | null
  >(null)

  const uid = `h${Math.random().toString(36).slice(2, 8)}`
  const scale = $derived<ScaleMode>(scaleOverride ?? defaultScale)
  const fullX = $derived<Range>([fromMs, Math.max(fromMs + 1, toMs)])
  const fullSpan = $derived(fullX[1] - fullX[0])
  const minSpan = $derived(Math.min(fullSpan, Math.max(6 * 3600_000, fullSpan / 60)))
  const canZoom = $derived(interactive && fullSpan > minSpan * 1.05)

  let lastRangeKey = ''
  $effect(() => {
    const k = `${fromMs}:${toMs}`
    if (k !== lastRangeKey) {
      lastRangeKey = k
      zoomView = null
      drag = null
    }
  })

  const vx = $derived<Range>(zoomView ? clampRange(zoomView, fullX, minSpan) : fullX)
  const zoomed = $derived(isZoomed(vx, fullX))
  const canZoomIn = $derived(canZoom && vx[1] - vx[0] > minSpan + 1)

  const endOf = (w: WindowRecord) => w.end_ms ?? w.resets_at_ms ?? Math.max(w.last_ms, (w.start_ms ?? w.first_ms) + 60_000)
  // a window that reset early ended before its planned reset, so its end decides whether it is in range
  const shown = $derived(windows.filter((w) => endOf(w) >= vx[0] && (w.start_ms ?? w.first_ms) <= vx[1]))
  const yDomain = $derived(
    scale === 'zero'
      ? ([0, 100] as Range)
      : computeYDomain(
          shown.map((w) => w.peak_pct),
          { mode: 'fit', minBound: 0, maxBound: 100 },
        ),
  )
  const ih = $derived(height - 10 - 22)
  const y = $derived(scaleLinear().domain(yDomain).range([ih, 0]))
  const yTicks = $derived(
    scale === 'zero'
      ? [0, 50, 100].map((value) => ({ value, label: fmtPct(value) }))
      : computeYTicks(y, (v) => fmtPct(v), { pct: true }),
  )
  const leftMargin = $derived(Math.max(38, Math.max(0, ...yTicks.map((tk) => labelWidth(tk.label))) + 10))
  const m = $derived({ top: 10, right: 6, bottom: 22, left: leftMargin })
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const x = $derived(scaleLinear().domain(vx).range([0, iw]).clamp(true))

  const bars = $derived(
    [...shown]
      .sort((a, b) => (a.start_ms ?? a.first_ms) - (b.start_ms ?? b.first_ms))
      .map((w, i, all) => {
        // a window starts no earlier than the one before it ended (a reset cannot overlap)
        const prevEnd = i > 0 ? endOf(all[i - 1]) : -Infinity
        const start = Math.max(w.start_ms ?? w.first_ms, Math.min(prevEnd, w.first_ms))
        const end = endOf(w)
        const x0 = x(Math.max(start, vx[0]))
        const x1 = x(Math.min(end, vx[1]))
        const bw = Math.max(3, x1 - x0 - 1)
        return { w, start, end, x0: x1 - x0 < 3 ? (x0 + x1) / 2 - 1.5 : x0, bw, top: y(w.peak_pct) }
      }),
  )
  const kind = (w: WindowRecord) => (w.full ? 'full' : w.in_progress ? 'running' : w.complete ? 'complete' : 'partial')
  const tickLabel = (ms: number) => (vx[1] - vx[0] < 3 * 864e5 ? fmtDateTime(ms) : fmtDate(ms, 'short'))
  // a centred label keeps half its width clear of the flush-left first one, as `axisPicks` spaces them
  const ticks = $derived.by(() => {
    const n = Math.max(1, Math.min(5, Math.floor(iw / (labelWidth(tickLabel(vx[1])) * 1.5 + 8))))
    return Array.from({ length: n + 1 }, (_, i) => vx[0] + ((vx[1] - vx[0]) * i) / n)
  })

  const hi = $derived(hover !== null && hover < bars.length ? hover : null)

  function anchorRatio(): number {
    if (hi !== null && bars[hi]) return Math.max(0, Math.min(1, (bars[hi].x0 + bars[hi].bw / 2) / iw))
    return 0.5
  }
  function doZoom(factor: number, ratio = anchorRatio()) {
    if (!canZoom) return
    const next = zoomRange(vx, fullX, factor, ratio, minSpan)
    zoomView = isZoomed(next, fullX) ? next : null
  }
  function resetZoom() {
    zoomView = null
  }

  let hitRect: SVGRectElement | undefined = $state()
  function localX(e: PointerEvent | WheelEvent): number {
    const r = (hitRect ?? (e.currentTarget as Element)).getBoundingClientRect()
    const rel = r.width > 0 ? ((e.clientX - r.left) / r.width) * iw : e.clientX - r.left
    return Math.max(0, Math.min(iw, rel))
  }
  function barAtX(px: number): number | null {
    let best: number | null = null
    let bestDist = Infinity
    for (let i = 0; i < bars.length; i++) {
      const b = bars[i]
      if (px >= b.x0 - 3 && px <= b.x0 + b.bw + 3) {
        const d = Math.abs(px - (b.x0 + b.bw / 2))
        if (d < bestDist) {
          bestDist = d
          best = i
        }
      }
    }
    return best
  }
  function onDown(e: PointerEvent) {
    if (!canZoom || e.button !== 0) return
    const px = localX(e)
    ;(e.currentTarget as Element).setPointerCapture?.(e.pointerId)
    drag = zoomed && !e.shiftKey ? { kind: 'pan', startX: px, range: vx, moved: false } : { kind: 'brush', x0: px, x1: px, moved: false }
  }
  function onMove(e: PointerEvent) {
    const px = localX(e)
    if (drag) {
      if (drag.kind === 'brush') {
        const moved = drag.moved || Math.abs(px - drag.x0) >= 6
        drag = { ...drag, x1: px, moved }
        if (moved) hover = null
        return
      }
      const dx = px - drag.startX
      const moved = drag.moved || Math.abs(dx) >= 4
      drag = { ...drag, moved }
      if (moved) {
        hover = null
        const span = drag.range[1] - drag.range[0]
        zoomView = panRange(drag.range, fullX, (-dx / iw) * span)
        return
      }
    }
    hover = barAtX(px)
  }
  function onUp(e: PointerEvent) {
    if (!drag) return
    const cur = drag
    drag = null
    const el = e.currentTarget as Element
    if (el.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId)
    if (cur.kind === 'brush' && cur.moved) {
      const a = x.invert(Math.min(cur.x0, cur.x1))
      const b = x.invert(Math.max(cur.x0, cur.x1))
      if (b - a > 1) {
        const next = clampRange([a, b], fullX, minSpan)
        zoomView = isZoomed(next, fullX) ? next : null
      }
    }
  }
  function onCancel(e: PointerEvent) {
    drag = null
    const el = e.currentTarget as Element
    if (el.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId)
  }
  function onWheel(e: WheelEvent) {
    if (!canZoom) return
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault()
      doZoom(wheelZoomFactor(e), localX(e) / iw)
    } else if (zoomed && Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      e.preventDefault()
      const span = vx[1] - vx[0]
      zoomView = panRange(vx, fullX, (e.deltaX / iw) * span)
    }
  }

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
  // the arrow keys move along the windows, and +/-/0 zoom
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && hover !== null) {
      hover = null
      return
    }
    if (canZoom && (e.key === '+' || e.key === '=')) {
      e.preventDefault()
      doZoom(0.65)
      return
    }
    if (canZoom && e.key === '-') {
      e.preventDefault()
      doZoom(1 / 0.65)
      return
    }
    if (canZoom && e.key === '0' && zoomed) {
      e.preventDefault()
      resetZoom()
      return
    }
    const i = stepIndex(e.key, hi ?? bars.length - 1, bars.length)
    if (i === null) return
    e.preventDefault()
    hover = i
  }

  function bar(x0: number, top: number, w: number): string {
    const clampedTop = Math.min(ih - 1, top)
    const h = Math.max(1, ih - clampedTop)
    const r = Math.min(4, w / 2, h)
    return `M${x0},${ih}V${ih - h + r}Q${x0},${ih - h} ${x0 + r},${ih - h}H${x0 + w - r}Q${x0 + w},${ih - h} ${x0 + w},${ih - h + r}V${ih}Z`
  }
</script>

<div class="wrap" bind:clientWidth={width}>
  {#if interactive}
    <div class="bar-head">
      <ChartControls
        scaleMode={scale}
        onscale={(next) => (scaleOverride = next)}
        {canZoom}
        {zoomed}
        {canZoomIn}
        onzoomin={() => doZoom(0.65)}
        onzoomout={() => doZoom(1 / 0.65)}
        onreset={resetZoom}
      />
    </div>
  {/if}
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
      <clipPath id="{uid}-clip">
        <rect x="0" y="0" width={iw} height={ih} />
      </clipPath>
    </defs>
    <g transform="translate({m.left},{m.top})">
      {#each yTicks as tk (tk.value)}
        <line class:grid={tk.value !== 100} class:full-line={tk.value === 100} x1="0" x2={iw} y1={y(tk.value)} y2={y(tk.value)} />
        <text class="axis" x="-6" y={y(tk.value)} dy="0.32em" text-anchor="end">{tk.label}</text>
      {/each}
      <g clip-path="url(#{uid}-clip)">
        {#each bars as b, i (b.w.first_ms + ':' + (b.w.resets_at_ms ?? 0))}
          {@const k = kind(b.w)}
          <path
            class="bar {k}"
            class:dim={hi !== null && hi !== i}
            d={bar(b.x0, b.top, b.bw)}
            fill={k === 'partial' ? `url(#${uid}-hatch)` : k === 'full' ? 'var(--critical)' : 'var(--s1)'}
          />
        {/each}
        {#if drag?.kind === 'brush' && drag.moved}
          <rect class="brush" x={Math.min(drag.x0, drag.x1)} y="0" width={Math.abs(drag.x1 - drag.x0)} height={ih} />
        {/if}
      </g>
      {#each ticks as tk, i (tk)}
        <text class="axis" x={x(tk)} y={ih + 16} text-anchor={i === 0 ? 'start' : i === ticks.length - 1 ? 'end' : 'middle'}>{tickLabel(tk)}</text>
      {/each}
      <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
      <rect
        bind:this={hitRect}
        class="hit"
        class:can-zoom={canZoom && !zoomed}
        class:can-pan={canZoom && zoomed}
        class:panning={drag?.kind === 'pan' && drag.moved}
        x="0"
        y="0"
        width={iw}
        height={ih}
        role="presentation"
        onpointerdown={onDown}
        onpointermove={onMove}
        onpointerup={onUp}
        onpointercancel={onCancel}
        onpointerleave={() => {
          if (!drag) hover = null
        }}
        ondblclick={resetZoom}
        onwheel={onWheel}
      />
    </g>
  </svg>
  {#if hi !== null}
    {@const b = bars[hi]}
    <div class="tip" class:with-bar={interactive} style="left:{Math.min(Math.max(m.left + b.x0 + b.bw / 2, 110), width - 110)}px">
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
  .bar-head {
    display: flex;
    align-items: center;
    margin-bottom: 4px;
    min-height: 24px;
  }
  svg {
    display: block;
    overflow: visible;
    user-select: none;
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
  .brush {
    fill: color-mix(in srgb, var(--accent) 16%, transparent);
    stroke: var(--accent);
    stroke-width: 1;
    pointer-events: none;
  }
  .hit {
    fill: transparent;
  }
  .hit.can-zoom {
    cursor: crosshair;
  }
  .hit.can-pan {
    cursor: grab;
  }
  .hit.panning {
    cursor: grabbing;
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
  .tip.with-bar {
    top: 30px;
  }
  .tip-date {
    color: var(--ink-2);
  }
  .tip-main {
    font-weight: 600;
  }
</style>
