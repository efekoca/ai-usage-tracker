<script lang="ts">
  import { fmtDate, fmtMonth, weekdayNames } from '../../lib/i18n.svelte'
  import { copyChartPng, saveChartPng, svgToPngBytes } from '../../lib/chartExport'
  import ChartControls from './ChartControls.svelte'

  let {
    days,
    value,
    format,
    ariaLabel,
    exportTitle = '',
    onselect,
    selected = null,
  }: {
    days: { date: string }[]
    value: (i: number) => number
    format: (v: number) => string
    ariaLabel: string
    exportTitle?: string
    onselect?: (date: string) => void
    selected?: string | null
  } = $props()

  const uid = `cal-${Math.random().toString(36).slice(2, 9)}`
  const CELL = 13
  const GAP = 3
  let hover: number | null = $state(null)
  const hi = $derived(hover !== null && hover < days.length ? hover : null)

  // offset so that the first column starts on Monday
  const firstDow = $derived(days.length ? (new Date(days[0].date + 'T00:00:00').getDay() + 6) % 7 : 0)
  const cols = $derived(Math.ceil((firstDow + days.length) / 7))
  const pos = (i: number) => ({ c: Math.floor((i + firstDow) / 7), r: (i + firstDow) % 7 })

  const levels = $derived.by(() => {
    const v = days.map((_, i) => value(i)).filter((x) => x > 0).sort((a, b) => a - b)
    if (!v.length) return [Infinity, Infinity, Infinity, Infinity]
    const q = (p: number) => v[Math.min(v.length - 1, Math.floor(p * v.length))]
    return [q(0.2), q(0.4), q(0.6), q(0.8)]
  })
  function level(x: number) {
    if (x <= 0) return 0
    let l = 1
    for (const th of levels) if (x > th) l++
    return Math.min(5, l)
  }
  const ramp = ['var(--seq-0)', 'var(--seq-2)', 'var(--seq-3)', 'var(--seq-4)', 'var(--seq-5)', 'var(--seq-6)']

  const months = $derived.by(() => {
    const out: { c: number; label: string }[] = []
    let last = ''
    days.forEach((d, i) => {
      const m = d.date.slice(0, 7)
      if (m === last) return
      last = m
      const p = pos(i)
      // a month that starts inside the last column has no later one to take its name
      out.push({ c: p.r === 0 ? p.c : Math.min(p.c + 1, cols - 1), label: fmtMonth(d.date) })
    })
    return out.filter((m, i, a) => i === 0 || m.c - a[i - 1].c >= 3)
  })

  const gridW = $derived(36 + cols * (CELL + GAP))
  // a month that begins in the last column has its name run past the grid
  let svg: SVGSVGElement | undefined = $state()
  let tail = $state(0)
  $effect(() => {
    void months
    const ends = [...(svg?.querySelectorAll<SVGTextElement>('text.month') ?? [])].map((el) => el.getBBox().x + el.getBBox().width)
    tail = Math.max(0, ...ends.map((x) => Math.ceil(x) + 2 - gridW))
  })
  const svgW = $derived(gridW + tail)
  const svgH = 18 + 7 * (CELL + GAP)
  const names = $derived(weekdayNames())

  function key(e: KeyboardEvent) {
    if (!days.length) return
    const h = hi ?? days.length - 1
    const map: Record<string, number> = { ArrowLeft: -7, ArrowRight: 7, ArrowUp: -1, ArrowDown: 1 }
    if (e.key in map) {
      e.preventDefault()
      hover = Math.max(0, Math.min(days.length - 1, h + map[e.key]))
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault()
      hover = e.key === 'Home' ? 0 : days.length - 1
    } else if ((e.key === 'Enter' || e.key === ' ') && hi !== null) {
      e.preventDefault()
      onselect?.(days[hi].date)
    } else if (e.key === 'Escape') hover = null
  }
  // focus lands on the chosen day, else the last, so a screen reader names a day at once
  function start() {
    if (hover !== null || !days.length) return
    const at = selected ? days.findIndex((d) => d.date === selected) : -1
    hover = at >= 0 ? at : days.length - 1
  }
  async function copyPng() {
    if (!svg) return
    await copyChartPng(await svgToPngBytes(svg, { title: exportTitle || ariaLabel }))
  }
  async function savePng() {
    if (!svg) return false
    return saveChartPng(await svgToPngBytes(svg, { title: exportTitle || ariaLabel }), exportTitle || ariaLabel)
  }
</script>

<div class="wrap">
  <div class="bar">
    <ChartControls showScale={false} canZoom={false} oncopy={copyPng} onsave={savePng} />
  </div>
  <div class="scroller">
    <svg bind:this={svg} width={svgW} height={svgH} role="listbox" aria-label={ariaLabel} aria-activedescendant={hi !== null ? `${uid}-${hi}` : undefined} tabindex="0" onkeydown={key} onfocus={start} onblur={() => (hover = null)}>
      {#each months as m (m.c)}
        <text class="axis month" x={36 + m.c * (CELL + GAP)} y="10">{m.label}</text>
      {/each}
      {#each [0, 2, 4] as r (r)}
        <text class="axis" x="0" y={18 + r * (CELL + GAP) + CELL - 3}>{names[r]}</text>
      {/each}
      {#each days as d, i (d.date)}
        {@const p = pos(i)}
        {@const v = value(i)}
        <!-- keyboard access is on the list itself (arrow keys, Enter and Space) -->
        <!-- the list holds the focus, so a click never moves it onto one item and leaves its tip behind -->
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_interactive_supports_focus -->
        <rect
          x={36 + p.c * (CELL + GAP)}
          y={18 + p.r * (CELL + GAP)}
          width={CELL}
          height={CELL}
          rx="3"
          fill={ramp[level(v)]}
          class:sel={selected === d.date}
          class:hov={hi === i}
          id="{uid}-{i}"
          role="option"
          aria-selected={selected === d.date}
          aria-label="{fmtDate(d.date, 'long')}: {format(v)}"
          onpointerenter={() => (hover = i)}
          onpointerleave={() => (hover = null)}
          onclick={() => onselect?.(d.date)}
        />
      {/each}
    </svg>
  </div>
  <div class="foot">
    {#if hi !== null}
      <span><b>{fmtDate(days[hi].date, 'long')}</b> <span class="num trail">{format(value(hi))}</span></span>
    {:else}
      <span></span>
    {/if}
    <span class="scale" aria-hidden="true">
      {#each ramp as c (c)}<i style="background:{c}"></i>{/each}
    </span>
  </div>
</div>

<style>
  .wrap {
    width: 100%;
  }
  .bar {
    display: flex;
    justify-content: flex-end;
    margin-bottom: 6px;
  }
  .scroller {
    overflow-x: auto;
    padding-bottom: 4px;
  }
  svg {
    display: block;
  }
  /* inside the ring's own scroll box, which would cut an outer ring off */
  svg:focus-visible {
    outline-offset: -2px;
  }
  rect {
    stroke: transparent;
    stroke-width: 1.5;
    transition: stroke var(--dur) var(--ease);
  }
  rect.hov,
  rect.sel {
    stroke: var(--ink);
  }
  .axis {
    fill: var(--ink-3);
    font-size: 10.5px;
  }
  .foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12px;
    color: var(--ink-2);
    min-height: 20px;
    margin-top: 6px;
  }
  .scale {
    display: inline-flex;
    gap: 3px;
  }
  .scale i {
    width: 11px;
    height: 11px;
    border-radius: 3px;
    display: inline-block;
  }
</style>
