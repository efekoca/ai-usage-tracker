<script lang="ts">
  import { scaleLinear } from 'd3-scale'
  import { fmtDate, t } from '../../lib/i18n.svelte'
  import { labelEvery, labelWidth, stepIndex } from '../../lib/axis'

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
  } = $props()

  let width = $state(600)
  let hover: number | null = $state(null)
  const hi = $derived(hover !== null && hover < dates.length && hover < values.length ? hover : null)
  const m = { top: 12, right: 8, bottom: 26, left: 52 }
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const ih = $derived(height - m.top - m.bottom)
  const totals = $derived(values.map((v) => series.reduce((a, s) => a + (v[s.key] ?? 0), 0)))
  const y = $derived(scaleLinear().domain([0, Math.max(1e-9, ...totals)]).nice(4).range([ih, 0]))
  const ticks = $derived(Math.max(0, ...totals) > 0 ? y.ticks(4) : [0])
  const band = $derived(iw / Math.max(1, dates.length))
  // never wider than its own slot, or a long range draws one bar over the next
  const bw = $derived(Math.min(band * 0.9, Math.max(3, Math.min(24, band * 0.62))))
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
  // spaced by the widest label, so longer ones ("04:00 PM") never run into each other
  const wide = $derived(Math.max(0, ...dates.map((d) => labelWidth(xLabel(d)))))
  const every = $derived(labelEvery(dates.length, iw, wide, labelStep))
  // a label under the last bars stays inside the chart
  const labelX = (cx: number, text: string) => Math.min(cx, iw + m.right - labelWidth(text) / 2)
  // the last bar gets a label too, unless it would touch the regular one before it where both are drawn
  const lastLabel = $derived.by(() => {
    const last = dates.length - 1
    if (labelStep !== 0 || last < 1 || last % every === 0) return -1
    const prev = last - (last % every)
    const at = (i: number) => labelX(band * i + band / 2, xLabel(dates[i]))
    return at(last) - at(prev) >= (labelWidth(xLabel(dates[last])) + labelWidth(xLabel(dates[prev]))) / 2 + 8 ? last : -1
  })

  const uid = `col-${Math.random().toString(36).slice(2, 9)}`
  const n = $derived(Math.min(dates.length, values.length))
  const spoken = (i: number) =>
    [tipLabel(dates[i]), ...[...series].reverse().map((s) => `${s.label} ${format(values[i]?.[s.key] ?? 0)}`), ...(series.length > 1 ? [`${t('metric.total')} ${format(totals[i])}`] : [])].join(', ')
  // the arrow keys move along the columns, and Enter or Space picks one where the chart picks
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && hover !== null) {
      hover = null
      return
    }
    if ((e.key === 'Enter' || e.key === ' ') && onselect && hi !== null) {
      e.preventDefault()
      onselect(dates[hi])
      return
    }
    const i = stepIndex(e.key, hi ?? n - 1, n)
    if (i === null) return
    e.preventDefault()
    hover = i
  }
  function start() {
    if (hover !== null || !n) return
    const at = selected ? dates.indexOf(selected) : -1
    hover = at >= 0 && at < n ? at : n - 1
  }

  function barPath(x0: number, top: number, bottom: number, w: number, round: boolean): string {
    // a segment thinner than the gaps around it would otherwise turn upside down
    top = Math.min(top, bottom)
    const h = bottom - top
    const r = round ? Math.min(4, w / 2, h) : 0
    return `M${x0},${bottom}V${top + r}${r ? `Q${x0},${top} ${x0 + r},${top}` : ''}H${x0 + w - r}${r ? `Q${x0 + w},${top} ${x0 + w},${top + r}` : ''}V${bottom}Z`
  }
</script>

<div class="wrap" bind:clientWidth={width}>
  {#if legend && series.length > 1}
    <div class="legend" aria-hidden="true">
      {#each series as s (s.key)}<span><i style="background:{s.color}"></i>{s.label}</span>{/each}
    </div>
  {/if}
  {#snippet plot()}
    <g transform="translate({m.left},{m.top})">
      {#each ticks as tk (tk)}
        <line class="grid" x1="0" x2={iw} y1={y(tk)} y2={y(tk)} />
        <text class="axis" x="-8" y={y(tk)} dy="0.32em" text-anchor="end">{format(tk)}</text>
      {/each}
      {#each stacks as segs, i (dates[i])}
        {@const cx = band * i + band / 2}
        <g class="col" class:dim={hi !== null && hi !== i} class:sel={selected === dates[i]}>
          {#each segs as seg, si (seg.key)}
            {@const top = y(seg.y1) + (si < segs.length - 1 ? GAP / 2 : 0)}
            {@const bottom = y(seg.y0) - (si > 0 ? GAP / 2 : 0)}
            <path d={barPath(cx - bw / 2, top, bottom, bw, si === segs.length - 1)} fill={seg.color} />
          {/each}
        </g>
        <!-- generous hit target: the whole band -->
        {#if onselect}
          <!-- keyboard access is on the list itself (arrow keys, Enter and Space) -->
          <!-- the list holds the focus, so a click never moves it onto one item and leaves its tip behind -->
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_interactive_supports_focus -->
          <rect
            class="hit pick"
            x={band * i}
            y="0"
            width={band}
            height={ih}
            id="{uid}-{i}"
            role="option"
            aria-selected={selected === dates[i]}
            aria-label={spoken(i)}
            onpointerenter={() => (hover = i)}
            onpointerleave={() => (hover = null)}
            onclick={() => onselect(dates[i])}
          />
        {:else}
          <rect class="hit" x={band * i} y="0" width={band} height={ih} role="presentation" onpointerenter={() => (hover = i)} onpointerleave={() => (hover = null)} />
        {/if}
        {#if i % every === 0 || i === lastLabel}
          <text class="axis" x={labelX(cx, xLabel(dates[i]))} y={ih + 18} text-anchor="middle">{xLabel(dates[i])}</text>
        {/if}
      {/each}
      <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
    </g>
  {/snippet}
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
  {#if hi !== null}
    {@const left = m.left + band * hi + band / 2}
    <div class="tip" style="left:{Math.min(Math.max(left, 90), width - 90)}px">
      <div class="tip-date">{tipLabel(dates[hi])}</div>
      {#each [...series].reverse() as s (s.key)}
        <div class="tip-row"><i style="background:{s.color}"></i><span>{s.label}</span><b class="num">{format(values[hi]?.[s.key] ?? 0)}</b></div>
      {/each}
      {#if series.length > 1}
        <div class="tip-row total"><span>Σ</span><b class="num">{format(totals[hi])}</b></div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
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
  .hit {
    fill: transparent;
  }
  .legend {
    display: flex;
    gap: 14px;
    font-size: 12px;
    color: var(--ink-2);
    margin-bottom: 8px;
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
    z-index: 5;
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
