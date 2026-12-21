<script lang="ts">
  import { scaleLinear } from 'd3-scale'
  import { api, type SessionRow, type SessionTimeline, type TimelineRequest } from '../lib/api'
  import { app } from '../lib/store.svelte'
  import { agentLabel, fmtClock, fmtCompact, fmtDuration, fmtInt, fmtMoney, fmtPct, t } from '../lib/i18n.svelte'
  import { clampDiscrete, computeYDomain, computeYTicks, isZoomed, panDiscrete, wheelZoomFactor, zoomDiscrete, type Range, type ScaleMode } from '../lib/chartZoom'
  import ChartControls from './charts/ChartControls.svelte'
  import ChartNavigator from './charts/ChartNavigator.svelte'

  let { session }: { session: SessionRow } = $props()

  let data = $state<SessionTimeline | null>(null)
  let failed = $state('')
  $effect(() => {
    let live = true
    // the same filter as the session list, so the chart shows the requests the row counts
    api.sessionTimeline(session.tool, session.session_id, session.started_ms, session.ended_ms, $state.snapshot(app.filter)).then(
      (v) => {
        if (!live) return
        data = v
        failed = ''
      },
      (e) => live && (failed = String(e)),
    )
    return () => (live = false)
  })

  /** A pause this long lets Claude's cache lapse. */
  const PAUSE_MS = 5 * 60_000
  /** Room for the y labels, the notes above the columns, the columns, the time labels and the tool strip. */
  const L = 44
  const TOP = 34
  const PLOT = 192
  const BASE = TOP + PLOT
  const H = BASE + 58
  const NOTE_GAP = 150

  const uid = `tl-${Math.random().toString(36).slice(2, 9)}`
  let width = $state(0)
  let hover = $state<number | null>(null)
  let pinned = $state<number | null>(null)
  let tipH = $state(0)
  let scaleMode = $state<ScaleMode>('zero')
  let zoomView = $state<Range | null>(null)
  let drag = $state<
    | { kind: 'brush'; x0: number; x1: number; clientX0: number; moved: boolean }
    | { kind: 'pan'; startX: number; clientX0: number; range: Range; moved: boolean }
    | null
  >(null)

  const reqs = $derived(data?.requests ?? [])
  const calls = $derived(data?.calls ?? [])
  const n = $derived(reqs.length)

  const fullX = $derived<Range>([0, Math.max(1, n)])
  const minSpan = $derived(Math.min(4, fullX[1]))
  const canZoom = $derived(n > 4)

  let lastTimelineKey = ''
  let wheelAccum = 0
  let wheelTs = 0
  let suppressClick = false
  let preClickPin: number | null = null
  let preClickAt = 0
  $effect(() => {
    const k = `${session.tool}:${session.session_id}`
    if (k !== lastTimelineKey) {
      lastTimelineKey = k
      zoomView = null
      pinned = null
      drag = null
      wheelAccum = 0
    }
  })

  const vx = $derived<Range>(zoomView ? clampDiscrete(zoomView, fullX, minSpan) : fullX)
  const zoomed = $derived(isZoomed(vx, fullX))
  const canZoomIn = $derived(canZoom && vx[1] - vx[0] > minSpan)
  const visStart = $derived(Math.max(0, Math.round(vx[0])))
  const visEnd = $derived(Math.min(n - 1, Math.round(vx[1]) - 1))
  const vReqs = $derived(visEnd >= visStart ? reqs.slice(visStart, visEnd + 1) : [])
  const vn = $derived(vReqs.length)
  const activePin = $derived(pinned !== null && pinned >= visStart && pinned <= visEnd ? pinned : null)
  const activeIdx = $derived(hover !== null && hover >= visStart && hover <= visEnd ? hover : activePin)
  const vHover = $derived(activeIdx !== null ? activeIdx - visStart : null)
  const rangeText = $derived(
    zoomed && vn > 0 ? `${fmtClock(vReqs[0].ts_ms)} – ${fmtClock(vReqs[vn - 1].ts_ms)} (#${visStart + 1}–${visEnd + 1} / ${n})` : '',
  )

  const yDomain = $derived(
    computeYDomain(
      vReqs.map((r) => r.context),
      { mode: scaleMode, minBound: 0 },
    ),
  )
  const yScale = $derived(scaleLinear().domain(yDomain).range([BASE, TOP]))
  const barTop = (v: number) => Math.max(TOP, Math.min(BASE - 1, Math.round(yScale(v))))
  /** A subagent may have no name, but always has its own thread. */
  const sub = (r: TimelineRequest) => !!r.agent || !!r.thread
  const agentOf = (r: TimelineRequest) => r.agent ?? 'subagent'
  // the unnamed one's label already says it is a subagent
  const agentNote = (a: string) => (a === 'subagent' ? agentLabel(a) : t('timeline.ev.agent', { a: agentLabel(a) }))

  const family = getComputedStyle(document.body).fontFamily
  let pen: CanvasRenderingContext2D | null = null
  /** A label's width in the chart's 11 px type. */
  function textW(s: string, weight: number): number {
    pen ??= document.createElement('canvas').getContext('2d')
    if (!pen) return s.length * 6.5
    pen.font = `${weight} 11px ${family}`
    return pen.measureText(s).width
  }

  const geo = $derived.by(() => {
    const pauses = new Set(vReqs.map((r, i) => (i > 0 && r.ts_ms - vReqs[i - 1].ts_ms >= PAUSE_MS ? i : -1)).filter((i) => i > 0))
    const plotW = Math.max(0, width - L)
    const gap = pauses.size ? Math.min(36, (plotW * 0.2) / pauses.size) : 0
    const step = vn ? (plotW - gap * pauses.size) / vn : 0
    const pad = step >= 8 ? 4 : step >= 4 ? 2 : step >= 2 ? 1 : 0
    const bw = Math.max(1, Math.floor(step - pad))
    const xs: number[] = []
    let shift = 0
    for (let i = 0; i < vn; i++) {
      if (pauses.has(i)) shift += gap
      xs.push(Math.round(L + shift + step * i + pad / 2))
    }
    return { pauses: [...pauses], gap, bw, xs }
  })

  /** A column with only its top corners rounded. */
  function column(x: number, top: number, bottom: number): string {
    const w = geo.bw
    const r = Math.max(0, Math.min(2.5, (bottom - top) / 2, w / 2))
    return `M${x} ${bottom}V${top + r}Q${x} ${top} ${x + r} ${top}H${x + w - r}Q${x + w} ${top} ${x + w} ${top + r}V${bottom}Z`
  }

  const bars = $derived(
    vReqs.map((r, i) => {
      const x = geo.xs[i]
      const top = barTop(r.context)
      if (r.rewritten <= 0) return { body: column(x, top, BASE), cap: '', agent: sub(r) }
      if (top >= BASE - 2) return { body: '', cap: column(x, top, BASE), agent: sub(r) }
      const split = Math.min(BASE - 2, Math.max(top + 2, Math.round(yScale(Math.max(yDomain[0], r.context - r.rewritten)))))
      return { body: `M${x} ${BASE}V${split + 1}H${x + geo.bw}V${BASE}Z`, cap: column(x, top, split), agent: sub(r) }
    }),
  )

  const grid = $derived(
    computeYTicks(yScale, fmtCompact, { count: 3 })
      .filter((tk) => tk.value > yDomain[0] + 1e-9 || scaleMode === 'fit')
      .map((tk) => ({ y: Math.round(yScale(tk.value)) + 0.5, label: tk.label })),
  )

  /** A pause's length sits in the time row under its gap, which is too narrow to hold it. */
  const breaks = $derived.by(() => {
    let end = -Infinity
    return geo.pauses.map((i) => {
      const from = geo.xs[i - 1] + geo.bw
      const cx = (from + geo.xs[i]) / 2
      let label = geo.gap >= 30 ? fmtDuration(vReqs[i].ts_ms - vReqs[i - 1].ts_ms) : ''
      const half = label ? textW(label, 400) / 2 : 0
      const x = Math.min(Math.max(cx, L + half), width - half)
      if (label && x - half < end + 8) label = ''
      if (label) end = x + half
      return { x: from + 2, w: Math.max(0, geo.xs[i] - from - 4), cx: x, half, label }
    })
  })

  const ticks = $derived.by(() => {
    if (!vn) return []
    const taken = breaks.filter((b) => b.label).map((b) => [b.cx - b.half - 8, b.cx + b.half + 8])
    const out: { x: number; label: string }[] = []
    for (const i of [...new Set([0, 1, 2, 3, 4, 5].map((k) => Math.round((k * (vn - 1)) / 5)))]) {
      const x = geo.xs[i] + geo.bw / 2
      if (out.length && x - out[out.length - 1].x < 64) continue
      const label = fmtClock(vReqs[i].ts_ms)
      const half = textW(label, 400) / 2
      if (taken.some(([a, b]) => x + half > a && x - half < b)) continue
      out.push({ x, label })
    }
    return out
  })

  const notes = $derived.by(() => {
    const out: { x: number; top: number; text: string; cls: string; anchor: string }[] = []
    vReqs.forEach((r, i) => {
      const text = r.rewritten > 0 ? t('timeline.note.rewrite') : r.compacted ? t('timeline.note.compact') : ''
      if (!text) return
      const x = geo.xs[i] + geo.bw / 2
      if (out.length && x - out[out.length - 1].x < NOTE_GAP) return
      const anchor = x < L + 80 ? 'start' : x > width - 80 ? 'end' : 'middle'
      out.push({ x, top: barTop(r.context), text, cls: r.rewritten > 0 ? 'rewrite' : 'compact', anchor })
    })
    return out
  })

  /** Each subagent run: the requests of its thread, which can interleave with others; without a thread, one agent's requests in a row. */
  function collectRuns(list: TimelineRequest[]) {
    const out: { agent: string; thread: string | null; idx: number[] }[] = []
    const byThread = new Map<string, (typeof out)[number]>()
    list.forEach((r, i) => {
      if (!sub(r)) return
      const known = r.thread ? byThread.get(r.thread) : undefined
      if (known) return known.idx.push(i)
      const last = out[out.length - 1]
      if (!r.thread && last && !last.thread && last.agent === agentOf(r) && last.idx[last.idx.length - 1] === i - 1) return last.idx.push(i)
      const run = { agent: agentOf(r), thread: r.thread, idx: [i] }
      if (r.thread) byThread.set(r.thread, run)
      out.push(run)
    })
    return out
  }
  const runs = $derived(collectRuns(reqs))
  const visRuns = $derived(collectRuns(vReqs))
  /** Runs that overlap share one bracket: subagents working at once interleave their requests. */
  const groups = $derived.by(() => {
    const spans = visRuns
      .map((run) => ({ a: geo.xs[run.idx[0]], b: geo.xs[run.idx[run.idx.length - 1]] + geo.bw, runs: 1, n: run.idx.length }))
      .sort((p, q) => p.a - q.a)
    const out: typeof spans = []
    for (const s of spans) {
      const g = out[out.length - 1]
      if (g && s.a <= g.b + 4) {
        g.b = Math.max(g.b, s.b)
        g.runs++
        g.n += s.n
      } else out.push({ ...s })
    }
    return out
  })

  /** Every label sits above the columns and the labels placed before it, so none overlap; the chart grows upward when they need the room. */
  const layout = $derived.by(() => {
    const w = Math.ceil(width) + 2
    const sky = new Array<number>(w).fill(BASE)
    const cols = (x0: number, x1: number) => [Math.max(0, Math.floor(x0)), Math.min(w - 1, Math.ceil(x1))]
    const floor = (x0: number, x1: number) => {
      const [p, q] = cols(x0, x1)
      let m = BASE
      for (let x = p; x <= q; x++) m = Math.min(m, sky[x])
      return m
    }
    const raise = (x0: number, x1: number, y: number) => {
      const [p, q] = cols(x0, x1)
      for (let x = p; x <= q; x++) sky[x] = Math.min(sky[x], y)
    }
    const CAP = 11
    vReqs.forEach((r, i) => raise(geo.xs[i], geo.xs[i] + geo.bw, barTop(r.context)))
    // a note points at one column, so it goes nearest to it
    const placedNotes = notes.map((note) => {
      const lw = textW(note.text, 500)
      const x0 = note.anchor === 'start' ? note.x : note.anchor === 'end' ? note.x - lw : note.x - lw / 2
      const y = Math.min(note.top - 20, floor(x0 - 3, x0 + lw + 3) - 6)
      raise(x0 - 3, x0 + lw + 3, y - CAP)
      raise(note.x - 1, note.x + 1, y)
      return { ...note, y }
    })
    const placedBrackets = groups.map((g) => {
      const label = g.runs > 1 ? t('timeline.agentRuns', { k: g.runs, n: g.n }) : t('timeline.agentRun', { n: g.n })
      const lw = textW(label, 500)
      const cx = (g.a + g.b) / 2
      const y = floor(g.a, g.b) - 10
      raise(g.a, g.b, y)
      const shown = g.b - g.a >= lw + 8
      const ly = shown ? Math.min(y - 6, floor(cx - lw / 2 - 3, cx + lw / 2 + 3) - 4) : y
      if (shown) raise(cx - lw / 2 - 3, cx + lw / 2 + 3, ly - CAP)
      return { d: `M${g.a} ${y + 5}V${y}H${g.b}V${y + 5}`, x: cx, y: ly, label: shown ? label : '' }
    })
    return { notes: placedNotes, brackets: placedBrackets, lift: Math.max(0, Math.ceil(4 - Math.min(...sky))) }
  })

  /** The request each call belongs to: the last one sent before it. */
  function slotOf(ms: number): number {
    let lo = 0
    let hi = n - 1
    while (lo < hi) {
      const mid = Math.ceil((lo + hi) / 2)
      if (reqs[mid].ts_ms <= ms) lo = mid
      else hi = mid - 1
    }
    return lo
  }
  const strip = $derived(
    calls
      .map((c) => ({ slot: slotOf(c.ts_ms), failed: c.failed === true }))
      .filter((c) => c.slot >= visStart && c.slot <= visEnd)
      .map((c) => ({ x: geo.xs[c.slot - visStart] + geo.bw / 2, failed: c.failed })),
  )
  const failedCalls = $derived(calls.filter((c) => c.failed === true))

  const prompt = $derived(reqs.reduce((a, r) => a + r.cache_read + r.cache_write + fresh(r), 0))
  const sumOf = (f: (r: TimelineRequest) => number) => reqs.reduce((a, r) => a + f(r), 0)
  function fresh(r: TimelineRequest): number {
    return Math.max(0, r.context - r.cache_read - r.cache_write)
  }
  const costOf = (rs: TimelineRequest[]) => (rs.some((r) => r.cost_usd !== null) ? fmtMoney(rs.reduce((a, r) => a + (r.cost_usd ?? 0), 0)) : '—')
  const share = (v: number) => t('timeline.unit.share', { p: fmtPct(prompt ? (v / prompt) * 100 : 0) })

  const totals = $derived.by(() => {
    const agents = reqs.filter(sub)
    const read = sumOf((r) => r.cache_read)
    const write = sumOf((r) => r.cache_write)
    const out = [
      { cls: 'read', label: t('metric.cacheRead'), value: fmtCompact(read), unit: share(read), help: t('timeline.help.read') },
      { cls: 'write', label: t('metric.cacheWrite'), value: fmtCompact(write), unit: share(write), help: t('timeline.help.write') },
      { cls: 'fresh', label: t('timeline.fresh'), value: fmtCompact(sumOf(fresh)), unit: t('timeline.unit.tokens'), help: t('timeline.help.fresh') },
    ]
    out.push(
      agents.length
        ? { cls: 'agent', label: t('timeline.legend.agent'), value: fmtInt(agents.length), unit: t('timeline.unit.requests', { n: agents.length, cost: costOf(agents) }), help: t('timeline.help.agent') }
        : { cls: 'output', label: t('metric.output'), value: fmtCompact(sumOf((r) => r.output)), unit: t('timeline.unit.tokens'), help: t('timeline.help.output') },
    )
    return out
  })

  const events = $derived.by(() => {
    const out: { ms: number; cls: string; title: string; detail: string; value: string }[] = []
    reqs.forEach((r, i) => {
      if (r.rewritten > 0) {
        out.push({
          ms: r.ts_ms,
          cls: 'rewrite',
          title: t('timeline.ev.rewrite'),
          detail: t('timeline.ev.rewrite.detail', { d: fmtDuration(r.pause_ms ?? 0), n: fmtCompact(r.rewritten) }),
          value: r.rewrite_extra_usd === null ? '' : `+${fmtMoney(r.rewrite_extra_usd)}`,
        })
      }
      if (r.compacted) {
        // the request before can be one a filter left out, so the size comes with the mark
        const before = r.compacted_from
        out.push({ ms: r.ts_ms, cls: 'compact', title: t('timeline.ev.compact'), detail: before ? `${fmtCompact(before)} → ${fmtCompact(r.context)}` : '', value: before ? `−${fmtPct((1 - r.context / before) * 100)}` : '' })
      }
    })
    for (const run of runs) {
      const rs = run.idx.map((i) => reqs[i])
      out.push({
        ms: rs[0].ts_ms,
        cls: 'agent',
        title: agentNote(run.agent),
        detail: t('timeline.ev.agent.detail', { n: rs.length, max: fmtCompact(Math.max(...rs.map((r) => r.context))) }),
        value: costOf(rs),
      })
    }
    out.sort((a, b) => a.ms - b.ms)
    if (failedCalls.length) {
      const byName = new Map<string, number>()
      for (const c of failedCalls) byName.set(c.name, (byName.get(c.name) ?? 0) + 1)
      const list = [...byName].sort((a, b) => b[1] - a[1]).map(([name, k]) => `${name} ${k}`).join(', ')
      out.push({ ms: 0, cls: 'failed', title: t('timeline.ev.failed'), detail: t('timeline.ev.failed.detail', { f: fmtInt(failedCalls.length), n: fmtInt(calls.length), list }), value: fmtInt(failedCalls.length) })
    }
    return out
  })
  let allEvents = $state(false)

  const hr = $derived(vHover === null ? null : vReqs[vHover])
  const tip = $derived.by(() => {
    if (vHover === null || !hr) return null
    const cx = geo.xs[vHover] + geo.bw / 2
    const top = barTop(hr.context) + layout.lift
    const above = top - 14 - tipH
    // above the column when it fits, else beside it
    const left = Math.max(0, above >= 0 ? Math.min(cx - 106, width - 212) : cx + 16 + 212 <= width ? cx + 16 : cx - 16 - 212)
    const note = hr.rewritten > 0 ? t('timeline.tip.rewrite', { d: fmtDuration(hr.pause_ms ?? 0) }) : sub(hr) ? agentNote(agentOf(hr)) : hr.compacted ? t('timeline.tip.compact') : ''
    return { left, top: above >= 0 ? above : 4, note, cls: hr.rewritten > 0 ? 'rewrite' : sub(hr) ? 'agent' : '' }
  })

  const plotW = $derived(Math.max(10, width - L))
  function anchorRatio(): number {
    if (vHover !== null && vn > 0) return (vHover + 0.5) / vn
    return 0.5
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
  function hitX(e: PointerEvent | WheelEvent | MouseEvent): number {
    const box = (e.currentTarget as SVGElement).getBoundingClientRect()
    const rel = box.width > 0 ? ((e.clientX - box.left) / box.width) * plotW : e.clientX - box.left
    return Math.max(0, Math.min(plotW, rel))
  }
  function indexAtX(relX: number): number {
    const px = L + relX
    let lo = 0
    let hi = vn - 1
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2)
      if (geo.xs[mid] + geo.bw / 2 < px) lo = mid + 1
      else hi = mid
    }
    return lo > 0 && Math.abs(geo.xs[lo - 1] + geo.bw / 2 - px) < Math.abs(geo.xs[lo] + geo.bw / 2 - px) ? lo - 1 : lo
  }
  const brushPreview = $derived.by(() => {
    if (drag?.kind !== 'brush' || !drag.moved || !vn) return null
    const left = Math.min(drag.x0, drag.x1)
    const right = Math.max(drag.x0, drag.x1)
    const a = visStart + indexAtX(left)
    const b = visStart + indexAtX(right) + 1
    const next = clampDiscrete([a, b], vx, minSpan)
    const r0 = reqs[next[0]]
    const r1 = reqs[Math.min(n - 1, next[1] - 1)]
    return {
      left,
      width: Math.max(0, right - left),
      cx: (left + right) / 2,
      label: r0 && r1 ? `${fmtClock(r0.ts_ms)} – ${fmtClock(r1.ts_ms)} (#${next[0] + 1}–${next[1]})` : '',
    }
  })
  function onDown(e: PointerEvent) {
    if (e.button !== 0) return
    suppressClick = false
    const px = hitX(e)
    ;(e.currentTarget as Element).setPointerCapture?.(e.pointerId)
    const shouldPan = zoomed && (e.shiftKey || !canZoomIn)
    drag = shouldPan ? { kind: 'pan', startX: px, clientX0: e.clientX, range: vx, moved: false } : { kind: 'brush', x0: px, x1: px, clientX0: e.clientX, moved: false }
  }
  function move(e: PointerEvent) {
    const relX = hitX(e)
    if (drag) {
      if (drag.kind === 'brush') {
        if (!canZoomIn) return
        const moved = drag.moved || Math.abs(e.clientX - drag.clientX0) >= 8
        drag = { ...drag, x1: relX, moved }
        if (moved) hover = null
        return
      }
      const dx = relX - drag.startX
      const moved = drag.moved || Math.abs(e.clientX - drag.clientX0) >= 6
      drag = { ...drag, moved }
      if (moved) {
        hover = null
        const span = drag.range[1] - drag.range[0]
        zoomView = panDiscrete(drag.range, fullX, (-dx / plotW) * span)
        return
      }
    }
    if (!vn) return
    const global = visStart + indexAtX(relX)
    if (global !== hover) hover = global
  }
  function onUp(e: PointerEvent) {
    if (!drag) return
    const cur = drag
    drag = null
    const el = e.currentTarget as Element
    if (el.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId)
    if (cur.moved) {
      suppressClick = true
      if (cur.kind === 'brush' && vn > 0 && canZoomIn) {
        const a = visStart + indexAtX(Math.min(cur.x0, cur.x1))
        const b = visStart + indexAtX(Math.max(cur.x0, cur.x1)) + 1
        if (b - a > 0) {
          const next = clampDiscrete([a, b], vx, minSpan)
          zoomView = isZoomed(next, fullX) ? next : null
        }
      }
    }
  }
  function onClick(e: MouseEvent) {
    if (suppressClick) {
      suppressClick = false
      return
    }
    if (e.detail >= 2 || vn <= 0) return
    preClickPin = pinned
    preClickAt = Date.now()
    const idx = visStart + indexAtX(hitX(e))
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
      doZoom(wheelZoomFactor(e), hitX(e) / plotW)
    } else if (zoomed && Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      e.preventDefault()
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 240 : 1
      const span = vx[1] - vx[0]
      const raw = ((e.deltaX * unit) / plotW) * span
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

  // the arrow keys move through the requests, Enter/Space pins one, and +/-/0 zoom
  const STEPS: Record<string, number> = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 10, PageDown: -10 }
  function key(e: KeyboardEvent) {
    if (!n) return
    if ((e.key === 'Enter' || e.key === ' ') && activeIdx !== null) {
      e.preventDefault()
      pinned = pinned === activeIdx ? null : activeIdx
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
    const at = activeIdx ?? Math.min(n - 1, Math.max(0, visEnd))
    let i: number
    if (e.key in STEPS) i = Math.min(n - 1, Math.max(0, at + STEPS[e.key]))
    else if (e.key === 'Home') i = 0
    else if (e.key === 'End') i = n - 1
    else {
      if (e.key === 'Escape') {
        hover = null
        pinned = null
      }
      return
    }
    e.preventDefault()
    hover = i
    keepVisible(i)
  }
  const spoken = $derived.by(() => {
    const r = reqs[activeIdx ?? n - 1]
    if (!r) return ''
    const note = r.rewritten > 0 ? t('timeline.note.rewrite') : r.compacted ? t('timeline.note.compact') : sub(r) ? agentNote(agentOf(r)) : ''
    return [fmtClock(r.ts_ms), `${t('timeline.context')} ${fmtCompact(r.context)}`, `${t('metric.cost')} ${r.cost_usd === null ? '—' : fmtMoney(r.cost_usd)}`, note].filter(Boolean).join(', ')
  })

  const maxContext = $derived(Math.max(0, ...reqs.map((r) => r.context)))
  const hit = $derived(prompt ? (sumOf((r) => r.cache_read) / prompt) * 100 : 0)
</script>

<div class="timeline">
  <div class="head">
    <h3>{t('timeline.title')}</h3>
    {#if n}
      <span class="key"><i class="read"></i>{t('timeline.legend.context')}</span>
      {#if reqs.some((r) => r.rewritten > 0)}<span class="key"><i class="write"></i>{t('timeline.legend.rewrite')}</span>{/if}
      {#if runs.length}<span class="key"><i class="agent"></i>{t('timeline.legend.agent')}</span>{/if}
      <span class="stats">
        <span>{t('timeline.stat.max')} <b>{fmtCompact(maxContext)}</b></span>
        <span>{t('timeline.stat.hit')} <b>{fmtPct(hit, 1)}</b></span>
      </span>
      <ChartControls
        {scaleMode}
        onscale={(next) => (scaleMode = next)}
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
  {#if failed}
    <p class="muted small" role="alert">{t('common.error', { e: failed })}</p>
  {:else if !data}
    <p class="muted small">{t('common.loading')}</p>
  {:else if !n}
    <p class="muted small">{t('timeline.empty')}</p>
  {:else}
    <!-- a slider's content is not read out, so the chart's summary describes the slider -->
    <span class="sr-only" id="{uid}-sum">{t('timeline.aria', { n: fmtInt(n), max: fmtCompact(maxContext) })}</span>
    <div class="chart" bind:clientWidth={width}>
      {#if width}
        <div class="plot">
          <svg
            {width}
            height={(calls.length ? H : BASE + 26) + layout.lift}
            role="slider"
            tabindex="0"
            aria-label={t('timeline.requests')}
            aria-describedby="{uid}-sum"
            aria-valuemin={1}
            aria-valuemax={n}
            aria-valuenow={(activeIdx ?? n - 1) + 1}
            aria-valuetext={spoken}
            onkeydown={key}
            onfocus={() => hover === null && (hover = Math.min(n - 1, Math.max(0, visEnd)))}
            onblur={() => (hover = null)}
          >
            <g transform="translate(0 {layout.lift})">
            {#each grid as g, k (k)}
              <line class="grid" x1={L} x2={width} y1={g.y} y2={g.y} />
              <text class="axis" x="0" y={g.y + 3.5}>{g.label}</text>
            {/each}
            {#each layout.brackets as b, i (i)}
              <path class="bracket" d={b.d} />
              {#if b.label}<text class="bracket-label" x={b.x} y={b.y} text-anchor="middle">{b.label}</text>{/if}
            {/each}
            {#each bars as b, i (i)}
              <g class:dim={vHover !== null && vHover !== i} class:pinned={activePin === visStart + i}>
                {#if b.body}<path class={b.agent ? 'agent' : 'read'} d={b.body} />{/if}
                {#if b.cap}<path class="write" d={b.cap} />{/if}
              </g>
            {/each}
            {#if brushPreview}
              <rect class="brush" x={L + brushPreview.left} y={TOP} width={brushPreview.width} height={PLOT} />
            {/if}
            {#each layout.notes as note (note.x)}
              <line class="note-line {note.cls}" x1={note.x} x2={note.x} y1={note.y + 6} y2={note.top - 4} />
              <text class="note {note.cls}" x={note.x} y={note.y} text-anchor={note.anchor}>{note.text}</text>
            {/each}
            <line class="baseline" x1={L} x2={width} y1={BASE + 0.5} y2={BASE + 0.5} />
            {#each breaks as b, k (k)}
              <rect class="break" x={b.x} y={BASE - 1} width={b.w} height="3" />
              {#if b.label}<text class="axis" x={b.cx} y={BASE + 20} text-anchor="middle">{b.label}</text>{/if}
            {/each}
            {#each ticks as tk (tk.x)}
              <text class="axis" x={tk.x} y={BASE + 20} text-anchor="middle">{tk.label}</text>
            {/each}
            {#if calls.length}
              <text class="axis" x="0" y={BASE + 47}>{t('timeline.tools')}</text>
              {#each strip as c, i (i)}
                <rect class="call" class:failed={c.failed} x={c.x - (c.failed ? 1.5 : 1)} y={BASE + (c.failed ? 36 : 39)} width={c.failed ? 3 : 2} height={c.failed ? 14 : 8} rx="1" />
              {/each}
            {/if}
            <rect
              class="hit"
              class:can-zoom={canZoomIn}
              class:can-pan={canZoom && zoomed && !canZoomIn}
              class:panning={drag?.kind === 'pan' && drag.moved}
              x={L}
              y="0"
              width={Math.max(0, width - L)}
              height={BASE}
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
          {#if brushPreview && brushPreview.label}
            <div class="brush-tip" style:left="{width < 160 ? width / 2 : Math.min(Math.max(L + brushPreview.cx, 80), width - 80)}px">{brushPreview.label}</div>
          {/if}
          {#if tip && hr && !brushPreview}
            <div class="tip" class:pinned={activePin !== null && activeIdx === activePin} style:left="{tip.left}px" style:top="{tip.top}px" bind:clientHeight={tipH}>
              <div class="tip-head">
                <span>{fmtClock(hr.ts_ms)}</span>
                <span class="tip-meta">
                  {sub(hr) ? t('timeline.tip.agent') : t('timeline.tip.main')}
                  {#if activePin !== null && activeIdx === activePin}<i class="pin-dot" title={t('chart.zoom.pinned')}></i>{/if}
                </span>
              </div>
              <div class="tip-context"><span>{t('timeline.context')}</span><b>{fmtCompact(hr.context)}</b></div>
              <div class="tip-row"><i class="read"></i><span>{t('metric.cacheRead')}</span><b>{fmtCompact(hr.cache_read)}</b></div>
              <div class="tip-row"><i class="write"></i><span>{t('metric.cacheWrite')}</span><b>{fmtCompact(hr.cache_write)}</b></div>
              <div class="tip-row"><i class="fresh"></i><span>{t('timeline.fresh')}</span><b>{fmtCompact(fresh(hr))}</b></div>
              <div class="tip-cost"><span>{t('metric.cost')}</span><b>{hr.cost_usd === null ? '—' : fmtMoney(hr.cost_usd)}</b></div>
              {#if tip.note}<div class="tip-note {tip.cls}">{tip.note}</div>{/if}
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
            series={reqs.map((r) => r.context)}
            leftInset={L}
            startLabel={fmtClock(reqs[0].ts_ms)}
            endLabel={fmtClock(reqs[n - 1].ts_ms)}
            viewLabel={rangeText}
            onchange={(next) => (zoomView = isZoomed(next, fullX) ? next : null)}
            onreset={resetZoom}
          />
        {/if}
      {/if}
    </div>
    {#if data.calls_hidden}<p class="subtle small calls-note">{t('timeline.callsHidden')}</p>{/if}

    <div class="totals">
      {#each totals as s (s.cls)}
        <div class="total">
          <span class="key"><i class={s.cls}></i>{s.label}</span>
          <span class="amount">{s.value} <small>{s.unit}</small></span>
          <span class="help">{s.help}</span>
        </div>
      {/each}
    </div>

    {#if events.length}
      <ul class="events">
        {#each allEvents ? events : events.slice(0, 6) as e, i (i)}
          <li>
            <span class="time">{e.ms ? fmtClock(e.ms) : ''}</span>
            <i class={e.cls}></i>
            <span class="title">{e.title}</span>
            <span class="detail" title={e.detail || undefined}>{e.detail}</span>
            <span class="value {e.cls}">{e.value}</span>
          </li>
        {/each}
      </ul>
      {#if events.length > 6 && !allEvents}
        <button class="btn ghost small" onclick={() => (allEvents = true)}>{t('timeline.more', { n: events.length - 6 })}</button>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .timeline {
    /* the warning and subagent colors, deepened for text on a light surface */
    --warn-text: color-mix(in srgb, var(--warning) 50%, var(--ink));
    --agent-text: color-mix(in srgb, var(--s3) 64%, var(--ink));
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    gap: 16px;
    margin-top: 8px;
    padding-top: 16px;
    box-shadow: inset 0 1px 0 var(--hairline);
    font-variant-numeric: tabular-nums;
  }
  .head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 16px;
  }
  .head :global(.ctrls) {
    margin-left: 0;
  }
  h3 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .key {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    color: var(--ink-2);
  }
  .stats {
    display: inline-flex;
    gap: 20px;
    margin-left: auto;
    font-size: 12px;
    color: var(--ink-3);
    white-space: nowrap;
  }
  .stats b {
    font-weight: 500;
    color: var(--ink);
  }
  i {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  i.read,
  path.read {
    background: var(--s1);
    fill: var(--s1);
  }
  i.write,
  path.write {
    background: var(--warning);
    fill: var(--warning);
  }
  i.fresh,
  i.output {
    background: var(--ink-3);
    opacity: 0.6;
  }
  i.agent,
  path.agent {
    background: var(--s3);
    fill: var(--s3);
  }
  i.compact {
    background: var(--ink-3);
  }
  i.failed {
    background: var(--critical);
  }
  .chart {
    position: relative;
  }
  .plot {
    position: relative;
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
    stroke-dasharray: 2 4;
    shape-rendering: crispEdges;
  }
  .axis {
    fill: var(--ink-3);
    font-size: 11px;
  }
  .baseline {
    stroke: var(--hairline-strong);
    shape-rendering: crispEdges;
  }
  .break {
    fill: var(--surface);
  }
  .dim {
    opacity: 0.32;
  }
  .pinned path {
    stroke: var(--ink);
    stroke-width: 1.4;
  }
  .bracket {
    fill: none;
    stroke: var(--s3);
    stroke-opacity: 0.7;
    shape-rendering: crispEdges;
  }
  .bracket-label {
    fill: var(--agent-text);
    font-size: 11px;
    font-weight: 500;
  }
  .note {
    font-size: 11px;
    font-weight: 500;
  }
  .note.rewrite {
    fill: var(--warn-text);
  }
  .note.compact {
    fill: var(--ink-2);
  }
  .note-line {
    shape-rendering: crispEdges;
  }
  .note-line.rewrite {
    stroke: var(--warning);
  }
  .note-line.compact {
    stroke: var(--ink-3);
  }
  .call {
    fill: var(--ink-3);
    opacity: 0.55;
  }
  .call.failed {
    fill: var(--critical);
    opacity: 1;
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
  .tip {
    position: absolute;
    width: 212px;
    box-sizing: border-box;
    padding: 10px 12px 11px;
    border-radius: 10px;
    background: var(--surface-2);
    box-shadow: 0 0 0 1px var(--hairline), var(--shadow-pop);
    font-size: 12px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    pointer-events: none;
    z-index: 5;
  }
  .tip.pinned {
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--accent) 55%, var(--hairline)), var(--shadow-pop);
  }
  .tip-meta {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .pin-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
    flex: none;
  }
  .tip-head,
  .tip-context,
  .tip-row,
  .tip-cost {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .tip-head {
    justify-content: space-between;
    color: var(--ink-3);
  }
  .tip-context {
    justify-content: space-between;
    color: var(--ink-2);
    margin-bottom: 2px;
  }
  .tip-context b {
    color: var(--ink);
    font-size: 16px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }
  .tip-row span,
  .tip-cost span {
    color: var(--ink-2);
  }
  .tip-row b,
  .tip-cost b {
    margin-left: auto;
    font-weight: 400;
  }
  .tip-cost {
    padding-top: 6px;
    margin-top: 2px;
    box-shadow: inset 0 1px 0 var(--hairline);
  }
  .tip-note {
    color: var(--ink-2);
  }
  .tip-note.rewrite {
    color: var(--warn-text);
  }
  .tip-note.agent {
    color: var(--agent-text);
  }
  .calls-note {
    margin: 4px 0 0;
  }
  .totals {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 16px 24px;
    padding-top: 16px;
    box-shadow: inset 0 1px 0 var(--hairline);
  }
  @container main (max-width: 900px) {
    .totals {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
  .total {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .amount {
    font-size: 17px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }
  .amount small {
    font-size: 12px;
    font-weight: 400;
    letter-spacing: 0;
    color: var(--ink-3);
  }
  .help {
    font-size: 11.5px;
    line-height: 1.45;
    color: var(--ink-3);
  }
  .events {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .events li {
    display: grid;
    grid-template-columns: 62px 8px minmax(140px, 230px) minmax(0, 1fr) auto;
    align-items: center;
    column-gap: 12px;
    padding: 10px 0;
    box-shadow: inset 0 1px 0 var(--hairline);
    font-size: 13px;
  }
  .events .time {
    color: var(--ink-3);
    white-space: nowrap;
  }
  .events .title {
    font-weight: 500;
  }
  .events .detail {
    color: var(--ink-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .events .value {
    text-align: right;
  }
  .events .value.rewrite {
    color: var(--warn-text);
  }
  .events .value.compact {
    color: var(--ink-2);
  }
  .events .value.failed {
    color: var(--bad-ink);
  }
</style>
