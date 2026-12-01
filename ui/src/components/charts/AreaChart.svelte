<script lang="ts">
  import { area, line, curveMonotoneX } from 'd3-shape'
  import { scaleLinear } from 'd3-scale'
  import { fmtDate, t } from '../../lib/i18n.svelte'
  import { axisPicks, labelWidth, stepIndex } from '../../lib/axis'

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
  } = $props()

  let width = $state(600)
  let hover: number | null = $state(null)
  // the data can shrink under a resting pointer
  const hi = $derived(hover !== null && hover < dates.length && hover < values.length ? hover : null)
  const m = $derived({ top: frame?.top ?? 12, right: 12, bottom: frame?.bottom ?? 26, left: 52 })
  const iw = $derived(Math.max(10, width - m.left - m.right))
  const ih = $derived(height - m.top - m.bottom)

  // series are overlaid, not stacked, so every line reads as its own value
  const layers = $derived(series.map((s) => values.map((v) => [0, v[s.key] ?? 0] as [number, number])))
  const maxY = $derived(Math.max(1e-9, ...values.flatMap((v) => series.map((s) => v[s.key] ?? 0)).filter(Number.isFinite)))
  const x = $derived(scaleLinear().domain([0, Math.max(1, dates.length - 1)]).range([0, iw]))
  const y = $derived(scaleLinear().domain([0, maxY]).nice(4).range([ih, 0]))
  const ticks = $derived(maxY > 1e-9 ? y.ticks(4) : [0])

  const areaGen = $derived(
    area<[number, number]>()
      .defined((d) => Number.isFinite(d[1]))
      .x((_, i) => x(i))
      .y0((d) => y(d[0]))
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

  // spaced by the widest label, so longer ones ("04:00 PM") never run into each other
  const xLabels = $derived(axisPicks(dates.length, iw, Math.max(0, ...dates.map((d) => labelWidth(xLabel(d))))))

  function move(e: PointerEvent) {
    const r = (e.currentTarget as SVGRectElement).getBoundingClientRect()
    const i = Math.round(x.invert(e.clientX - r.left))
    hover = Math.max(0, Math.min(dates.length - 1, i))
  }

  const n = $derived(Math.min(dates.length, values.length))
  const val = (i: number, k: string) => values[i]?.[k] ?? 0
  const shown = (v: number) => (Number.isFinite(v) ? format(v) : '—')
  // a series with no value at a point adds nothing to its sum
  const total = (i: number) => {
    const vs = series.map((s) => val(i, s.key)).filter(Number.isFinite)
    return vs.length ? vs.reduce((a, v) => a + v, 0) : NaN
  }
  const spoken = (i: number) =>
    [tipLabel(dates[i]), ...[...series].reverse().map((s) => `${s.label} ${shown(val(i, s.key))}`), ...(sum && series.length > 1 ? [`${t('metric.total')} ${shown(total(i))}`] : [])].join(', ')
  // the arrow keys move along the points, and a screen reader hears each one
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && hover !== null) {
      hover = null
      return
    }
    const i = stepIndex(e.key, hi ?? n - 1, n)
    if (i === null) return
    e.preventDefault()
    hover = i
  }
</script>

<div class="wrap" bind:clientWidth={width}>
  {#if legend && series.length > 1}
    <div class="legend" aria-hidden="true">
      {#each series as s (s.key)}
        <span><i style="background:{s.color}"></i>{s.label}</span>
      {/each}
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
      if (hover === null && n) hover = n - 1
    }}
    onblur={() => (hover = null)}
  >
    <g transform="translate({m.left},{m.top})">
      {#each ticks as tk (tk)}
        <line class="grid" x1="0" x2={iw} y1={y(tk)} y2={y(tk)} />
        <text class="axis" x="-8" y={y(tk)} dy="0.32em" text-anchor="end">{format(tk)}</text>
      {/each}
      {#each layers as layer, li (series[li].key)}
        <path d={areaGen(layer) ?? ''} fill={series[li].color} fill-opacity="0.1" />
        <path d={lineGen(layer) ?? ''} fill="none" stroke={series[li].color} stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
        <!-- points with no neighbours draw no line segment, so show them as dots -->
        {#each layer as d, i (i)}
          {#if Number.isFinite(d[1]) && !Number.isFinite(layer[i - 1]?.[1] ?? NaN) && !Number.isFinite(layer[i + 1]?.[1] ?? NaN)}
            <circle cx={x(i)} cy={y(d[1])} r="3.5" fill={series[li].color} />
          {/if}
        {/each}
      {/each}
      <line class="base" x1="0" x2={iw} y1={ih} y2={ih} />
      {#each xLabels as i (i)}
        <text class="axis" x={x(i)} y={ih + 18} text-anchor={i === 0 ? 'start' : i === dates.length - 1 ? 'end' : 'middle'}>{xLabel(dates[i])}</text>
      {/each}
      {#if hi !== null}
        <line class="cross" x1={x(hi)} x2={x(hi)} y1="0" y2={ih} />
        {#each layers as layer, li (series[li].key)}
          {#if Number.isFinite(layer[hi]?.[1] ?? NaN)}
          <circle cx={x(hi)} cy={y(layer[hi][1])} r="4.5" fill={series[li].color} stroke="var(--surface)" stroke-width="2" />
          {/if}
        {/each}
      {/if}
      <rect class="hit" width={iw} height={ih} role="presentation" onpointermove={move} onpointerleave={() => (hover = null)} />
    </g>
  </svg>
  {#if hi !== null}
    {@const left = m.left + x(hi)}
    <div class="tip" style="left:{Math.min(Math.max(left, 90), width - 90)}px">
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
  svg {
    display: block;
    overflow: visible;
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
