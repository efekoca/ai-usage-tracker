<script lang="ts">
  import { fmtHour, fmtHourShort, fmtPct, t, weekdayNames } from '../../lib/i18n.svelte'
  import { copyChartPng, heatmapToPngBytes, saveChartPng } from '../../lib/chartExport'
  import ChartControls from './ChartControls.svelte'

  let {
    grid,
    format,
    ariaLabel,
    exportTitle = '',
    exportable = true,
  }: {
    grid: number[][]
    format: (v: number) => string
    ariaLabel: string
    exportTitle?: string
    exportable?: boolean
  } = $props()

  let wrapEl: HTMLDivElement | undefined = $state()
  let hover: [number, number] | null = $state(null)
  // one tab stop for the whole grid; arrow keys move it
  let cursor: [number, number] = $state([0, 0])
  // only for moving the focus, so not state
  const cells: HTMLElement[][] = []
  const flat = $derived(grid.flat())
  const total = $derived(flat.reduce((a, v) => a + (v > 0 ? v : 0), 0))
  const max = $derived(Math.max(0, ...flat))
  const ramp = ['var(--seq-0)', 'var(--seq-1)', 'var(--seq-2)', 'var(--seq-3)', 'var(--seq-4)', 'var(--seq-5)', 'var(--seq-6)']
  const color = (v: number) => (v <= 0 || max <= 0 ? ramp[0] : ramp[Math.min(6, 1 + Math.floor(Math.sqrt(v / max) * 5.999))])
  const names = $derived(weekdayNames())
  const hourShorts = $derived(Array.from({ length: 24 }, (_, h) => fmtHourShort(h)))

  const peak = $derived.by((): { d: number; h: number; v: number } | null => {
    let best: { d: number; h: number; v: number } | null = null
    for (let d = 0; d < grid.length; d++) {
      const row = grid[d] ?? []
      for (let h = 0; h < row.length; h++) {
        const v = row[h] ?? 0
        if (v > 0 && (!best || v > best.v)) best = { d, h, v }
      }
    }
    return best
  })

  const peakText = $derived(
    peak ? `${t('heatmap.peak')}: ${names[peak.d]} ${fmtHour(peak.h)} (${format(peak.v)})` : '',
  )

  function move(e: KeyboardEvent, d: number, h: number) {
    const last = grid.length - 1
    const next: Record<string, [number, number]> = {
      ArrowLeft: [d, Math.max(0, h - 1)],
      ArrowRight: [d, Math.min(23, h + 1)],
      ArrowUp: [Math.max(0, d - 1), h],
      ArrowDown: [Math.min(last, d + 1), h],
      Home: [d, 0],
      End: [d, 23],
    }
    const to = next[e.key]
    if (!to) return
    e.preventDefault()
    cursor = to
    cells[to[0]]?.[to[1]]?.focus()
  }

  async function renderBytes() {
    return heatmapToPngBytes(grid, names, hourShorts, {
      title: exportTitle || ariaLabel,
      peakText,
      el: wrapEl,
    })
  }
  async function copyPng() {
    await copyChartPng(await renderBytes())
  }
  async function savePng() {
    return saveChartPng(await renderBytes(), exportTitle || ariaLabel)
  }
</script>

<div class="hm-wrap" bind:this={wrapEl}>
  {#if exportable}
    <div class="hm-bar">
      {#if peak}
        <span class="subtle small">
          {t('heatmap.peak')}: <b>{names[peak.d]} {fmtHour(peak.h)}</b>
          <span class="num trail">{format(peak.v)}</span>
        </span>
      {:else}
        <span></span>
      {/if}
      <ChartControls showScale={false} canZoom={false} oncopy={copyPng} onsave={savePng} />
    </div>
  {/if}
  <div class="hm" role="grid" aria-label={ariaLabel}>
    <div class="row" role="row">
      <div role="columnheader"></div>
      {#each Array(24) as _, h (h)}
        <div class="hr" role="columnheader" aria-label={fmtHour(h)}>{h % 3 === 0 ? hourShorts[h] : ''}</div>
      {/each}
    </div>
    {#each grid as row, d (d)}
      <div class="row" role="row">
        <div class="dn" role="rowheader">{names[d]}</div>
        {#each row as v, h (h)}
          <div
            class="c"
            role="gridcell"
            tabindex={cursor[0] === d && cursor[1] === h ? 0 : -1}
            aria-label="{names[d]} {fmtHour(h)}: {format(v)}"
            style="background:{color(v)}"
            class:on={hover?.[0] === d && hover?.[1] === h}
            bind:this={() => cells[d]?.[h], (el) => ((cells[d] ??= [])[h] = el)}
            onpointerenter={() => (hover = [d, h])}
            onpointerleave={() => (hover = null)}
            onfocus={() => ((cursor = [d, h]), (hover = [d, h]))}
            onblur={() => (hover = null)}
            onkeydown={(e) => move(e, d, h)}
          ></div>
        {/each}
      </div>
    {/each}
  </div>
  <div class="foot" aria-live="polite">
    {#if hover}
      {@const val = grid[hover[0]]?.[hover[1]] ?? 0}
      <span>
        <b>{names[hover[0]]} {fmtHour(hover[1])}</b>
        <span class="num trail">{format(val)}</span>
        {#if total > 0 && val > 0}
          <span class="subtle trail">({fmtPct((val / total) * 100, 1)})</span>
        {/if}
      </span>
    {:else}
      <span class="subtle">{t('heatmap.hint')}</span>
    {/if}
    <span class="scale" aria-hidden="true">
      <span class="scale-lbl">{t('heatmap.less')}</span>
      {#each ramp as c (c)}<i style="background:{c}"></i>{/each}
      <span class="scale-lbl">{t('heatmap.more')}</span>
    </span>
  </div>
</div>

<style>
  .hm-wrap {
    width: 100%;
  }
  .hm-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    margin-bottom: 8px;
  }
  .hm-bar b {
    color: var(--ink);
    font-weight: 600;
  }
  .hm {
    display: grid;
    grid-template-columns: 36px repeat(24, minmax(6px, 1fr));
    gap: 3px;
    align-items: center;
  }
  .row {
    display: contents;
  }
  .hr,
  .dn {
    font-size: 10.5px;
    color: var(--ink-3);
  }
  /* "12 AM" is wider than a column: it runs on over the two unlabeled columns after it */
  .hr {
    white-space: nowrap;
    overflow: visible;
  }
  .c {
    aspect-ratio: 1;
    border-radius: 3px;
    outline: 1.5px solid transparent;
    max-height: 22px;
  }
  .c.on,
  .c:focus-visible {
    outline-color: var(--ink);
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    font-size: 12px;
    color: var(--ink-2);
    min-height: 20px;
    margin-top: 8px;
  }
  .scale {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
  .scale-lbl {
    font-size: 10.5px;
    color: var(--ink-3);
    margin: 0 3px;
  }
  .scale i {
    width: 10px;
    height: 10px;
    border-radius: 2.5px;
    display: inline-block;
  }
</style>
