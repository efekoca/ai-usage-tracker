<script lang="ts">
  import { scaleLinear, scaleTime } from 'd3-scale'
  import { fmtDate, t } from '../../lib/i18n.svelte'
  import { labelEvery, labelWidth, stepIndex } from '../../lib/axis'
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
    height = 260,
    ariaLabel,
    exportTitle = '',
    selected = null,
    onselect,
    xLabel = (k: string) => fmtDate(k, 'short'),
    labelStep = 0,
    legend = true,
    tipLabel = (k: string) => fmtDate(k, 'long'),
    defaultScale = 'zero',
    integerY = false,
    interactive = true,
    timeAxis = null,
  }: {
    dates: string[]
    values: Record<string, number>[]
    series: Series[]
    format: (v: number) => string
    height?: number
    ariaLabel: string
    /** Title drawn at the top of exported PNGs; falls back to `ariaLabel`. */
    exportTitle?: string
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
    /** Continuous epoch-ms axis with backend multi-resolution drill-down. */
    timeAxis?: TimeAxisProps | null
  } = $props()

  const uid = `col-${Math.random().toString(36).slice(2, 9)}`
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
  const fullX = $derived<Range>(tm ? tm.full : [0, Math.max(1, n)])
  const minSpan = $derived(tm ? Math.min(tm.minSpanMs ?? MIN_TIME_SPAN_MS, Math.max(1, fullX[1] - fullX[0])) : Math.min(2, fullX[1]))
  const canZoom = $derived(interactive && (tm ? fullX[1] - fullX[0] > minSpan * 1.05 : n > 2))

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
      hiddenKeys = []
    } else {
      hiddenKeys = [...hiddenKeys, key]
    }
  }
  function onLegendClick(e: MouseEvent, key: string) {
    if (e.detail >= 2) return
    preLegClick = { key, hidden: [...hiddenKeys], at: Date.now() }
    toggleSeries(key)
  }
  function isolateSeries(key: string) {
    if (series.length <= 1) return
    const base = preLegClick && preLegClick.key === key && Date.now() - preLegClick.at < 600 ? preLegClick.hidden : hiddenKeys
    preLegClick = null
    const baseVisible = series.filter((s) => !base.includes(s.key))
    if (baseVisible.length === 1 && baseVisible[0].key === key) {
      hiddenKeys = []
    } else {
      hiddenKeys = series.filter((s) => s.key !== key).map((s) => s.key)
    }
  }

  const totals = $derived(values.slice(0, n).map((v) => activeSeries.reduce((a, s) => a + (v[s.key] ?? 0), 0)))
  const miniTotals = $derived(
    tm?.overviewRows ? tm.overviewRows.map((row) => activeSeries.reduce((a, s) => a + (row?.[s.key] ?? 0), 0)) : (tm?.overviewSeries ?? totals),
  )
  // unzoomed daily columns keep the final day's full slot width so today's bar is not clipped mid-day
  const plotDomain = $derived<Range>(
    tm && !zoomed && tm.resolution === 'day' && n > 0 && tm.ends[n - 1] > tm.starts[0] ? [tm.starts[0], tm.ends[n - 1]] : vx,
  )
  const visBounds = $derived.by((): [number, number] => {
    if (!n) return [0, -1]
    if (!tm) return [Math.max(0, Math.round(vx[0])), Math.min(n - 1, Math.round(vx[1]) - 1)]
    if (!zoomed && tm.resolution === 'day') return [0, n - 1]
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
  const activePin = $derived(!onselect && pinned !== null && pinned >= visStart && pinned <= visEnd ? pinned : null)
  const hi = $derived(hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin)
  const visTotals = $derived(visEnd >= visStart ? totals.slice(visStart, visEnd + 1) : [])
  const barPos = (i: number) => (tm ? (tm.starts[i] + tm.ends[i]) / 2 : i + 0.5)
  const nonZeroPositions = $derived(totals.map((v, i) => (v > 0 ? barPos(i) : -1)).filter((p) => p >= 0))
  const rangeText = $derived.by(() => {
    if (!zoomed) return ''
    if (tm) return formatTimeRange(vx[0], vx[1], tm.resolution)
    return visEnd >= visStart && n > 0 ? `${xLabel(dates[visStart])} – ${xLabel(dates[visEnd])} (${visEnd - visStart + 1}/${n})` : ''
  })

  const ih = $derived(height - 12 - 26)
  const yDomain = $derived(computeYDomain(visTotals, { mode: scale, minBound: 0 }))
  const y = $derived(scaleLinear().domain(yDomain).range([ih, 0]))
  const ticks = $derived(computeYTicks(y, format, { integerOnly: integerY }))
  const leftMargin = $derived(Math.max(52, Math.max(0, ...ticks.map((tk) => labelWidth(tk.label))) + 14))
  const m = $derived({ top: 12, right: 8, bottom: 26, left: leftMargin })
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const x = $derived(scaleLinear().domain(plotDomain).range([0, iw]))
  const band = $derived(iw / Math.max(1e-9, vx[1] - vx[0]))
  // never wider than its own slot, or a long range draws one bar over the next
  const bw = $derived(Math.min(band * 0.9, Math.max(3, Math.min(28, band * 0.62))))
  const barCenter = (i: number) => (tm ? (x(tm.starts[i]) + x(tm.ends[i])) / 2 : x(i + 0.5))
  const barWidth = (i: number) => {
    if (!tm) return bw
    const slot = Math.max(1, x(tm.ends[i]) - x(tm.starts[i]))
    return Math.min(slot * 0.9, Math.max(2, Math.min(28, slot * 0.68)))
  }
  const GAP = 2

  const stacks = $derived(
    values.slice(0, n).map((v) => {
      let acc = 0
      return activeSeries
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
  const wide = $derived(tm ? 0 : Math.max(0, ...dates.slice(visStart, visEnd + 1).map((d) => labelWidth(xLabel(d)))))
  const every = $derived(labelEvery(visibleCount, iw, wide, labelStep))
  // a label under the last bars stays inside the chart
  const labelX = (cx: number, text: string) => Math.max(labelWidth(text) / 2, Math.min(cx, iw + m.right - labelWidth(text) / 2))
  // the last visible bar gets a label too, unless it would touch the regular one before it
  const lastLabel = $derived.by(() => {
    if (tm) return -1
    const last = visEnd
    if (labelStep !== 0 || last <= visStart || (last - visStart) % every === 0) return -1
    const prev = last - ((last - visStart) % every)
    const at = (i: number) => labelX(barCenter(i), xLabel(dates[i]))
    return at(last) - at(prev) >= (labelWidth(xLabel(dates[last])) + labelWidth(xLabel(dates[prev]))) / 2 + 8 ? last : -1
  })
  const timeTicks = $derived.by((): { key: number; px: number; label: string; anchor: 'start' | 'middle' | 'end' }[] => {
    if (!tm) return []
    const [d0, d1] = plotDomain
    // daily bars center their date label directly under each bar rather than on the left bar edge
    if (tm.resolution === 'day' && visEnd >= visStart) {
      const count = visEnd - visStart + 1
      const w = Math.max(0, ...Array.from({ length: count }, (_, k) => labelWidth(fmtDate(tm.starts[visStart + k], 'short'))))
      const step = labelEvery(count, iw, w, labelStep)
      const out: { key: number; px: number; label: string; anchor: 'start' | 'middle' | 'end' }[] = []
      let lastRight = -Infinity
      for (let i = visStart; i <= visEnd; i++) {
        if ((i - visStart) % step !== 0 && i !== visEnd) continue
        const label = fmtDate(tm.starts[i], 'short')
        const px = labelX(barCenter(i), label)
        const half = labelWidth(label) / 2
        if (px - half < lastRight + 8) continue
        lastRight = px + half
        out.push({ key: tm.starts[i], px, label, anchor: 'middle' })
      }
      return out
    }
    const span = Math.max(1, d1 - d0)
    const multiDay = !sameLocalDay(d0, Math.max(d0, d1 - 1))
    const raw = scaleTime().domain([new Date(d0), new Date(d1)]).range([0, iw]).ticks(8)
    const out: { key: number; px: number; label: string; anchor: 'start' | 'middle' | 'end' }[] = []
    let lastRight = -Infinity
    for (const dt of raw) {
      const ms = dt.getTime()
      if (ms < d0 - 1 || ms > d1 + 1) continue
      const px = x(ms)
      const label = formatTimeTick(ms, span, multiDay)
      const w = labelWidth(label)
      const anchor: 'start' | 'middle' | 'end' = px < 24 ? 'start' : px > iw - 24 ? 'end' : 'middle'
      const left = anchor === 'start' ? px : anchor === 'end' ? px - w : px - w / 2
      if (left < lastRight + 10) continue
      lastRight = left + w
      out.push({ key: ms, px, label, anchor })
    }
    return out
  })

  function anchorRatio(): number {
    const selIdx = !tm && selected ? dates.indexOf(selected) : -1
    const focus = hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin !== null ? activePin : selIdx >= visStart && selIdx <= visEnd ? selIdx : null
    if (focus !== null) return Math.max(0, Math.min(1, (barPos(focus) - vx[0]) / Math.max(1e-9, vx[1] - vx[0])))
    return dataMidpointRatio(nonZeroPositions, vx)
  }
  const zoomInFactor = $derived(tm ? 0.5 : 0.65)
  const zoomOutFactor = $derived(tm ? 2 : 1 / 0.65)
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
    if (!onselect && Date.now() - preClickAt < 500) {
      pinned = preClickPin
      preClickAt = 0
    }
  }
  function keepVisible(idx: number) {
    if (!zoomed) return
    if (tm) {
      const c = barPos(idx)
      if (c < vx[0]) tm.onview(panRange(vx, fullX, c - vx[0]), false)
      else if (c > vx[1]) tm.onview(panRange(vx, fullX, c - vx[1]), false)
      return
    }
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
    if (tm) {
      const target = x.invert(px)
      let best = visStart
      let bestDist = Infinity
      for (let i = visStart; i <= visEnd; i++) {
        if (target >= tm.starts[i] && target < tm.ends[i]) return i
        const d = Math.abs(barPos(i) - target)
        if (d < bestDist) {
          bestDist = d
          best = i
        }
      }
      return best
    }
    const idx = Math.floor(x.invert(px))
    return Math.max(visStart, Math.min(visEnd, idx))
  }
  const brushRange = (x0: number, x1: number) => {
    const [d0, d1] = plotDomain
    let a = Math.max(d0, Math.min(d1, x.invert(Math.min(x0, x1))))
    let b = Math.max(d0, Math.min(d1, x.invert(Math.max(x0, x1))))
    if (tm) {
      // Clamp into fullX before clampRange so brushing across today's unzoomed full-day bar never slides into yesterday
      a = Math.max(fullX[0], Math.min(fullX[1], a))
      b = Math.max(fullX[0], Math.min(fullX[1], b))
      return clampRange([a, b], fullX, minSpan)
    }
    return brushDiscrete(a, b, vx, minSpan, 'slots')
  }
  const brushPreview = $derived.by(() => {
    if (drag?.kind !== 'brush' || !drag.moved || (!tm && !n)) return null
    const r = brushRange(drag.x0, drag.x1)
    const left = Math.min(drag.x0, drag.x1)
    const right = Math.max(drag.x0, drag.x1)
    const label = tm
      ? formatTimeRange(r[0], r[1])
      : `${xLabel(dates[Math.max(0, Math.min(n - 1, r[0]))])} – ${xLabel(dates[Math.max(0, Math.min(n - 1, r[1] - 1))])}`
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
        if (tm) tm.onview(panRange(drag.range, fullX, (-dx / iw) * span), false)
        else zoomView = panDiscrete(drag.range, fullX, (-dx / iw) * span)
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
    const idx = barAtX(localX(e))
    if (idx === null) return
    if (onselect && dates[idx]) onselect(dates[idx])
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
      const factor = wheelZoomFactor(e)
      if (tm) {
        const anchor = Math.max(0, Math.min(1, (x.invert(localX(e)) - vx[0]) / Math.max(1e-9, vx[1] - vx[0])))
        const next = zoomRange(vx, fullX, factor, anchor, minSpan)
        tm.onview(isZoomed(next, fullX) ? next : null, false)
      } else {
        doZoom(factor, localX(e) / iw)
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

  function sortedSeries(i: number): Series[] {
    return activeSeries
      .map((s, idx) => ({ s, idx, v: values[i]?.[s.key] ?? 0 }))
      .sort((a, b) => (b.v !== a.v ? b.v - a.v : a.idx - b.idx))
      .map((entry) => entry.s)
  }
  const tipTitle = (i: number) => (tm ? formatBucketTip(tm.starts[i], tm.ends[i], tm.resolution) : tipLabel(dates[i]))
  const spoken = (i: number) =>
    [tipTitle(i), ...sortedSeries(i).map((s) => `${s.label} ${format(values[i]?.[s.key] ?? 0)}`), ...(activeSeries.length > 1 ? [`${t('metric.total')} ${format(totals[i])}`] : [])].join(', ')
  // the arrow keys move along the columns, Enter/Space picks one, and +/-/0 zoom
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && (hover !== null || pinned !== null)) {
      hover = null
      pinned = null
      return
    }
    if ((e.key === 'Enter' || e.key === ' ') && hi !== null) {
      e.preventDefault()
      if (onselect && dates[hi]) onselect(dates[hi])
      else pinned = pinned === hi ? null : hi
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
  function start() {
    if (hover !== null || !n) return
    const at = !tm && selected ? dates.indexOf(selected) : -1
    if (at >= visStart && at <= visEnd) {
      hover = at
    } else if (visEnd >= visStart) {
      hover = visEnd
    }
  }

  const clampTipX = (px: number, pad: number) => (width < pad * 2 ? width / 2 : Math.min(Math.max(px, pad), width - pad))
  const navStartLabel = $derived(
    tm ? formatTimeTick(fullX[0], fullX[1] - fullX[0], !sameLocalDay(fullX[0], Math.max(fullX[0], fullX[1] - 1))) : n ? xLabel(dates[0]) : '',
  )
  const navEndLabel = $derived(
    tm ? formatTimeTick(Math.max(fullX[0], fullX[1] - 1), fullX[1] - fullX[0], !sameLocalDay(fullX[0], Math.max(fullX[0], fullX[1] - 1))) : n ? xLabel(dates[n - 1]) : '',
  )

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

  function exportOpts() {
    return {
      title: exportTitle || ariaLabel,
      subtitle: rangeText,
      legend: activeSeries.map((s) => ({ label: s.label, color: s.color })),
    }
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
        {#each stacks as segs, i (tm ? tm.starts[i] : dates[i])}
          {#if i >= visStart && i <= visEnd}
            {@const cx = barCenter(i)}
            {@const w = barWidth(i)}
            <g class="col" class:dim={hi !== null && hi !== i} class:sel={(!tm || tm.resolution === 'day') && selected === dates[i] || activePin === i}>
              {#each segs as seg, si (seg.key)}
                {@const top = y(seg.y1) + (si < segs.length - 1 ? GAP / 2 : 0)}
                {@const bottom = y(seg.y0) - (si > 0 ? GAP / 2 : 0)}
                {@const d = barPath(cx - w / 2, top, bottom, w, si === segs.length - 1)}
                {#if d}<path {d} fill={seg.color} />{/if}
              {/each}
            </g>
          {/if}
        {/each}
        {#if brushPreview}
          <rect data-export-ignore="true" class="brush" x={brushPreview.left} y="0" width={brushPreview.width} height={ih} />
        {/if}
      </g>
      {#each stacks as _, i (tm ? tm.starts[i] : dates[i])}
        {#if i >= visStart && i <= visEnd}
          {@const cx = barCenter(i)}
          {#if onselect}
            {@const sx0 = tm ? Math.max(0, x(tm.starts[i])) : Math.max(0, x(i))}
            {@const sx1 = tm ? Math.min(iw, x(tm.ends[i])) : Math.min(iw, x(i + 1))}
            <!-- semantic option node for keyboard listbox navigation; pointer events live on the persistent overlay -->
            <rect
              data-export-ignore="true"
              class="opt-a11y"
              x={sx0}
              y="0"
              width={Math.max(0, sx1 - sx0)}
              height={ih}
              id="{uid}-{i}"
              role="option"
              aria-selected={selected === dates[i]}
              aria-label={spoken(i)}
            />
          {/if}
          {#if !tm && ((i - visStart) % every === 0 || i === lastLabel)}
            <text class="axis" x={labelX(cx, xLabel(dates[i]))} y={ih + 18} text-anchor="middle">{xLabel(dates[i])}</text>
          {/if}
        {/if}
      {/each}
      {#if tm}
        {#each timeTicks as tk (tk.key)}
          <text class="axis" x={tk.px} y={ih + 18} text-anchor={tk.anchor}>{tk.label}</text>
        {/each}
      {/if}
      <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
      <rect
        bind:this={hitRect}
        data-export-ignore="true"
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
      <svg bind:this={svgEl} {width} {height} role="listbox" tabindex="0" aria-label={ariaLabel} aria-activedescendant={hi !== null ? `${uid}-${hi}` : undefined} onkeydown={key} onfocus={start} onblur={() => (hover = null)}>
        {@render plot()}
      </svg>
    {:else}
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
          <span>{tipTitle(hi)}</span>
          {#if activePin === hi}<i class="pin-dot" title={t('chart.zoom.pinned')}></i>{/if}
        </div>
        {#each sortedSeries(hi) as s (s.key)}
          <div class="tip-row"><i style="background:{s.color}"></i><span>{s.label}</span><b class="num">{format(values[hi]?.[s.key] ?? 0)}</b></div>
        {/each}
        {#if activeSeries.length > 1}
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
      discrete={!tm}
      kind="bars"
      series={miniTotals}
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
    flex: none;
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
