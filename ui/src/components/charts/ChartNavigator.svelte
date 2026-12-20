<script lang="ts">
  import { clampDiscrete, clampRange, panDiscrete, panRange, type Range } from '../../lib/chartZoom'
  import { t } from '../../lib/i18n.svelte'

  let {
    full,
    view,
    minSpan,
    discrete = false,
    series = [],
    kind = 'bars',
    startLabel = '',
    endLabel = '',
    viewLabel = '',
    leftInset = 0,
    rightInset = 0,
    onchange,
    onreset,
  }: {
    full: Range
    view: Range
    minSpan: number
    discrete?: boolean
    /** Optional full-range values for the miniature overview silhouette. */
    series?: number[]
    kind?: 'line' | 'bars'
    startLabel?: string
    endLabel?: string
    viewLabel?: string
    leftInset?: number
    rightInset?: number
    onchange: (next: Range) => void
    onreset?: () => void
  } = $props()

  let trackEl: HTMLDivElement | undefined = $state()
  let trackWidth = $state(0)
  let drag = $state<
    | { mode: 'move' | 'left' | 'right'; startX: number; startView: Range; width: number }
    | null
  >(null)

  const fullSpan = $derived(Math.max(1e-9, full[1] - full[0]))
  const leftPct = $derived(Math.max(0, Math.min(100, ((view[0] - full[0]) / fullSpan) * 100)))
  const rightPct = $derived(Math.max(leftPct, Math.min(100, ((view[1] - full[0]) / fullSpan) * 100)))
  // keep at least 24px (12px grab zone between the two 6px inner handles) and stay inside 0..100%
  const minWinPct = $derived(trackWidth > 0 ? Math.min(25, (24 / trackWidth) * 100) : 6)
  const winWidthPct = $derived(Math.min(100, Math.max(minWinPct, rightPct - leftPct)))
  const winLeftPct = $derived(Math.max(0, Math.min(100 - winWidthPct, leftPct)))
  const winRightPct = $derived(Math.min(100, winLeftPct + winWidthPct))

  const spark = $derived.by(() => {
    const finite = series.filter(Number.isFinite)
    if (!finite.length) return { line: '', area: '', bars: [] as { x: number; w: number; h: number }[] }
    const max = Math.max(...finite)
    const min = kind === 'line' ? Math.min(...finite) : 0
    const span = max - min || 1
    if (kind === 'line') {
      const n = series.length
      const segs: string[] = []
      const areas: string[] = []
      let run: [number, number][] = []
      const flush = () => {
        if (!run.length) return
        if (run.length === 1) {
          const [px, py] = run[0]
          segs.push(`M${Math.max(0, px - 1.5)},${py}L${Math.min(100, px + 1.5)},${py}`)
        } else {
          segs.push('M' + run.map(([px, py]) => `${px.toFixed(2)},${py.toFixed(2)}`).join('L'))
          areas.push(`M${run[0][0].toFixed(2)},20L` + run.map(([px, py]) => `${px.toFixed(2)},${py.toFixed(2)}`).join('L') + `L${run[run.length - 1][0].toFixed(2)},20Z`)
        }
        run = []
      }
      for (let i = 0; i < n; i++) {
        const v = series[i]
        if (!Number.isFinite(v)) {
          flush()
          continue
        }
        const px = n > 1 ? (i / (n - 1)) * 100 : 50
        const norm = (v - min) / span
        const py = 18 - norm * 14
        run.push([px, py])
      }
      flush()
      return { line: segs.join(' '), area: areas.join(' '), bars: [] as { x: number; w: number; h: number }[] }
    }
    const n = series.length
    const step = 100 / Math.max(1, n)
    const bw = Math.max(0.4, step * 0.72)
    const bars = series.map((v, i) => {
      const norm = Number.isFinite(v) && v > 0 ? Math.max(0.08, v / Math.max(1e-9, max)) : 0
      return { x: i * step + (step - bw) / 2, w: bw, h: norm * 16 }
    })
    return { line: '', area: '', bars }
  })

  function emit(next: Range) {
    onchange(discrete ? clampDiscrete(next, full, minSpan) : clampRange(next, full, minSpan))
  }

  function startDrag(mode: 'move' | 'left' | 'right', e: PointerEvent) {
    if (e.button !== 0 || !trackEl) return
    e.stopPropagation()
    const rect = trackEl.getBoundingClientRect()
    ;(e.currentTarget as Element).setPointerCapture?.(e.pointerId)
    drag = { mode, startX: e.clientX, startView: [view[0], view[1]], width: Math.max(1, rect.width) }
  }

  function onTrackDown(e: PointerEvent) {
    if (e.button !== 0 || !trackEl) return
    const rect = trackEl.getBoundingClientRect()
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)))
    const center = full[0] + ratio * fullSpan
    const span = view[1] - view[0]
    const next = discrete ? clampDiscrete([center - span / 2, center + span / 2], full, minSpan) : clampRange([center - span / 2, center + span / 2], full, minSpan)
    onchange(next)
    ;(e.currentTarget as Element).setPointerCapture?.(e.pointerId)
    drag = { mode: 'move', startX: e.clientX, startView: next, width: Math.max(1, rect.width) }
  }

  function onMove(e: PointerEvent) {
    if (!drag) return
    e.stopPropagation()
    const delta = ((e.clientX - drag.startX) / drag.width) * fullSpan
    const [s0, s1] = drag.startView
    if (drag.mode === 'move') {
      onchange(discrete ? panDiscrete(drag.startView, full, delta) : panRange(drag.startView, full, delta))
    } else if (drag.mode === 'left') {
      const nextLo = Math.max(full[0], Math.min(s1 - minSpan, s0 + delta))
      emit([nextLo, s1])
    } else {
      const nextHi = Math.min(full[1], Math.max(s0 + minSpan, s1 + delta))
      emit([s0, nextHi])
    }
  }

  function onEnd(e: PointerEvent) {
    if (!drag) return
    e.stopPropagation()
    drag = null
    const el = e.currentTarget as Element
    if (el.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId)
  }

  function onKey(e: KeyboardEvent) {
    const step = discrete ? 1 : (view[1] - view[0]) * 0.15
    if (e.key === 'ArrowLeft') {
      e.preventDefault()
      e.stopPropagation()
      onchange(discrete ? panDiscrete(view, full, -step) : panRange(view, full, -step))
    } else if (e.key === 'ArrowRight') {
      e.preventDefault()
      e.stopPropagation()
      onchange(discrete ? panDiscrete(view, full, step) : panRange(view, full, step))
    } else if (e.key === 'Home') {
      e.preventDefault()
      e.stopPropagation()
      onchange(discrete ? panDiscrete(view, full, full[0] - view[0]) : panRange(view, full, full[0] - view[0]))
    } else if (e.key === 'End') {
      e.preventDefault()
      e.stopPropagation()
      onchange(discrete ? panDiscrete(view, full, full[1] - view[1]) : panRange(view, full, full[1] - view[1]))
    } else if (e.key === '0' || e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      onreset?.()
    }
  }
</script>

<div class="nav" style:padding-left="{leftInset}px" style:padding-right="{rightInset}px">
  <div
    bind:this={trackEl}
    bind:clientWidth={trackWidth}
    class="track"
    role="presentation"
    onpointerdown={onTrackDown}
    onpointermove={onMove}
    onpointerup={onEnd}
    onpointercancel={onEnd}
    ondblclick={() => onreset?.()}
  >
    {#if spark.line || spark.bars.length}
      <svg class="mini" viewBox="0 0 100 20" preserveAspectRatio="none" aria-hidden="true">
        {#if kind === 'line'}
          {#if spark.area}<path class="marea" d={spark.area} />{/if}
          {#if spark.line}<path class="mline" d={spark.line} />{/if}
        {:else}
          {#each spark.bars as b, i (i)}
            {#if b.h > 0}<rect class="mbar" x={b.x} y={20 - b.h} width={b.w} height={b.h} rx="0.4" />{/if}
          {/each}
        {/if}
      </svg>
    {/if}
    <div class="shade" style:left="0%" style:width="{winLeftPct}%"></div>
    <div class="shade" style:left="{winRightPct}%" style:width="{Math.max(0, 100 - winRightPct)}%"></div>
    <div
      class="window"
      class:dragging={drag?.mode === 'move'}
      style:left="{winLeftPct}%"
      style:width="{winWidthPct}%"
      role="slider"
      tabindex="0"
      aria-label={t('chart.zoom.nav')}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(leftPct)}
      aria-valuetext={viewLabel || undefined}
      onpointerdown={(e) => startDrag('move', e)}
      onpointermove={onMove}
      onpointerup={onEnd}
      onpointercancel={onEnd}
      onkeydown={onKey}
    >
      <span
        class="handle left"
        role="presentation"
        title={t('chart.zoom.resizeStart')}
        onpointerdown={(e) => startDrag('left', e)}
        onpointermove={onMove}
        onpointerup={onEnd}
        onpointercancel={onEnd}
      ></span>
      <span
        class="handle right"
        role="presentation"
        title={t('chart.zoom.resizeEnd')}
        onpointerdown={(e) => startDrag('right', e)}
        onpointermove={onMove}
        onpointerup={onEnd}
        onpointercancel={onEnd}
      ></span>
    </div>
  </div>
  {#if startLabel || viewLabel || endLabel}
    <div class="caps">
      <span class="edge">{startLabel}</span>
      {#if viewLabel}<span class="mid">{viewLabel}</span>{/if}
      <span class="edge">{endLabel}</span>
    </div>
  {/if}
</div>

<style>
  .nav {
    margin-top: 6px;
    user-select: none;
  }
  .track {
    position: relative;
    height: 22px;
    border-radius: 6px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    overflow: hidden;
    cursor: pointer;
    touch-action: none;
  }
  .mini {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }
  .marea {
    fill: var(--ink-3);
    opacity: 0.14;
  }
  .mline {
    fill: none;
    stroke: var(--ink-3);
    stroke-width: 1.4;
    vector-effect: non-scaling-stroke;
    opacity: 0.55;
  }
  .mbar {
    fill: var(--ink-3);
    opacity: 0.35;
  }
  .shade {
    position: absolute;
    top: 0;
    bottom: 0;
    background: color-mix(in srgb, var(--ink) 8%, transparent);
    pointer-events: none;
  }
  .window {
    position: absolute;
    top: 0;
    bottom: 0;
    border-radius: 5px;
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    border: 1.5px solid color-mix(in srgb, var(--accent) 78%, transparent);
    box-sizing: border-box;
    cursor: grab;
  }
  .window.dragging {
    cursor: grabbing;
    background: color-mix(in srgb, var(--accent) 22%, transparent);
  }
  .window:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .handle {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 6px;
    cursor: ew-resize;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .handle::after {
    content: '';
    width: 2px;
    height: 10px;
    border-radius: 1px;
    background: var(--accent);
  }
  .handle.left {
    left: 0;
  }
  .handle.right {
    right: 0;
  }
  .caps {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 3px;
    font-size: 10.5px;
    font-variant-numeric: tabular-nums;
    line-height: 1.2;
  }
  .edge {
    color: var(--ink-3);
    white-space: nowrap;
  }
  .mid {
    color: var(--ink-2);
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
