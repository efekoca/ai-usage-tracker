<script lang="ts">
  import { scaleLinear } from 'd3-scale'
  import { fmtDate, t } from '../../lib/i18n.svelte'
  import { labelEvery, labelWidth, stepIndex } from '../../lib/axis'
  import { brushDiscrete, clampDiscrete, computeYDomain, computeYTicks, dataMidpointRatio, isZoomed, panDiscrete, wheelZoomFactor, zoomDiscrete, type Range, type ScaleMode } from '../../lib/chartZoom'
  import ChartControls from './ChartControls.svelte'
  import ChartNavigator from './ChartNavigator.svelte'

  type Series = { key: string; label: string; color: string }
  let {
    dates,
    values,
    series,
    format,
    height = 260,
    ariaLabel,
    selected = null,
    onselect,
    xLabel = (k: string) => fmtDate(k, 'short'),
    labelStep = 0,
    legend = true,
    tipLabel = (k: string) => fmtDate(k, 'long'),
    defaultScale = 'zero',
    integerY = false,
    interactive = true,
  }: {
    dates: string[]
    values: Record<string, number>[]
    series: Series[]
    format: (v: number) => string
    height?: number
    ariaLabel: string
    selected?: string | null
    onselect?: (date: string) => void
    xLabel?: (key: string) => string
    tipLabel?: (key: string) => string
    /** 0 = as many labels as fit; else a multiple of it that fits. */
    labelStep?: number
    /** off where the colors are explained beside the chart already */
    legend?: boolean
    defaultScale?: ScaleMode
    integerY?: boolean
    interactive?: boolean
  } = $props()

  const uid = `col-${Math.random().toString(36).slice(2, 9)}`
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
  const fullX = $derived<Range>([0, Math.max(1, n)])
  const minSpan = $derived(Math.min(2, fullX[1]))
  const canZoom = $derived(interactive && n > 2)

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

  const totals = $derived(values.slice(0, n).map((v) => series.reduce((a, s) => a + (v[s.key] ?? 0), 0)))
  const visStart = $derived(Math.max(0, Math.round(vx[0])))
  const visEnd = $derived(Math.min(n - 1, Math.round(vx[1]) - 1))
  const activePin = $derived(!onselect && pinned !== null && pinned >= visStart && pinned <= visEnd ? pinned : null)
  const hi = $derived(hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin)
  const visTotals = $derived(visEnd >= visStart ? totals.slice(visStart, visEnd + 1) : [])
  const nonZeroIndices = $derived(totals.map((v, i) => (v > 0 ? i + 0.5 : -1)).filter((i) => i >= 0))
  const rangeText = $derived(
    zoomed && visEnd >= visStart && n > 0 ? `${xLabel(dates[visStart])} – ${xLabel(dates[visEnd])} (${visEnd - visStart + 1}/${n})` : '',
  )

  const ih = $derived(height - 12 - 26)
  const yDomain = $derived(computeYDomain(visTotals, { mode: scale, minBound: 0 }))
  const y = $derived(scaleLinear().domain(yDomain).range([ih, 0]))
  const ticks = $derived(computeYTicks(y, format, { integerOnly: integerY }))
  const leftMargin = $derived(Math.max(52, Math.max(0, ...ticks.map((tk) => labelWidth(tk.label))) + 14))
  const m = $derived({ top: 12, right: 8, bottom: 26, left: leftMargin })
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const x = $derived(scaleLinear().domain(vx).range([0, iw]))
  const band = $derived(iw / Math.max(1e-9, vx[1] - vx[0]))
  // never wider than its own slot, or a long range draws one bar over the next
  const bw = $derived(Math.min(band * 0.9, Math.max(3, Math.min(28, band * 0.62))))
  const GAP = 2

  const stacks = $derived(
    values.map((v) => {
      let acc = 0
      return series
        .map((s) => {
          const val = v[s.key] ?? 0
          const y0 = acc
          acc += val
          return { key: s.key, color: s.color, y0, y1: acc, val }
        })
        .filter((seg) => seg.val > 0)
    }),
  )
  const visibleCount = $derived(Math.max(1, visEnd - visStart + 1))
  // spaced by the widest label inside the visible slice
  const wide = $derived(Math.max(0, ...dates.slice(visStart, visEnd + 1).map((d) => labelWidth(xLabel(d)))))
  const every = $derived(labelEvery(visibleCount, iw, wide, labelStep))
  const barCenter = (i: number) => x(i + 0.5)
  // a label under the last bars stays inside the chart
  const labelX = (cx: number, text: string) => Math.max(labelWidth(text) / 2, Math.min(cx, iw + m.right - labelWidth(text) / 2))
  // the last visible bar gets a label too, unless it would touch the regular one before it
  const lastLabel = $derived.by(() => {
    const last = visEnd
    if (labelStep !== 0 || last <= visStart || (last - visStart) % every === 0) return -1
    const prev = last - ((last - visStart) % every)
    const at = (i: number) => labelX(barCenter(i), xLabel(dates[i]))
    return at(last) - at(prev) >= (labelWidth(xLabel(dates[last])) + labelWidth(xLabel(dates[prev]))) / 2 + 8 ? last : -1
  })

  function anchorRatio(): number {
    const selIdx = selected ? dates.indexOf(selected) : -1
    const focus = hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin !== null ? activePin : selIdx >= visStart && selIdx <= visEnd ? selIdx : null
    if (focus !== null) return (focus + 0.5 - vx[0]) / Math.max(1e-9, vx[1] - vx[0])
    return dataMidpointRatio(nonZeroIndices, vx)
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
    if (!onselect && Date.now() - preClickAt < 500) {
      pinned = preClickPin
      preClickAt = 0
    }
  }
  function keepVisible(idx: number) {
    if (!zoomed) return
    if (idx < visStart) zoomView = panDiscrete(vx, fullX, idx - visStart)
    else if (idx > visEnd) zoomView = panDiscrete(vx, fullX, idx - visEnd)
  }

  let hitRect: SVGRectElement | undefined = $state()
  function localX(e: PointerEvent | WheelEvent | MouseEvent): number {
    const r = (hitRect ?? (e.currentTarget as Element)).getBoundingClientRect()
    const rel = r.width > 0 ? ((e.clientX - r.left) / r.width) * iw : e.clientX - r.left
    return Math.max(0, Math.min(iw, rel))
  }
  function barAtX(px: number): number | null {
    if (visEnd < visStart) return null
    const idx = Math.floor(x.invert(px))
    return Math.max(visStart, Math.min(visEnd, idx))
  }
  const brushRange = (x0: number, x1: number) => {
    const a = Math.max(vx[0], Math.min(vx[1], x.invert(Math.min(x0, x1))))
    const b = Math.max(vx[0], Math.min(vx[1], x.invert(Math.max(x0, x1))))
    return brushDiscrete(a, b, vx, minSpan, 'slots')
  }
  const brushPreview = $derived.by(() => {
    if (drag?.kind !== 'brush' || !drag.moved || !n) return null
    const r = brushRange(drag.x0, drag.x1)
    const lo = Math.max(0, Math.min(n - 1, r[0]))
    const hiIdx = Math.max(lo, Math.min(n - 1, r[1] - 1))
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
    const px = localX(e)
    ;(e.currentTarget as Element).setPointerCapture?.(e.pointerId)
    if (!canZoom) {
      drag = { kind: 'brush', x0: px, x1: px, clientX0: e.clientX, moved: false }
      return
    }
    const shouldPan = zoomed && (e.shiftKey || !canZoomIn)
    drag = shouldPan ? { kind: 'pan', startX: px, clientX0: e.clientX, range: vx, moved: false } : { kind: 'brush', x0: px, x1: px, clientX0: e.clientX, moved: false }
  }
  function onMove(e: PointerEvent) {
    const px = localX(e)
    if (drag) {
      if (!canZoom) return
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
    hover = barAtX(px)
  }
  function onUp(e: PointerEvent) {
    if (!drag) return
    const cur = drag
    drag = null
    const el = e.currentTarget as Element
    if (el.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId)
    if (cur.moved) {
      suppressClick = true
      if (canZoomIn && cur.kind === 'brush') {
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
    const idx = barAtX(localX(e))
    if (idx === null) return
    if (onselect) onselect(dates[idx])
    else {
      preClickPin = pinned
      preClickAt = Date.now()
      pinned = pinned === idx ? null : idx
    }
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
      doZoom(wheelZoomFactor(e), localX(e) / iw)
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

  const spoken = (i: number) =>
    [tipLabel(dates[i]), ...[...series].reverse().map((s) => `${s.label} ${format(values[i]?.[s.key] ?? 0)}`), ...(series.length > 1 ? [`${t('metric.total')} ${format(totals[i])}`] : [])].join(', ')
  // the arrow keys move along the columns, Enter/Space picks one, and +/-/0 zoom
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && (hover !== null || pinned !== null)) {
      hover = null
      pinned = null
      return
    }
    if ((e.key === 'Enter' || e.key === ' ') && hi !== null) {
      e.preventDefault()
      if (onselect) onselect(dates[hi])
      else pinned = pinned === hi ? null : hi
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
  function start() {
    if (hover !== null || !n) return
    const at = selected ? dates.indexOf(selected) : -1
    if (at >= visStart && at <= visEnd) {
      hover = at
    } else {
      hover = Math.min(n - 1, Math.max(0, visEnd))
    }
  }

  const clampTipX = (px: number, pad: number) => (width < pad * 2 ? width / 2 : Math.min(Math.max(px, pad), width - pad))

  function barPath(x0: number, top: number, bottom: number, w: number, round: boolean): string {
    // a segment thinner than the gaps around it or below the scaled baseline clips cleanly
    bottom = Math.min(ih, bottom)
    top = Math.min(top, bottom)
    const h = bottom - top
    if (h <= 0) return ''
    const r = round ? Math.min(4, w / 2, h) : 0
    return `M${x0},${bottom}V${top + r}${r ? `Q${x0},${top} ${x0 + r},${top}` : ''}H${x0 + w - r}${r ? `Q${x0 + w},${top} ${x0 + w},${top + r}` : ''}V${bottom}Z`
  }

  const showLegend = $derived(legend && series.length > 1)
  const showBar = $derived(showLegend || interactive)
</script>

<div class="wrap" bind:clientWidth={width}>
  {#if showBar}
    <div class="bar">
      {#if showLegend}
        <div class="legend" aria-hidden="true">
          {#each series as s (s.key)}<span><i style="background:{s.color}"></i>{s.label}</span>{/each}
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
  {#snippet plot()}
    <defs>
      <clipPath id="{uid}-clip">
        <rect x="0" y="0" width={iw} height={ih} />
      </clipPath>
    </defs>
    <g transform="translate({m.left},{m.top})">
      {#each ticks as tk (tk.value)}
        <line class="grid" x1="0" x2={iw} y1={y(tk.value)} y2={y(tk.value)} />
        <text class="axis" x="-8" y={y(tk.value)} dy="0.32em" text-anchor="end">{tk.label}</text>
      {/each}
      <g clip-path="url(#{uid}-clip)">
        {#each stacks as segs, i (dates[i])}
          {#if i >= visStart && i <= visEnd}
            {@const cx = barCenter(i)}
            <g class="col" class:dim={hi !== null && hi !== i} class:sel={selected === dates[i] || activePin === i}>
              {#each segs as seg, si (seg.key)}
                {@const top = y(seg.y1) + (si < segs.length - 1 ? GAP / 2 : 0)}
                {@const bottom = y(seg.y0) - (si > 0 ? GAP / 2 : 0)}
                {@const d = barPath(cx - bw / 2, top, bottom, bw, si === segs.length - 1)}
                {#if d}<path {d} fill={seg.color} />{/if}
              {/each}
            </g>
          {/if}
        {/each}
        {#if brushPreview}
          <rect class="brush" x={brushPreview.left} y="0" width={brushPreview.width} height={ih} />
        {/if}
      </g>
      {#each stacks as _, i (dates[i])}
        {#if i >= visStart && i <= visEnd}
          {@const cx = barCenter(i)}
          {#if onselect}
            <!-- semantic option node for keyboard listbox navigation; pointer events live on the persistent overlay -->
            <rect
              class="opt-a11y"
              x={Math.max(0, x(i))}
              y="0"
              width={Math.max(0, Math.min(iw, x(i + 1)) - Math.max(0, x(i)))}
              height={ih}
              id="{uid}-{i}"
              role="option"
              aria-selected={selected === dates[i]}
              aria-label={spoken(i)}
            />
          {/if}
          {#if (i - visStart) % every === 0 || i === lastLabel}
            <text class="axis" x={labelX(cx, xLabel(dates[i]))} y={ih + 18} text-anchor="middle">{xLabel(dates[i])}</text>
          {/if}
        {/if}
      {/each}
      <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
      <rect
        bind:this={hitRect}
        class="hit"
        class:pick={!!onselect}
        class:can-zoom={!onselect && canZoomIn}
        class:can-pan={!onselect && canZoom && zoomed && !canZoomIn}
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
        onclick={onClick}
        ondblclick={onDblClick}
        onwheel={onWheel}
      />
    </g>
  {/snippet}
  <div class="plot">
    {#if onselect}
      <svg {width} {height} role="listbox" tabindex="0" aria-label={ariaLabel} aria-activedescendant={hi !== null ? `${uid}-${hi}` : undefined} onkeydown={key} onfocus={start} onblur={() => (hover = null)}>
        {@render plot()}
      </svg>
    {:else}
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
        onfocus={start}
        onblur={() => (hover = null)}
      >
        {@render plot()}
      </svg>
    {/if}
    {#if brushPreview}
      {@const left = m.left + brushPreview.cx}
      <div class="brush-tip" style="left:{clampTipX(left, 64)}px">{brushPreview.label}</div>
    {/if}
    {#if hi !== null && !brushPreview && hi >= visStart && hi <= visEnd}
      {@const left = m.left + barCenter(hi)}
      <div class="tip" class:pinned={activePin === hi} style="left:{clampTipX(left, 90)}px">
        <div class="tip-date">
          <span>{tipLabel(dates[hi])}</span>
          {#if activePin === hi}<i class="pin-dot" title={t('chart.zoom.pinned')}></i>{/if}
        </div>
        {#each [...series].reverse() as s (s.key)}
          <div class="tip-row"><i style="background:{s.color}"></i><span>{s.label}</span><b class="num">{format(values[hi]?.[s.key] ?? 0)}</b></div>
        {/each}
        {#if series.length > 1}
          <div class="tip-row total"><span>Σ</span><b class="num">{format(totals[hi])}</b></div>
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
      kind="bars"
      series={totals}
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
  }
  .base {
    stroke: var(--axis);
  }
  .axis {
    fill: var(--ink-3);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .col {
    transition: opacity var(--dur) var(--ease);
  }
  .col.dim {
    opacity: 0.45;
  }
  .col.sel path {
    stroke: var(--ink);
    stroke-width: 1.5;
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
  .opt-a11y {
    fill: transparent;
    pointer-events: none;
  }
  .hit {
    fill: transparent;
  }
  .hit.pick {
    cursor: pointer;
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
    height: 10px;
    border-radius: 3px;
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
