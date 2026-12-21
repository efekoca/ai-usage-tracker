<script lang="ts" module>
  export type CompareSeries = {
    label: string
    values: (number | null)[]
    /** Optional per-bucket values keyed by series key so hiding legend series filters the comparison curve too. */
    byKey?: Record<string, number>[]
    dates?: string[]
  }
</script>

<script lang="ts">
  import { area, line, curveMonotoneX } from 'd3-shape'
  import { scaleLinear, scaleTime } from 'd3-scale'
  import { fmtDate, t } from '../../lib/i18n.svelte'
  import { axisPicks, labelWidth, stepIndex } from '../../lib/axis'
  import { brushDiscrete, clampDiscrete, clampRange, computeYDomain, computeYTicks, dataMidpointRatio, isZoomed, panDiscrete, panRange, wheelZoomFactor, zoomDiscrete, zoomRange, type Range, type ScaleMode } from '../../lib/chartZoom'
  import { formatBucketTip, formatTimeRange, formatTimeTick, MIN_TIME_SPAN_MS, sameLocalDay, type TimeAxisProps } from '../../lib/timeZoom.svelte'
  import { copyChartPng, saveChartPng, svgToPngBytes } from '../../lib/chartExport'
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
    exportTitle = '',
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
    timeAxis = null,
    compare = null,
  }: {
    dates: string[]
    values: Record<string, number>[]
    series: Series[]
    format: (v: number) => string
    height?: number
    ariaLabel: string
    /** Title drawn at the top of exported PNGs; falls back to `ariaLabel`. */
    exportTitle?: string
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
    /** Continuous epoch-ms axis with backend multi-resolution drill-down. */
    timeAxis?: TimeAxisProps | null
    /** Optional dashed comparison curve (e.g. previous period totals). */
    compare?: CompareSeries | null
  } = $props()

  const uid = `ac-${Math.random().toString(36).slice(2, 9)}`
  let width = $state(600)
  let svgEl: SVGSVGElement | undefined = $state()
  let hover: number | null = $state(null)
  let pinned: number | null = $state(null)
  let scaleOverride = $state<ScaleMode | null>(null)
  let zoomView = $state<Range | null>(null)
  let hiddenKeys = $state<string[]>([])
  let drag = $state<
    | { kind: 'brush'; x0: number; x1: number; clientX0: number; moved: boolean }
    | { kind: 'pan'; startX: number; clientX0: number; range: Range; moved: boolean }
    | null
  >(null)

  const tm = $derived(timeAxis ?? null)
  const scale = $derived<ScaleMode>(scaleOverride ?? defaultScale)
  const n = $derived(tm ? Math.min(values.length, tm.starts.length, tm.ends.length) : Math.min(dates.length, values.length))
  const fullX = $derived<Range>(tm ? tm.full : [0, Math.max(1, n - 1)])
  const minSpan = $derived(tm ? Math.min(tm.minSpanMs ?? MIN_TIME_SPAN_MS, Math.max(1, fullX[1] - fullX[0])) : Math.min(1, fullX[1] - fullX[0]))
  const canZoom = $derived(interactive && (tm ? fullX[1] - fullX[0] > minSpan * 1.05 : n > 2))

  // reset X zoom and pinned selection when the underlying date range changes
  let lastDataKey = ''
  let lastResKey = ''
  let wheelAccum = 0
  let wheelTs = 0
  let suppressClick = false
  let preClickPin: number | null = null
  let preClickAt = 0
  $effect(() => {
    const k = tm ? `tm:${tm.full[0]}:${tm.full[1]}` : `${n}:${dates[0] ?? ''}:${dates[n - 1] ?? ''}`
    if (k !== lastDataKey) {
      lastDataKey = k
      zoomView = null
      pinned = null
      hover = null
      drag = null
      wheelAccum = 0
    }
  })
  $effect(() => {
    const rk = tm ? `${tm.resolution}:${n}` : ''
    if (rk !== lastResKey) {
      lastResKey = rk
      if (tm) {
        pinned = null
        hover = null
      }
    }
  })

  const vx = $derived<Range>(tm ? (tm.view ? clampRange(tm.view, fullX, minSpan) : fullX) : zoomView ? clampDiscrete(zoomView, fullX, minSpan) : fullX)
  const zoomed = $derived(isZoomed(vx, fullX))
  const canZoomIn = $derived(canZoom && (tm ? vx[1] - vx[0] > minSpan * 1.02 : vx[1] - vx[0] > minSpan))

  // prune hidden series when the chart's available series change; never leave zero series visible
  $effect(() => {
    const valid = new Set(series.map((s) => s.key))
    const next = hiddenKeys.filter((k) => valid.has(k))
    const normalized = next.length >= series.length ? [] : next
    if (normalized.length !== hiddenKeys.length) hiddenKeys = normalized
  })
  const activeSeries = $derived(series.filter((s) => !hiddenKeys.includes(s.key)))
  let preLegClick: { key: string; hidden: string[]; at: number } | null = null
  function toggleSeries(key: string) {
    if (hiddenKeys.includes(key)) {
      hiddenKeys = hiddenKeys.filter((k) => k !== key)
    } else if (activeSeries.length <= 1) {
      // clicking the last visible series restores every series instead of leaving an empty chart
      hiddenKeys = []
    } else {
      hiddenKeys = [...hiddenKeys, key]
    }
  }
  function onLegendClick(e: MouseEvent, key: string) {
    // Ignore the second click of a double-click so `ondblclick` handles isolation cleanly
    if (e.detail >= 2) return
    preLegClick = { key, hidden: [...hiddenKeys], at: Date.now() }
    toggleSeries(key)
  }
  function isolateSeries(key: string) {
    if (series.length <= 1) return
    // Evaluate against the state before click 1 of a real browser `click(1) -> click(2) -> dblclick`
    const base = preLegClick && preLegClick.key === key && Date.now() - preLegClick.at < 600 ? preLegClick.hidden : hiddenKeys
    preLegClick = null
    const baseVisible = series.filter((s) => !base.includes(s.key))
    if (baseVisible.length === 1 && baseVisible[0].key === key) {
      hiddenKeys = []
    } else {
      hiddenKeys = series.filter((s) => s.key !== key).map((s) => s.key)
    }
  }

  const compareValueAt = (i: number): number | null => {
    if (!compare) return null
    if (hiddenKeys.length > 0 && compare.byKey?.[i]) {
      const row = compare.byKey[i]
      return activeSeries.reduce((acc, s) => acc + (row[s.key] ?? 0), 0)
    }
    const v = compare.values[i]
    return v != null && Number.isFinite(v) ? v : null
  }

  // series are overlaid, not stacked, so every line reads as its own value
  const layers = $derived(activeSeries.map((s) => values.slice(0, n).map((v) => [0, v[s.key] ?? 0] as [number, number])))
  const compareLayer = $derived(
    compare ? Array.from({ length: n }, (_, i) => [0, compareValueAt(i) ?? NaN] as [number, number]) : null,
  )
  // plot each bucket at its start timestamp so points sit directly above their date/clock ticks
  const pointPos = (i: number) => (tm ? tm.starts[i] : i)
  // unzoomed line charts span cleanly from first point to last point with zero half-bucket edge gap
  const plotDomain = $derived<Range>(
    tm && !zoomed && n > 1 && tm.starts[n - 1] > tm.starts[0] ? [tm.starts[0], tm.starts[n - 1]] : vx,
  )
  const visBounds = $derived.by((): [number, number] => {
    if (!n) return [0, -1]
    if (!tm) return [Math.max(0, Math.round(vx[0])), Math.min(n - 1, Math.round(vx[1]))]
    if (!zoomed) return [0, n - 1]
    let lo = n
    let hiIdx = -1
    for (let i = 0; i < n; i++) {
      if (tm.ends[i] > vx[0] && tm.starts[i] < vx[1]) {
        if (i < lo) lo = i
        if (i > hiIdx) hiIdx = i
      }
    }
    return hiIdx >= lo ? [lo, hiIdx] : [0, -1]
  })
  const visStart = $derived(visBounds[0])
  const visEnd = $derived(visBounds[1])
  const activePin = $derived(pinned !== null && pinned >= visStart && pinned <= visEnd ? pinned : null)
  // hovering previews any visible point; leaving falls back to the clicked selection
  const hi = $derived(hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin)
  const visValues = $derived.by(() => {
    const out: number[] = []
    for (let i = visStart; i <= visEnd; i++) {
      const row = values[i]
      if (row) {
        for (const s of activeSeries) out.push(row[s.key] ?? 0)
      }
      const cv = compareValueAt(i)
      if (cv !== null) out.push(cv)
    }
    return out
  })
  const finitePositions = $derived.by(() => {
    const out: number[] = []
    for (let i = 0; i < n; i++) {
      const row = values[i]
      if (row && activeSeries.some((s) => Number.isFinite(row[s.key] ?? NaN))) out.push(pointPos(i))
    }
    return out
  })
  const visFiniteCount = $derived.by(() => {
    let count = 0
    for (let i = visStart; i <= visEnd; i++) {
      const row = values[i]
      if (row && activeSeries.some((s) => Number.isFinite(row[s.key] ?? NaN))) count++
    }
    return count
  })
  const showPointDots = $derived((zoomed || (tm !== null && tm.resolution !== 'day')) && visFiniteCount > 0 && visFiniteCount <= 96)
  const miniSeries = $derived.by(() => {
    const rows = tm?.overviewRows ?? values.slice(0, n)
    return rows.map((row) => {
      const vs = activeSeries.map((s) => row?.[s.key] ?? NaN).filter(Number.isFinite)
      if (!vs.length) return NaN
      return sum && activeSeries.length > 1 ? vs.reduce((a, v) => a + v, 0) : vs[0]
    })
  })
  const rangeText = $derived.by(() => {
    if (!zoomed) return ''
    if (tm) return formatTimeRange(vx[0], vx[1], tm.resolution)
    return visStart <= visEnd && n > 0 ? `${xLabel(dates[visStart])} – ${xLabel(dates[visEnd])} (${visEnd - visStart + 1}/${n})` : ''
  })

  const yDomain = $derived(computeYDomain(visValues, { mode: scale, minBound, maxBound }))
  const ih = $derived(height - (frame?.top ?? 12) - (frame?.bottom ?? 26))
  const y = $derived(scaleLinear().domain(yDomain).range([ih, 0]))
  const ticks = $derived(computeYTicks(y, format, { pct }))
  const leftMargin = $derived(Math.max(52, Math.max(0, ...ticks.map((tk) => labelWidth(tk.label))) + 14))
  const m = $derived({ top: frame?.top ?? 12, right: 12, bottom: frame?.bottom ?? 26, left: leftMargin })
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const x = $derived(scaleLinear().domain(plotDomain).range([0, iw]))
  const pxOf = (i: number) => x(pointPos(i))

  const areaGen = $derived(
    area<[number, number]>()
      .defined((d) => Number.isFinite(d[1]))
      .x((_, i) => pxOf(i))
      .y0(() => ih)
      .y1((d) => y(d[1]))
      .curve(curveMonotoneX),
  )
  const lineGen = $derived(
    line<[number, number]>()
      .defined((d) => Number.isFinite(d[1]))
      .x((_, i) => pxOf(i))
      .y((d) => y(d[1]))
      .curve(curveMonotoneX),
  )

  // spaced cleanly without overlapping labels
  const xTickMarks = $derived.by((): { key: string | number; px: number; label: string }[] => {
    if (tm) {
      const [d0, d1] = plotDomain
      // Daily resolution always renders date-only ticks aligned to bucket starts (no noon/clock ticks on 2–5 day ranges)
      if (tm.resolution === 'day' && visEnd >= visStart) {
        const out: { key: number; px: number; label: string }[] = []
        let lastRight = -Infinity
        for (let i = visStart; i <= visEnd; i++) {
          const ms = tm.starts[i]
          if (ms < d0 - 1 || ms > d1 + 1) continue
          const px = x(ms)
          const label = fmtDate(ms, 'short')
          const w = labelWidth(label)
          const left = px < 24 ? px : px > iw - 24 ? px - w : px - w / 2
          if (left < lastRight + 10) continue
          lastRight = left + w
          out.push({ key: ms, px, label })
        }
        return out
      }
      const span = Math.max(1, d1 - d0)
      const multiDay = !sameLocalDay(d0, Math.max(d0, d1 - 1))
      const raw = scaleTime().domain([new Date(d0), new Date(d1)]).range([0, iw]).ticks(8)
      const out: { key: number; px: number; label: string }[] = []
      let lastRight = -Infinity
      for (const dt of raw) {
        const ms = dt.getTime()
        if (ms < d0 - 1 || ms > d1 + 1) continue
        const px = x(ms)
        const label = formatTimeTick(ms, span, multiDay)
        const w = labelWidth(label)
        const left = px < 24 ? px : px > iw - 24 ? px - w : px - w / 2
        if (left < lastRight + 10) continue
        lastRight = left + w
        out.push({ key: ms, px, label })
      }
      return out
    }
    if (!n || visEnd < visStart) return []
    const count = visEnd - visStart + 1
    const wide = Math.max(0, ...dates.slice(visStart, visEnd + 1).map((d) => labelWidth(xLabel(d))))
    return axisPicks(count, iw, wide).map((p) => {
      const idx = visStart + p
      return { key: idx, px: x(idx), label: xLabel(dates[idx]) }
    })
  })

  function anchorRatio(): number {
    const focus = hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin
    if (focus !== null) return Math.max(0, Math.min(1, (pointPos(focus) - vx[0]) / Math.max(1e-9, vx[1] - vx[0])))
    return dataMidpointRatio(finitePositions, vx)
  }
  function doZoom(factor: number, ratio = anchorRatio()) {
    if (!canZoom) return
    if (tm) {
      const next = zoomRange(vx, fullX, factor, ratio, minSpan)
      tm.onview(isZoomed(next, fullX) ? next : null, true)
      return
    }
    const next = zoomDiscrete(vx, fullX, factor, ratio, minSpan)
    zoomView = isZoomed(next, fullX) ? next : null
  }
  function resetZoom() {
    if (tm) tm.onview(null, true)
    else zoomView = null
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
    if (tm) {
      const c = pointPos(idx)
      if (c < vx[0]) tm.onview(panRange(vx, fullX, c - vx[0]), false)
      else if (c > vx[1]) tm.onview(panRange(vx, fullX, c - vx[1]), false)
      return
    }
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
    if (tm) {
      const target = x.invert(px)
      const [d0, d1] = plotDomain
      let best: number | null = null
      let bestDist = Infinity
      // Prefer points strictly inside the visible plot domain so offscreen left-edge buckets never draw over Y-axis labels
      for (let i = visStart; i <= visEnd; i++) {
        const pos = pointPos(i)
        if (pos < d0 - 1 || pos > d1 + 1) continue
        const d = Math.abs(pos - target)
        if (d < bestDist) {
          bestDist = d
          best = i
        }
      }
      if (best !== null) return best
      let fallback = visStart
      for (let i = visStart; i <= visEnd; i++) {
        const d = Math.abs(pointPos(i) - target)
        if (d < bestDist) {
          bestDist = d
          fallback = i
        }
      }
      return fallback
    }
    const i = Math.round(x.invert(px))
    return Math.max(visStart, Math.min(visEnd, i))
  }
  const brushRange = (x0: number, x1: number) => {
    const [d0, d1] = plotDomain
    const a = Math.max(d0, Math.min(d1, x.invert(Math.min(x0, x1))))
    let b = Math.max(d0, Math.min(d1, x.invert(Math.max(x0, x1))))
    // dragging up to the last unzoomed point includes the rest of that final bucket up to fullX[1]
    if (tm && !zoomed && n > 1 && b >= tm.starts[n - 1] - 1000) b = fullX[1]
    return tm ? clampRange([a, b], fullX, minSpan) : brushDiscrete(a, b, vx, minSpan, 'points')
  }
  const brushPreview = $derived.by(() => {
    if (drag?.kind !== 'brush' || !drag.moved || (!tm && !n)) return null
    const r = brushRange(drag.x0, drag.x1)
    const left = Math.min(drag.x0, drag.x1)
    const right = Math.max(drag.x0, drag.x1)
    const label = tm
      ? formatTimeRange(r[0], r[1])
      : `${xLabel(dates[Math.max(0, Math.min(n - 1, r[0]))])} – ${xLabel(dates[Math.max(0, Math.min(n - 1, r[1]))])}`
    return {
      left,
      width: Math.max(0, right - left),
      cx: (left + right) / 2,
      label,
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
        if (tm) tm.onview(panRange(drag.range, fullX, (-dx / iw) * span), false)
        else zoomView = panDiscrete(drag.range, fullX, (-dx / iw) * span)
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
        if (tm) tm.onview(isZoomed(next, fullX) ? next : null, true)
        else zoomView = isZoomed(next, fullX) ? next : null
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
      const factor = wheelZoomFactor(e)
      if (tm) {
        const anchor = Math.max(0, Math.min(1, (x.invert(plotX(e)) - vx[0]) / Math.max(1e-9, vx[1] - vx[0])))
        const next = zoomRange(vx, fullX, factor, anchor, minSpan)
        tm.onview(isZoomed(next, fullX) ? next : null, false)
      } else {
        doZoom(factor, plotX(e) / iw)
      }
    } else if (zoomed && Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      e.preventDefault()
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 240 : 1
      const span = vx[1] - vx[0]
      const raw = ((e.deltaX * unit) / iw) * span
      if (tm) {
        tm.onview(panRange(vx, fullX, raw), false)
        return
      }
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
  // highest finite value first so tooltip order matches visual line height top-to-bottom
  function sortedSeries(i: number): Series[] {
    return activeSeries
      .map((s, idx) => ({ s, idx, v: val(i, s.key) }))
      .sort((a, b) => {
        const af = Number.isFinite(a.v)
        const bf = Number.isFinite(b.v)
        if (af !== bf) return af ? -1 : 1
        if (af && bf && b.v !== a.v) return b.v - a.v
        return a.idx - b.idx
      })
      .map((entry) => entry.s)
  }
  const tipTitle = (i: number) => (tm ? formatBucketTip(tm.starts[i], tm.ends[i], tm.resolution) : tipLabel(dates[i]))
  // a series with no value at a point adds nothing to its sum
  const total = (i: number) => {
    const vs = activeSeries.map((s) => val(i, s.key)).filter(Number.isFinite)
    return vs.length ? vs.reduce((a, v) => a + v, 0) : NaN
  }
  const compareVal = (i: number) => compareValueAt(i)
  const spoken = (i: number) =>
    [
      tipTitle(i),
      ...sortedSeries(i).map((s) => `${s.label} ${shown(val(i, s.key))}`),
      ...(sum && activeSeries.length > 1 ? [`${t('metric.total')} ${shown(total(i))}`] : []),
      ...(compare && compareVal(i) !== null ? [`${compare.label} ${shown(compareVal(i)!)}`] : []),
    ].join(', ')
  const zoomInFactor = $derived(tm ? 0.5 : 0.65)
  const zoomOutFactor = $derived(tm ? 2 : 1 / 0.65)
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
      doZoom(zoomInFactor)
      return
    }
    if (canZoom && e.key === '-') {
      e.preventDefault()
      doZoom(zoomOutFactor)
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
  const navStartLabel = $derived(
    tm ? formatTimeTick(fullX[0], fullX[1] - fullX[0], !sameLocalDay(fullX[0], Math.max(fullX[0], fullX[1] - 1))) : n ? xLabel(dates[0]) : '',
  )
  const navEndLabel = $derived(
    tm ? formatTimeTick(Math.max(fullX[0], fullX[1] - 1), fullX[1] - fullX[0], !sameLocalDay(fullX[0], Math.max(fullX[0], fullX[1] - 1))) : n ? xLabel(dates[n - 1]) : '',
  )

  const showLegend = $derived(legend && (series.length > 1 || !!compare))
  const showBar = $derived(showLegend || interactive)

  function exportOpts() {
    const items = [
      ...activeSeries.map((s) => ({ label: s.label, color: s.color })),
      ...(compare ? [{ label: compare.label, color: 'var(--ink-3)', dashed: true }] : []),
    ]
    return { title: exportTitle || ariaLabel, subtitle: rangeText, legend: items }
  }
  async function copyPng() {
    if (!svgEl) return
    await copyChartPng(await svgToPngBytes(svgEl, exportOpts()))
  }
  async function savePng() {
    if (!svgEl) return false
    return saveChartPng(await svgToPngBytes(svgEl, exportOpts()), exportTitle || ariaLabel)
  }
</script>

<div class="wrap" bind:clientWidth={width}>
  {#if showBar}
    <div class="bar">
      {#if showLegend}
        <div class="legend" role="group" aria-label={t('chart.legend.label')}>
          {#if series.length > 1}
            {#each series as s (s.key)}
              {@const off = hiddenKeys.includes(s.key)}
              <button
                type="button"
                class="leg-btn"
                class:off
                aria-pressed={!off}
                title={t('chart.legend.hint')}
                onclick={(e) => onLegendClick(e, s.key)}
                ondblclick={() => isolateSeries(s.key)}
              ><i style="background:{s.color}"></i><span>{s.label}</span></button>
            {/each}
          {:else if series.length === 1}
            <span class="leg-static"><i style="background:{series[0].color}"></i>{series[0].label}</span>
          {/if}
          {#if compare}
            <span class="leg-static cmp"><i class="dash"></i>{compare.label}</span>
          {/if}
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
          onzoomin={() => doZoom(zoomInFactor)}
          onzoomout={() => doZoom(zoomOutFactor)}
          onreset={resetZoom}
          oncopy={copyPng}
          onsave={savePng}
        />
      {/if}
    </div>
  {/if}
  <div class="plot">
    <svg
      bind:this={svgEl}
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
        if (hover === null && n && visEnd >= visStart) hover = visEnd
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
          {#each layers as layer, li (activeSeries[li].key)}
            <path d={areaGen(layer) ?? ''} fill={activeSeries[li].color} fill-opacity="0.1" />
          {/each}
        </g>
        <g clip-path="url(#{uid}-line-clip)">
          {#if compareLayer}
            <path class="compare-line" d={lineGen(compareLayer) ?? ''} />
          {/if}
          {#each layers as layer, li (activeSeries[li].key)}
            <path d={lineGen(layer) ?? ''} fill="none" stroke={activeSeries[li].color} stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
          {/each}
        </g>
        <g clip-path="url(#{uid}-dot-clip)">
          {#each layers as layer, li (activeSeries[li].key)}
            <!-- isolated points always show as dots; zoomed/sub-day views also mark every real bucket -->
            {#each layer as d, i (i)}
              {#if i >= visStart && i <= visEnd && Number.isFinite(d[1])}
                {@const isolated = !Number.isFinite(layer[i - 1]?.[1] ?? NaN) && !Number.isFinite(layer[i + 1]?.[1] ?? NaN)}
                {#if isolated}
                  <circle cx={pxOf(i)} cy={y(d[1])} r="3.5" fill={activeSeries[li].color} />
                {:else if showPointDots}
                  <circle cx={pxOf(i)} cy={y(d[1])} r="2.4" fill={activeSeries[li].color} stroke="var(--surface)" stroke-width="1" />
                {/if}
              {/if}
            {/each}
          {/each}
        </g>
        <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
        {#each xTickMarks as tk (tk.key)}
          <text class="axis" x={tk.px} y={ih + 18} text-anchor={tk.px < 24 ? 'start' : tk.px > iw - 24 ? 'end' : 'middle'}>{tk.label}</text>
        {/each}
        {#if brushPreview}
          <rect data-export-ignore="true" class="brush" x={brushPreview.left} y="0" width={brushPreview.width} height={ih} />
        {/if}
        {#if hi !== null && !brushPreview && pxOf(hi) >= -1 && pxOf(hi) <= iw + 1}
          <line data-export-ignore="true" class="cross" class:pinned={activePin === hi} x1={pxOf(hi)} x2={pxOf(hi)} y1="0" y2={ih} />
          {#if compareVal(hi) !== null}
            <circle data-export-ignore="true" cx={pxOf(hi)} cy={y(compareVal(hi)!)} r="3.5" fill="var(--surface)" stroke="var(--ink-3)" stroke-width="1.75" />
          {/if}
          {#each layers as layer, li (activeSeries[li].key)}
            {#if Number.isFinite(layer[hi]?.[1] ?? NaN)}
              {#if activePin === hi}
                <circle data-export-ignore="true" class="pin-ring" cx={pxOf(hi)} cy={y(layer[hi][1])} r="7.5" stroke={activeSeries[li].color} />
              {/if}
              <circle data-export-ignore="true" cx={pxOf(hi)} cy={y(layer[hi][1])} r="4.5" fill={activeSeries[li].color} stroke="var(--surface)" stroke-width="2" />
            {/if}
          {/each}
        {/if}
        <rect
          data-export-ignore="true"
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
      {@const left = m.left + pxOf(hi)}
      <div class="tip" class:pinned={activePin === hi} style="left:{clampTipX(left, 90)}px">
        <div class="tip-date">
          <span>{tipTitle(hi)}</span>
          {#if activePin === hi}<i class="pin-dot" title={t('chart.zoom.pinned')}></i>{/if}
        </div>
        {#each sortedSeries(hi) as s (s.key)}
          <div class="tip-row"><i style="background:{s.color}"></i><span>{s.label}</span><b class="num">{shown(val(hi, s.key))}</b></div>
        {/each}
        {#if sum && activeSeries.length > 1}
          <div class="tip-row total"><span>Σ</span><b class="num">{shown(total(hi))}</b></div>
        {/if}
        {#if compare && compareVal(hi) !== null}
          <div class="tip-row cmp">
            <i class="dash"></i>
            <span>{compare.dates?.[hi] ? `${compare.label} (${compare.dates[hi]})` : compare.label}</span>
            <b class="num">{shown(compareVal(hi)!)}</b>
          </div>
        {/if}
      </div>
    {/if}
  </div>
  {#if zoomed}
    <ChartNavigator
      full={fullX}
      view={vx}
      {minSpan}
      discrete={!tm}
      kind="line"
      series={tm?.overviewRows ? miniSeries : (tm?.overviewSeries ?? miniSeries)}
      leftInset={m.left}
      rightInset={m.right}
      startLabel={navStartLabel}
      endLabel={navEndLabel}
      viewLabel={rangeText}
      onchange={(next) => {
        if (tm) tm.onview(isZoomed(next, fullX) ? next : null, false)
        else zoomView = isZoomed(next, fullX) ? next : null
      }}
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
  .compare-line {
    fill: none;
    stroke: var(--ink-3);
    stroke-width: 1.5;
    stroke-dasharray: 4 4;
    stroke-linecap: round;
    opacity: 0.78;
    pointer-events: none;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    font-size: 12px;
    color: var(--ink-2);
  }
  .leg-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    padding: 2px 5px;
    margin: -2px -5px;
    border-radius: 5px;
    cursor: pointer;
    transition:
      opacity var(--dur) var(--ease),
      background var(--dur) var(--ease);
  }
  .leg-btn:hover {
    background: var(--surface-hover);
    color: var(--ink);
  }
  .leg-btn.off {
    opacity: 0.4;
  }
  .leg-btn.off span {
    text-decoration: line-through;
  }
  .leg-static,
  .tip-row {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .leg-static.cmp {
    color: var(--ink-3);
  }
  .legend i,
  .tip-row i {
    width: 10px;
    height: 3px;
    border-radius: 2px;
    display: inline-block;
    flex: none;
  }
  .legend i.dash,
  .tip-row i.dash {
    height: 0;
    border-radius: 0;
    border-top: 2px dashed var(--ink-3);
    background: transparent;
  }
  .tip-row.cmp {
    border-top: 0.5px solid var(--hairline);
    margin-top: 4px;
    padding-top: 4px;
    color: var(--ink-3);
  }
  .tip-row.cmp b {
    font-weight: 500;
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
