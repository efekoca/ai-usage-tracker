<script lang="ts">
  import { fitColumns } from '../lib/fit'
  import { app, latest } from '../lib/store.svelte'
  import { api, type ContextStats } from '../lib/api'
  import { fmtCompact, fmtInt, fmtMoney, fmtPct, i18n, localDate, t } from '../lib/i18n.svelte'
  import { createTimeZoom, dayBounds, effectiveFullRange, type TimeAxisProps } from '../lib/timeZoom.svelte'
  import Histogram from '../components/charts/Histogram.svelte'
  import AreaChart from '../components/charts/AreaChart.svelte'
  import Icon from '../components/Icon.svelte'
  import StartingLoads from '../components/StartingLoads.svelte'
  import RowMore from '../components/RowMore.svelte'
  import EmptyState from '../components/EmptyState.svelte'
  import Explain from '../components/Explain.svelte'

  let c = $state<ContextStats | null>(null)
  let frame = $state<{ top: number; bottom: number } | undefined>()
  let failed = $state('')
  $effect(() => {
    void app.tick
    return latest(
      () => api.contextStats($state.snapshot(app.period), $state.snapshot(app.filter)),
      (d) => {
        c = d
        failed = ''
      },
      (e) => (failed = String(e)),
    )
  })

  const k = (n: number) => {
    const tr = i18n.lang === 'tr'
    return n >= 1_000_000 ? `${n / 1_000_000}${tr ? 'Mn' : 'M'}` : `${n / 1000}${tr ? 'B' : 'K'}`
  }
  // short labels so neighbouring bars never collide
  const bucketLabel = (from: number, to: number | null) =>
    to === null ? `≥${k(from)}` : from === 0 ? `<${k(to)}` : to >= 1_000_000 ? `${k(from)}–${k(to)}` : `${from / 1000}–${k(to)}`
  const bars = $derived(
    (c?.buckets ?? []).map((b) => ({
      key: String(b.from),
      label: bucketLabel(b.from, b.to),
      value: b.requests,
      detail: [fmtPct((b.requests / Math.max(1, c?.requests ?? 1)) * 100, 1), fmtMoney(b.cost_usd)],
    })),
  )
  const series = [
    { key: 'avg', label: t('context.series.avg'), color: 'var(--s3)' },
    { key: 'p90', label: t('context.series.p90'), color: 'var(--s4, var(--s1))' },
  ]
  const fullRange = $derived(c?.range ? effectiveFullRange(c.range) : null)
  // every calendar day across the full period, so idle days show as gaps and align 1:1 with the minimap
  const trend = $derived.by(() => {
    const daily = c?.daily ?? []
    if (!daily.length) return { dates: [] as string[], values: [] as Record<string, number>[], starts: [] as number[], ends: [] as number[] }
    const by = new Map(daily.map((d) => [d.date, d]))
    const dates: string[] = []
    const startDate = fullRange ? localDate(new Date(fullRange[0])) : daily[0].date
    const endDate = fullRange ? localDate(new Date(Math.max(fullRange[0], fullRange[1] - 1))) : daily[daily.length - 1].date
    // noon, as a day whose clocks go forward at midnight has no midnight
    const end = new Date(endDate + 'T12:00:00')
    for (let d = new Date(startDate + 'T12:00:00'); d <= end; d.setDate(d.getDate() + 1)) dates.push(localDate(d))
    const bounds = dates.map(dayBounds)
    return {
      dates,
      values: dates.map((k) => ({ avg: by.get(k)?.avg ?? NaN, p90: by.get(k)?.p90 ?? NaN })),
      starts: bounds.map((b) => b[0]),
      ends: bounds.map((b) => b[1]),
    }
  })

  // single-day views (such as Today) have only one daily point; drill down to hourly automatically
  const singleDay = $derived(!!c?.range && c.range.to_ms - c.range.from_ms <= 26 * 3_600_000)
  const tz = createTimeZoom(() => ({
    kind: 'context',
    full: fullRange,
    filter: $state.snapshot(app.filter),
    tick: app.tick,
    resetKey: JSON.stringify(app.period),
    autoDrill: singleDay,
  }))
  const chartDates = $derived(tz.series ? tz.series.points.map((p) => String(p.start_ms)) : trend.dates)
  const chartValues = $derived(
    tz.series ? tz.series.points.map((p) => ({ avg: p.avg_context ?? NaN, p90: p.p90_context ?? NaN })) : trend.values,
  )
  const overviewSeries = $derived(trend.values.map((v) => v.p90))
  const timeAxis = $derived<TimeAxisProps | null>(
    fullRange
      ? {
          full: fullRange,
          view: tz.view,
          resolution: tz.series ? tz.series.resolution : 'day',
          starts: tz.series ? tz.series.points.map((p) => p.start_ms) : trend.starts,
          ends: tz.series ? tz.series.points.map((p) => p.end_ms) : trend.ends,
          overviewSeries,
          onview: tz.setView,
        }
      : null,
  )
</script>

<p class="subtle small lead">{t('context.lead')}</p>

{#if failed}
  <div class="banner error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
{:else if !c}
  <p class="muted">{t('common.loading')}</p>
{:else if c.requests === 0}
  <EmptyState icon="context" text={t('context.none')} />
{:else}
  <section class="card size" aria-label={t('context.size')}>
    <div class="size-head">
      <h2>{t('context.size')}</h2>
      <span class="size-sub">{t('context.requestCount', { n: fmtInt(c.requests) })}</span>
    </div>
    <!-- from the smallest figure to the largest, so the row reads as the spread it is -->
    <div class="strip">
      <div class="cell"><span class="lab">{t('context.median')}</span><b class="val">{fmtCompact(c.median)}</b></div>
      <div class="cell"><span class="lab">{t('context.s.avg')}</span><b class="val">{fmtCompact(c.avg)}</b></div>
      <div class="cell"><span class="lab with-help">{t('context.s.p90')}<Explain text={t('context.p90Help')} /></span><b class="val">{fmtCompact(c.p90)}</b></div>
      <div class="cell"><span class="lab">{t('context.max')}</span><b class="val">{fmtCompact(c.max)}</b></div>
    </div>
    {#if c.max > 0}
      <div class="spread">
        <span class="spread-bar" role="img" aria-label={t('context.p90Note', { v: fmtCompact(c.p90) })}><span style:width="{Math.min(100, (c.p90 / c.max) * 100)}%"></span></span>
        <span class="spread-cap"><span>{t('context.p90Note', { v: fmtCompact(c.p90) })}</span><span class="spacer"></span><span class="num">{fmtCompact(c.max)}</span></span>
      </div>
    {/if}
    <div class="long">
      <span class="with-help"><span class="long-lab">{t('context.long')}</span><Explain text={t('context.longHelp')} /></span>
      <b class="long-val num">{fmtMoney(c.long_context_extra_usd)}</b>
      <span class="long-sub">{t('context.longCount', { n: fmtInt(c.long_context_requests) })}</span>
    </div>
  </section>

  <!-- the two charts share their heading row and plot frame, so their axes line up side by side -->
  <div class="grid2">
    <section class="card chart-card">
      <div class="chart-head"><h2>{t('context.dist')}</h2></div>
      <div class="chart-body">
        <Histogram {bars} bind:frame format={fmtInt} ariaLabel="{t('context.dist')}: {bars.map((b) => `${b.label} ${b.value}`).join(', ')}" />
      </div>
    </section>
    <section class="card chart-card">
      <div class="chart-head">
        <h2>{t('context.trend')}</h2>
        <span class="keys" aria-hidden="true">
          {#each series as s (s.key)}<span class="key"><i style:background={s.color}></i>{s.label}</span>{/each}
        </span>
      </div>
      {#if c.daily.length > 0}
        <div class="chart-body">
          <AreaChart dates={chartDates} values={chartValues} {series} sum={false} legend={false} {frame} format={fmtCompact} ariaLabel={t('context.trend')} {timeAxis} />
        </div>
      {:else}
        <p class="muted small">{t('common.empty')}</p>
      {/if}
    </section>
  </div>

  <section class="card table-card">
    <h2 class="pad">{t('context.byModel')} <Explain text={t('context.longHelp')} /></h2>
    <div class="scroll" use:fitColumns>
      <table>
        <thead>
          <tr>
            <th scope="col">{t('common.model')}</th>
            <th scope="col" class="num opt" data-col="requests">{t('context.requests')}</th>
            <th scope="col" class="num">{t('context.avg')}</th>
            <th scope="col" class="num">p90</th>
            <th scope="col" class="num">{t('context.max')}</th>
            <th scope="col" class="num">{t('context.threshold')}</th>
            <th scope="col" class="num">{t('context.over')}</th>
            <th scope="col" class="num">{t('context.extra')}</th>
            <th scope="col" class="row-more"><span class="sr-only">{t('table.more')}</span></th>
          </tr>
        </thead>
        <tbody>
          {#each c.by_model as m (m.model)}
            <tr>
              <th scope="row">{m.model}</th>
              <td class="num opt">{fmtInt(m.requests)}</td>
              <td class="num">{fmtCompact(m.avg)}</td>
              <td class="num">{fmtCompact(m.p90)}</td>
              <td class="num">{fmtCompact(m.max)}</td>
              <td class="num">{m.threshold ? fmtCompact(m.threshold) : t('context.noThreshold')}</td>
              <td class="num">{m.threshold ? fmtInt(m.over_threshold) : '—'}</td>
              <td class="num">{m.threshold ? fmtMoney(m.long_context_extra_usd) : '—'}</td>
              <td class="row-more"><RowMore title={m.model} items={[{ col: 'requests', label: t('context.requests'), value: fmtInt(m.requests) }]} /></td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </section>
  <StartingLoads />
{/if}

<style>
  .lead {
    margin: 0 0 14px;
    max-width: 760px;
  }
  .size {
    padding: 0;
    margin-bottom: 16px;
  }
  .size-head {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 4px 12px;
    padding: 14px 18px 0;
  }
  .size-head h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 650;
  }
  .size-sub,
  .lab,
  .long-sub {
    font-size: 12px;
    color: var(--ink-3);
  }
  .strip {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 14px 0;
    padding: 12px 0 4px;
  }
  @container main (max-width: 640px) {
    .strip {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
  .cell {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    padding: 4px 18px;
  }
  .cell + .cell {
    border-left: 0.5px solid var(--hairline);
  }
  /* two by two: the second row is set off by a line too, as in the shared figure strip */
  @container main (max-width: 640px) {
    .cell:nth-child(3) {
      border-left: 0;
    }
    .cell:nth-child(n + 3) {
      border-top: 0.5px solid var(--hairline);
      padding-top: 14px;
    }
  }
  .val {
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }
  .spread {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 18px 16px;
  }
  .spread-bar {
    display: block;
    height: 6px;
    border-radius: 3px;
    background: var(--surface-hover);
    overflow: hidden;
  }
  .spread-bar span {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--accent);
  }
  .spread-cap {
    display: flex;
    gap: 12px;
    font-size: 12px;
    color: var(--ink-3);
  }
  .spacer {
    flex: 1;
  }
  .long {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 16px;
    padding: 13px 18px 14px;
    border-top: 0.5px solid var(--hairline);
  }
  .long .with-help {
    flex: 1 1 200px;
  }
  .long-lab {
    font-size: 13px;
    font-weight: 600;
  }
  .long-val {
    font-size: 18px;
    font-weight: 700;
    letter-spacing: -0.015em;
  }
  .long-sub {
    flex: 0 1 auto;
  }
  .grid2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px;
    margin-bottom: 16px;
  }
  @container main (max-width: 940px) {
    .grid2 {
      grid-template-columns: 1fr;
    }
  }
  .grid2 > section {
    min-width: 0;
  }
  .chart-card {
    display: flex;
    flex-direction: column;
  }
  .chart-body {
    margin-top: auto;
  }
  h2 {
    margin-bottom: 12px;
  }
  .table-card {
    padding: 6px 0;
  }
  .table-card tbody tr:last-child > * {
    border-bottom: 0;
  }
  .chart-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 16px;
    margin-bottom: 12px;
  }
  .chart-head h2 {
    margin: 0;
  }
  .keys {
    display: flex;
    gap: 14px;
    font-size: 12px;
    color: var(--ink-2);
  }
  .key {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .key i {
    display: inline-block;
    width: 10px;
    height: 3px;
    border-radius: 2px;
  }
  .scroll {
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  th,
  td {
    padding: 8px 12px;
    border-bottom: 0.5px solid var(--hairline);
    text-align: left;
  }
  thead th {
    font-weight: 500;
    color: var(--ink-2);
    font-size: 12px;
    white-space: normal;
    vertical-align: bottom;
  }
  /* the first and last cells line up with the card's heading */
  .table-card th:first-child,
  .table-card td:first-child {
    padding-left: 20px;
  }
  .table-card th:last-child,
  .table-card td:last-child {
    padding-right: 20px;
  }
  tbody th {
    font-weight: 500;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  td.num {
    white-space: nowrap;
  }
  .pad {
    padding: 12px 20px 6px;
  }
  /* narrower than the smallest window, as in a side panel, the request count goes and the columns tighten instead of scrolling sideways */
  @container main (max-width: 680px) {
    .opt {
      display: none;
    }
    th,
    td {
      padding-left: 8px;
      padding-right: 8px;
    }
  }
  /* the button that shows what a row has dropped */
  .table-card th.row-more,
  .table-card td.row-more {
    display: none;
    width: 26px;
    padding-left: 0;
    padding-right: 14px;
  }
  @container main (max-width: 680px) {
    .table-card th.row-more,
    .table-card td.row-more {
      display: table-cell;
    }
  }
  /* while the details button is hidden, the column before it is the last one and keeps the card's inset */
  @container main not (max-width: 680px) {
    .table-card :is(th, td):has(+ .row-more) {
      padding-right: 20px;
    }
  }
</style>
