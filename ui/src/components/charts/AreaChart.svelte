<script lang="ts">
  import { area, line, curveMonotoneX } from 'd3-shape'
  import { scaleLinear } from 'd3-scale'
  import { fmtDate, t } from '../../lib/i18n.svelte'
  import { axisPicks, labelWidth, stepIndex } from '../../lib/axis'
  import { clampRange, computeYDomain, computeYTicks, isZoomed, panRange, wheelZoomFactor, zoomRange, type Range, type ScaleMode } from '../../lib/chartZoom'
  import ChartControls from './ChartControls.svelte'

  type Series = { key: string; label: string; color: string }
  let {
    dates,
    values,
    series,
    format,
    height = 220,
    ariaLabel,
    sum = true,
    xLabel = (d: string) => fmtDate(d, 'short'),
    tipLabel = (d: string) => fmtDate(d, 'long'),
    legend = true,
    frame = undefined,
    defaultScale = 'fit',
    minBound = 0,
    maxBound = Infinity,
    pct = false,
    interactive = true,
  }: {
    dates: string[]
    values: Record<string, number>[]
    series: Series[]
    format: (v: number) => string
    height?: number
    ariaLabel: string
    /** false when the series are statistics of one quantity (avg, p90), which do not add up */
    sum?: boolean
    xLabel?: (d: string) => string
    tipLabel?: (d: string) => string
    /** false when the page shows the series' names itself */
    legend?: boolean
    /** the plot's top and bottom margins, to line up with a chart beside it */
    frame?: { top: number; bottom: number }
    defaultScale?: ScaleMode
    minBound?: number
    maxBound?: number
    /** adaptive decimal precision for percentage Y-axis ticks */
    pct?: boolean
    interactive?: boolean
  } = $props()

  const uid = `ac-${Math.random().toString(36).slice(2, 9)}`
  let width = $state(600)
  let hover: number | null = $state(null)
  let scaleOverride = $state<ScaleMode | null>(null)
  let zoomView = $state<Range | null>(null)
  let drag = $state<
    | { kind: 'brush'; x0: number; x1: number; moved: boolean }
    | { kind: 'pan'; startX: number; range: Range; moved: boolean }
    | null
  >(null)

  const scale = $derived<ScaleMode>(scaleOverride ?? defaultScale)
  const n = $derived(Math.min(dates.length, values.length))
  const fullX = $derived<Range>([0, Math.max(1, dates.length - 1)])
  const minSpan = $derived(Math.min(1, fullX[1] - fullX[0]))
  const canZoom = $derived(interactive && dates.length > 2)

  // reset X zoom when the underlying date range changes
  let lastDataKey = ''
  $effect(() => {
    const k = `${dates.length}:${dates[0] ?? ''}:${dates.at(-1) ?? ''}`
    if (k !== lastDataKey) {
      lastDataKey = k
      zoomView = null
      drag = null
    }
  })

  const vx = $derived<Range>(zoomView ? clampRange(zoomView, fullX, minSpan) : fullX)
  const zoomed = $derived(isZoomed(vx, fullX))
  const canZoomIn = $derived(canZoom && vx[1] - vx[0] > minSpan + 1e-6)

  // the data can shrink under a resting pointer
  const hi = $derived(hover !== null && hover < dates.length && hover < values.length ? hover : null)

  // series are overlaid, not stacked, so every line reads as its own value
  const layers = $derived(series.map((s) => values.map((v) => [0, v[s.key] ?? 0] as [number, number])))
  const visStart = $derived(Math.max(0, Math.floor(vx[0])))
  const visEnd = $derived(Math.min(values.length - 1, Math.ceil(vx[1])))
  const visValues = $derived.by(() => {
    const out: number[] = []
    for (let i = visStart; i <= visEnd; i++) {
      const row = values[i]
      if (!row) continue
      for (const s of series) out.push(row[s.key] ?? 0)
    }
    return out
  })

  const yDomain = $derived(computeYDomain(visValues, { mode: scale, minBound, maxBound }))
  const ih = $derived(height - (frame?.top ?? 12) - (frame?.bottom ?? 26))
  const y = $derived(scaleLinear().domain(yDomain).range([ih, 0]))
  const ticks = $derived(computeYTicks(y, format, { pct }))
  const leftMargin = $derived(Math.max(52, Math.max(0, ...ticks.map((tk) => labelWidth(tk.label))) + 14))
  const m = $derived({ top: frame?.top ?? 12, right: 12, bottom: frame?.bottom ?? 26, left: leftMargin })
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const x = $derived(scaleLinear().domain(vx).range([0, iw]))

  const areaGen = $derived(
    area<[number, number]>()
      .defined((d) => Number.isFinite(d[1]))
      .x((_, i) => x(i))
      .y0(() => ih)
      .y1((d) => y(d[1]))
      .curve(curveMonotoneX),
  )
  const lineGen = $derived(
    line<[number, number]>()
      .defined((d) => Number.isFinite(d[1]))
      .x((_, i) => x(i))
      .y((d) => y(d[1]))
      .curve(curveMonotoneX),
  )

  // spaced by the widest label inside the visible window
  const xLabels = $derived.by(() => {
    if (!dates.length) return [] as number[]
    const lo = Math.max(0, Math.ceil(vx[0] - 1e-6))
    const hiIdx = Math.min(dates.length - 1, Math.floor(vx[1] + 1e-6))
    const count = hiIdx - lo + 1
    if (count <= 0) return [] as number[]
    const wide = Math.max(0, ...dates.slice(lo, hiIdx + 1).map((d) => labelWidth(xLabel(d))))
    return axisPicks(count, iw, wide).map((p) => lo + p)
  })

  function anchorRatio(): number {
    if (hi !== null && hi >= vx[0] && hi <= vx[1]) return (hi - vx[0]) / Math.max(1e-9, vx[1] - vx[0])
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
  function keepVisible(idx: number) {
    if (!zoomed) return
    if (idx < vx[0]) zoomView = panRange(vx, fullX, idx - vx[0])
    else if (idx > vx[1]) zoomView = panRange(vx, fullX, idx - vx[1])
  }

  function plotX(e: PointerEvent | WheelEvent): number {
    const r = (e.currentTarget as SVGRectElement).getBoundingClientRect()
    const rel = r.width > 0 ? ((e.clientX - r.left) / r.width) * iw : e.clientX - r.left
    return Math.max(0, Math.min(iw, rel))
  }
  function onDown(e: PointerEvent) {
    if (!canZoom || e.button !== 0) return
    const px = plotX(e)
    ;(e.currentTarget as Element).setPointerCapture?.(e.pointerId)
    drag = zoomed && !e.shiftKey ? { kind: 'pan', startX: px, range: vx, moved: false } : { kind: 'brush', x0: px, x1: px, moved: false }
  }
  function move(e: PointerEvent) {
    const px = plotX(e)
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
    const lo = Math.max(0, Math.ceil(vx[0] - 1e-6))
    const hiIdx = Math.min(dates.length - 1, Math.floor(vx[1] + 1e-6))
    const i = Math.round(x.invert(px))
    hover = Math.max(lo, Math.min(hiIdx, i))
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
      if (b - a > 1e-6) {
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
      doZoom(wheelZoomFactor(e), plotX(e) / iw)
    } else if (zoomed && Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      e.preventDefault()
      const span = vx[1] - vx[0]
      zoomView = panRange(vx, fullX, (e.deltaX / iw) * span)
    }
  }

  const val = (i: number, k: string) => values[i]?.[k] ?? 0
  const shown = (v: number) => (Number.isFinite(v) ? format(v) : '—')
  // a series with no value at a point adds nothing to its sum
  const total = (i: number) => {
    const vs = series.map((s) => val(i, s.key)).filter(Number.isFinite)
    return vs.length ? vs.reduce((a, v) => a + v, 0) : NaN
  }
  const spoken = (i: number) =>
    [tipLabel(dates[i]), ...[...series].reverse().map((s) => `${s.label} ${shown(val(i, s.key))}`), ...(sum && series.length > 1 ? [`${t('metric.total')} ${shown(total(i))}`] : [])].join(', ')
  // the arrow keys move along the points, and +/-/0 zoom when interactive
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
    const i = stepIndex(e.key, hi ?? n - 1, n)
    if (i === null) return
    e.preventDefault()
    hover = i
    keepVisible(i)
  }

  const showLegend = $derived(legend && series.length > 1)
  const showBar = $derived(showLegend || interactive)
</script>

<div class="wrap" bind:clientWidth={width}>
  {#if showBar}
    <div class="bar">
      {#if showLegend}
        <div class="legend" aria-hidden="true">
          {#each series as s (s.key)}
            <span><i style="background:{s.color}"></i>{s.label}</span>
          {/each}
        </div>
      {/if}
      {#if interactive}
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
      {/if}
    </div>
  {/if}
  <svg
    {width}
    {height}
    role="slider"
    tabindex="0"
    aria-label={ariaLabel}
    aria-valuemin={1}
    aria-valuemax={Math.max(1, n)}
    aria-valuenow={(hi ?? Math.max(0, n - 1)) + 1}
    aria-valuetext={n ? spoken(hi ?? n - 1) : ''}
    onkeydown={key}
    onfocus={() => {
      if (hover === null && n) hover = Math.min(n - 1, Math.floor(vx[1]))
    }}
    onblur={() => (hover = null)}
  >
    <defs>
      <clipPath id="{uid}-area-clip">
        <rect x="0" y="0" width={iw} height={ih} />
      </clipPath>
      <clipPath id="{uid}-line-clip">
        <rect x="-5" y="-5" width={iw + 10} height={ih + 10} />
      </clipPath>
    </defs>
    <g transform="translate({m.left},{m.top})">
      {#each ticks as tk (tk.value)}
        <line class="grid" x1="0" x2={iw} y1={y(tk.value)} y2={y(tk.value)} />
        <text class="axis" x="-8" y={y(tk.value)} dy="0.32em" text-anchor="end">{tk.label}</text>
      {/each}
      <g clip-path="url(#{uid}-area-clip)">
        {#each layers as layer, li (series[li].key)}
          <path d={areaGen(layer) ?? ''} fill={series[li].color} fill-opacity="0.1" />
        {/each}
      </g>
      <g clip-path="url(#{uid}-line-clip)">
        {#each layers as layer, li (series[li].key)}
          <path d={lineGen(layer) ?? ''} fill="none" stroke={series[li].color} stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
          <!-- points with no neighbours draw no line segment, so show them as dots -->
          {#each layer as d, i (i)}
            {#if i >= vx[0] - 1e-6 && i <= vx[1] + 1e-6 && Number.isFinite(d[1]) && !Number.isFinite(layer[i - 1]?.[1] ?? NaN) && !Number.isFinite(layer[i + 1]?.[1] ?? NaN)}
              <circle cx={x(i)} cy={y(d[1])} r="3.5" fill={series[li].color} />
            {/if}
          {/each}
        {/each}
      </g>
      <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
      {#each xLabels as i (i)}
        {@const px = x(i)}
        <text class="axis" x={px} y={ih + 18} text-anchor={px < 24 ? 'start' : px > iw - 24 ? 'end' : 'middle'}>{xLabel(dates[i])}</text>
      {/each}
      {#if drag?.kind === 'brush' && drag.moved}
        <rect class="brush" x={Math.min(drag.x0, drag.x1)} y="0" width={Math.abs(drag.x1 - drag.x0)} height={ih} />
      {/if}
      {#if hi !== null && hi >= vx[0] - 1e-6 && hi <= vx[1] + 1e-6}
        <line class="cross" x1={x(hi)} x2={x(hi)} y1="0" y2={ih} />
        {#each layers as layer, li (series[li].key)}
          {#if Number.isFinite(layer[hi]?.[1] ?? NaN)}
            <circle cx={x(hi)} cy={y(layer[hi][1])} r="4.5" fill={series[li].color} stroke="var(--surface)" stroke-width="2" />
          {/if}
        {/each}
      {/if}
      <rect
        class="hit"
        class:can-zoom={canZoom && !zoomed}
        class:can-pan={canZoom && zoomed}
        class:panning={drag?.kind === 'pan' && drag.moved}
        width={iw}
        height={ih}
        role="presentation"
        onpointerdown={onDown}
        onpointermove={move}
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
  {#if hi !== null && hi >= vx[0] - 1e-6 && hi <= vx[1] + 1e-6}
    {@const left = m.left + x(hi)}
    <div class="tip" class:with-bar={showBar} style="left:{Math.min(Math.max(left, 90), width - 90)}px">
      <div class="tip-date">{tipLabel(dates[hi])}</div>
      {#each [...series].reverse() as s (s.key)}
        <div class="tip-row"><i style="background:{s.color}"></i><span>{s.label}</span><b class="num">{shown(val(hi, s.key))}</b></div>
      {/each}
      {#if sum && series.length > 1}
        <div class="tip-row total"><span>Σ</span><b class="num">{shown(total(hi))}</b></div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
  }
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 12px;
    margin-bottom: 6px;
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
    stroke-width: 1;
  }
  .base {
    stroke: var(--axis);
    stroke-width: 1;
  }
  .axis {
    fill: var(--ink-3);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .cross {
    stroke: var(--ink-3);
    stroke-width: 1;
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
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
    font-size: 12px;
    color: var(--ink-2);
  }
  .legend span,
  .tip-row {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .legend i,
  .tip-row i {
    width: 10px;
    height: 3px;
    border-radius: 2px;
    display: inline-block;
  }
  .tip {
    position: absolute;
    top: 6px;
    transform: translateX(-50%);
    pointer-events: none;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    box-shadow: var(--shadow-pop);
    border-radius: 10px;
    padding: 8px 10px;
    font-size: 12px;
    min-width: 170px;
    z-index: 5;
  }
  .tip.with-bar {
    top: 30px;
  }
  .tip-date {
    color: var(--ink-2);
    margin-bottom: 4px;
  }
  .tip-row {
    display: flex;
    width: 100%;
  }
  .tip-row span {
    flex: 1;
    color: var(--ink-2);
  }
  .tip-row.total {
    border-top: 0.5px solid var(--hairline);
    margin-top: 4px;
    padding-top: 4px;
  }
</style>
