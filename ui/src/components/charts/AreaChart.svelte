<script lang="ts">
  import { area, line, curveMonotoneX } from 'd3-shape'
  import { scaleLinear } from 'd3-scale'
  import { fmtDate, t } from '../../lib/i18n.svelte'
  import { axisPicks, labelWidth, stepIndex } from '../../lib/axis'
  import { brushDiscrete, clampDiscrete, computeYDomain, computeYTicks, dataMidpointRatio, isZoomed, panDiscrete, wheelZoomFactor, zoomDiscrete, type Range, type ScaleMode } from '../../lib/chartZoom'
  import ChartControls from './ChartControls.svelte'
  import ChartNavigator from './ChartNavigator.svelte'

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
  let pinned: number | null = $state(null)
  let scaleOverride = $state<ScaleMode | null>(null)
  let zoomView = $state<Range | null>(null)
  let drag = $state<
    | { kind: 'brush'; x0: number; x1: number; clientX0: number; moved: boolean }
    | { kind: 'pan'; startX: number; clientX0: number; range: Range; moved: boolean }
    | null
  >(null)

  const scale = $derived<ScaleMode>(scaleOverride ?? defaultScale)
  const n = $derived(Math.min(dates.length, values.length))
  const fullX = $derived<Range>([0, Math.max(1, n - 1)])
  const minSpan = $derived(Math.min(1, fullX[1] - fullX[0]))
  const canZoom = $derived(interactive && n > 2)

  // reset X zoom and pinned selection when the underlying date range changes
  let lastDataKey = ''
  let wheelAccum = 0
  let wheelTs = 0
  let suppressClick = false
  let preClickPin: number | null = null
  let preClickAt = 0
  $effect(() => {
    const k = `${n}:${dates[0] ?? ''}:${dates[n - 1] ?? ''}`
    if (k !== lastDataKey) {
      lastDataKey = k
      zoomView = null
      pinned = null
      drag = null
      wheelAccum = 0
    }
  })

  const vx = $derived<Range>(zoomView ? clampDiscrete(zoomView, fullX, minSpan) : fullX)
  const zoomed = $derived(isZoomed(vx, fullX))
  const canZoomIn = $derived(canZoom && vx[1] - vx[0] > minSpan)

  // series are overlaid, not stacked, so every line reads as its own value
  const layers = $derived(series.map((s) => values.slice(0, n).map((v) => [0, v[s.key] ?? 0] as [number, number])))
  const visStart = $derived(Math.max(0, Math.round(vx[0])))
  const visEnd = $derived(Math.min(n - 1, Math.round(vx[1])))
  const activePin = $derived(pinned !== null && pinned >= visStart && pinned <= visEnd ? pinned : null)
  // hovering previews any visible point; leaving falls back to the clicked selection
  const hi = $derived(hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin)
  const visValues = $derived.by(() => {
    const out: number[] = []
    for (let i = visStart; i <= visEnd; i++) {
      const row = values[i]
      if (!row) continue
      for (const s of series) out.push(row[s.key] ?? 0)
    }
    return out
  })
  const finiteIndices = $derived.by(() => {
    const out: number[] = []
    for (let i = 0; i < n; i++) {
      const row = values[i]
      if (row && series.some((s) => Number.isFinite(row[s.key] ?? NaN))) out.push(i)
    }
    return out
  })
  const miniSeries = $derived.by(() =>
    values.slice(0, n).map((row) => {
      const vs = series.map((s) => row?.[s.key] ?? NaN).filter(Number.isFinite)
      if (!vs.length) return NaN
      return sum && series.length > 1 ? vs.reduce((a, v) => a + v, 0) : vs[0]
    }),
  )
  const rangeText = $derived(
    zoomed && visStart <= visEnd && n > 0 ? `${xLabel(dates[visStart])} – ${xLabel(dates[visEnd])} (${visEnd - visStart + 1}/${n})` : '',
  )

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
    if (!n || visEnd < visStart) return [] as number[]
    const count = visEnd - visStart + 1
    const wide = Math.max(0, ...dates.slice(visStart, visEnd + 1).map((d) => labelWidth(xLabel(d))))
    return axisPicks(count, iw, wide).map((p) => visStart + p)
  })

  function anchorRatio(): number {
    const focus = hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin
    if (focus !== null) return (focus - vx[0]) / Math.max(1e-9, vx[1] - vx[0])
    return dataMidpointRatio(finiteIndices, vx)
  }
  function doZoom(factor: number, ratio = anchorRatio()) {
    if (!canZoom) return
    const next = zoomDiscrete(vx, fullX, factor, ratio, minSpan)
    zoomView = isZoomed(next, fullX) ? next : null
  }
  function resetZoom() {
    zoomView = null
    wheelAccum = 0
  }
  function onDblClick() {
    if (!zoomed) return
    resetZoom()
    if (Date.now() - preClickAt < 500) {
      pinned = preClickPin
      preClickAt = 0
    }
  }
  function keepVisible(idx: number) {
    if (!zoomed) return
    if (idx < visStart) zoomView = panDiscrete(vx, fullX, idx - visStart)
    else if (idx > visEnd) zoomView = panDiscrete(vx, fullX, idx - visEnd)
  }

  function plotX(e: PointerEvent | WheelEvent | MouseEvent): number {
    const r = (e.currentTarget as SVGRectElement).getBoundingClientRect()
    const rel = r.width > 0 ? ((e.clientX - r.left) / r.width) * iw : e.clientX - r.left
    return Math.max(0, Math.min(iw, rel))
  }
  function pointAtX(px: number): number | null {
    if (!n || visEnd < visStart) return null
    const i = Math.round(x.invert(px))
    return Math.max(visStart, Math.min(visEnd, i))
  }
  const brushRange = (x0: number, x1: number) => {
    const a = Math.max(vx[0], Math.min(vx[1], x.invert(Math.min(x0, x1))))
    const b = Math.max(vx[0], Math.min(vx[1], x.invert(Math.max(x0, x1))))
    return brushDiscrete(a, b, vx, minSpan, 'points')
  }
  const brushPreview = $derived.by(() => {
    if (drag?.kind !== 'brush' || !drag.moved || !n) return null
    const r = brushRange(drag.x0, drag.x1)
    const lo = Math.max(0, Math.min(n - 1, r[0]))
    const hiIdx = Math.max(lo, Math.min(n - 1, r[1]))
    const left = Math.min(drag.x0, drag.x1)
    const right = Math.max(drag.x0, drag.x1)
    return {
      left,
      width: Math.max(0, right - left),
      cx: (left + right) / 2,
      label: `${xLabel(dates[lo])} – ${xLabel(dates[hiIdx])}`,
    }
  })

  function onDown(e: PointerEvent) {
    if (e.button !== 0) return
    suppressClick = false
    const px = plotX(e)
    ;(e.currentTarget as Element).setPointerCapture?.(e.pointerId)
    const shouldPan = zoomed && (e.shiftKey || !canZoomIn)
    drag = shouldPan ? { kind: 'pan', startX: px, clientX0: e.clientX, range: vx, moved: false } : { kind: 'brush', x0: px, x1: px, clientX0: e.clientX, moved: false }
  }
  function move(e: PointerEvent) {
    const px = plotX(e)
    if (drag) {
      if (drag.kind === 'brush') {
        if (!canZoomIn) return
        const moved = drag.moved || Math.abs(e.clientX - drag.clientX0) >= 8
        drag = { ...drag, x1: px, moved }
        if (moved) hover = null
        return
      }
      const dx = px - drag.startX
      const moved = drag.moved || Math.abs(e.clientX - drag.clientX0) >= 6
      drag = { ...drag, moved }
      if (moved) {
        hover = null
        const span = drag.range[1] - drag.range[0]
        zoomView = panDiscrete(drag.range, fullX, (-dx / iw) * span)
        return
      }
    }
    hover = pointAtX(px)
  }
  function onUp(e: PointerEvent) {
    if (!drag) return
    const cur = drag
    drag = null
    const el = e.currentTarget as Element
    if (el.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId)
    if (cur.moved) {
      suppressClick = true
      if (cur.kind === 'brush' && canZoomIn) {
        const next = brushRange(cur.x0, cur.x1)
        zoomView = isZoomed(next, fullX) ? next : null
      }
    }
  }
  function onClick(e: MouseEvent) {
    if (suppressClick) {
      suppressClick = false
      return
    }
    if (e.detail >= 2) return
    const idx = pointAtX(plotX(e))
    if (idx === null) return
    preClickPin = pinned
    preClickAt = Date.now()
    pinned = pinned === idx ? null : idx
  }
  function onCancel(e: PointerEvent) {
    drag = null
    suppressClick = false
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
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 240 : 1
      const span = vx[1] - vx[0]
      const raw = ((e.deltaX * unit) / iw) * span
      const now = e.timeStamp || Date.now()
      if (now - wheelTs > 250 || (wheelAccum !== 0 && Math.sign(raw) !== Math.sign(wheelAccum))) wheelAccum = 0
      wheelTs = now
      wheelAccum += raw
      const whole = Math.trunc(wheelAccum)
      if (whole !== 0) {
        wheelAccum -= whole
        zoomView = panDiscrete(vx, fullX, whole)
      }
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
    if (e.key === 'Escape' && (hover !== null || pinned !== null)) {
      hover = null
      pinned = null
      return
    }
    if ((e.key === 'Enter' || e.key === ' ') && hi !== null) {
      e.preventDefault()
      pinned = pinned === hi ? null : hi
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
    const i = stepIndex(e.key, hi ?? Math.min(n - 1, Math.max(0, visEnd)), n)
    if (i === null) return
    e.preventDefault()
    hover = i
    keepVisible(i)
  }

  const clampTipX = (px: number, pad: number) => (width < pad * 2 ? width / 2 : Math.min(Math.max(px, pad), width - pad))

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
          {rangeText}
          onzoomin={() => doZoom(0.65)}
          onzoomout={() => doZoom(1 / 0.65)}
          onreset={resetZoom}
        />
      {/if}
    </div>
  {/if}
  <div class="plot">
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
          <rect x="0" y="-5" width={iw} height={ih + 10} />
        </clipPath>
        <clipPath id="{uid}-dot-clip">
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
          {/each}
        </g>
        <g clip-path="url(#{uid}-dot-clip)">
          {#each layers as layer, li (series[li].key)}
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
        {#if brushPreview}
          <rect class="brush" x={brushPreview.left} y="0" width={brushPreview.width} height={ih} />
        {/if}
        {#if hi !== null && !brushPreview}
          <line class="cross" class:pinned={activePin === hi} x1={x(hi)} x2={x(hi)} y1="0" y2={ih} />
          {#each layers as layer, li (series[li].key)}
            {#if Number.isFinite(layer[hi]?.[1] ?? NaN)}
              {#if activePin === hi}
                <circle class="pin-ring" cx={x(hi)} cy={y(layer[hi][1])} r="7.5" stroke={series[li].color} />
              {/if}
              <circle cx={x(hi)} cy={y(layer[hi][1])} r="4.5" fill={series[li].color} stroke="var(--surface)" stroke-width="2" />
            {/if}
          {/each}
        {/if}
        <rect
          class="hit"
          class:can-zoom={canZoomIn}
          class:can-pan={canZoom && zoomed && !canZoomIn}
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
          onclick={onClick}
          ondblclick={onDblClick}
          onwheel={onWheel}
        />
      </g>
    </svg>
    {#if brushPreview}
      {@const left = m.left + brushPreview.cx}
      <div class="brush-tip" style="left:{clampTipX(left, 64)}px">{brushPreview.label}</div>
    {/if}
    {#if hi !== null && !brushPreview}
      {@const left = m.left + x(hi)}
      <div class="tip" class:pinned={activePin === hi} style="left:{clampTipX(left, 90)}px">
        <div class="tip-date">
          <span>{tipLabel(dates[hi])}</span>
          {#if activePin === hi}<i class="pin-dot" title={t('chart.zoom.pinned')}></i>{/if}
        </div>
        {#each [...series].reverse() as s (s.key)}
          <div class="tip-row"><i style="background:{s.color}"></i><span>{s.label}</span><b class="num">{shown(val(hi, s.key))}</b></div>
        {/each}
        {#if sum && series.length > 1}
          <div class="tip-row total"><span>Σ</span><b class="num">{shown(total(hi))}</b></div>
        {/if}
      </div>
    {/if}
  </div>
  {#if zoomed}
    <ChartNavigator
      full={fullX}
      view={vx}
      {minSpan}
      discrete
      kind="line"
      series={miniSeries}
      leftInset={m.left}
      rightInset={m.right}
      startLabel={n ? xLabel(dates[0]) : ''}
      endLabel={n ? xLabel(dates[n - 1]) : ''}
      viewLabel={rangeText}
      onchange={(next) => (zoomView = isZoomed(next, fullX) ? next : null)}
      onreset={resetZoom}
    />
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
  }
  .plot {
    position: relative;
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
  .cross.pinned {
    stroke: var(--accent);
    stroke-width: 1.5;
  }
  .pin-ring {
    fill: none;
    stroke-width: 1.5;
    opacity: 0.55;
    pointer-events: none;
  }
  .brush {
    fill: color-mix(in srgb, var(--accent) 16%, transparent);
    stroke: var(--accent);
    stroke-width: 1;
    pointer-events: none;
  }
  .brush-tip {
    position: absolute;
    top: 8px;
    transform: translateX(-50%);
    pointer-events: none;
    background: var(--accent);
    color: var(--accent-ink, #fff);
    border-radius: 6px;
    padding: 2px 7px;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    box-shadow: var(--shadow-pop);
    z-index: 6;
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
    max-width: calc(100% - 16px);
    box-sizing: border-box;
    z-index: 5;
  }
  .tip.pinned {
    border-color: color-mix(in srgb, var(--accent) 55%, var(--hairline-strong));
  }
  .tip-date {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    color: var(--ink-2);
    margin-bottom: 4px;
  }
  .pin-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
    flex: none;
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
