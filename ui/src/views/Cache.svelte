<script lang="ts">
  import { fitColumns } from '../lib/fit'
  import { app, navigate, toolColor } from '../lib/store.svelte'
  import { clientLabel, fmtCompact, fmtDec, fmtMoney, fmtPct, hourLabels, named, t, toolLabel } from '../lib/i18n.svelte'
  import { createTimeZoom, dayBounds, effectiveFullRange, type TimeAxisProps } from '../lib/timeZoom.svelte'
  import { onMount } from 'svelte'
  import { loadRefreshInfo, refresh as hook } from '../lib/refresh.svelte'
  import type { Group, Tokens } from '../lib/api'
  import StatTile from '../components/StatTile.svelte'
  import AreaChart from '../components/charts/AreaChart.svelte'
  import Segmented from '../components/Segmented.svelte'
  import BarValue from '../components/BarValue.svelte'
  import RowMore from '../components/RowMore.svelte'
  import SubagentCache from '../components/SubagentCache.svelte'
  import CacheMisses from '../components/CacheMisses.svelte'
  import LiveCaches from '../components/LiveCaches.svelte'
  import EmptyState from '../components/EmptyState.svelte'
  import Explain from '../components/Explain.svelte'

  onMount(loadRefreshInfo)

  const r = $derived(app.report)
  const prompt =(k: Tokens) => k.input + k.cache_read + k.cache_write
  const hit = (k: Tokens) => (prompt(k) > 0 ? (k.cache_read / prompt(k)) * 100 : null)
  // reads ÷ writes over Claude only: OpenAI caches implicitly and logs no writes
  const reuse = (x: { cache_read_with_writes: number; cache_write_with_reads: number }) => (x.cache_write_with_reads > 0 ? x.cache_read_with_writes / x.cache_write_with_reads : null)

  let breakdown: 'model' | 'client' | 'project' = $state('model')
  const rows = $derived.by((): Group[] => {
    if (!r) return []
    const g = breakdown === 'model' ? r.by_model : breakdown === 'client' ? r.by_client : r.by_project
    return [...g].filter((x) => prompt(x.totals.tokens) > 0).sort((a, b) => prompt(b.totals.tokens) - prompt(a.totals.tokens))
  })
  function label(g: Group): string {
    if (breakdown === 'client') return named(toolLabel(g.key.split(':')[0]), clientLabel(g.key, g.label))
    if (breakdown === 'project') return g.key === 'none' ? t('projects.noProject') : g.hidden ? `${t('projects.hidden')} #${g.key}` : g.label
    return g.label
  }

  // one day reads hour by hour
  const hourly = $derived(r?.hourly ?? [])
  const days = $derived(r?.daily ?? [])
  const points = $derived(hourly.length ? hourly : days)
  const baseDates = $derived(hourly.length ? hourly.map((h) => String(h.hour)) : days.map((d) => d.date))
  const trendTitle = $derived(t(hourly.length ? 'cache.trend.hourly' : 'cache.trend'))
  const series = [{ key: 'hit', label: t('cache.hitRate'), color: 'var(--s3)' }]
  // days or hours without prompts are gaps, not 0 %
  const baseValues = $derived(points.map((d) => ({ hit: d.prompt_tokens > 0 ? (d.cache_read / d.prompt_tokens) * 100 : NaN })))
  const baseBounds = $derived.by(() => {
    if (hourly.length && r) {
      const start = new Date(r.range.from_ms)
      const y = start.getFullYear()
      const m = start.getMonth()
      const d = start.getDate()
      return hourly.map((h) => {
        const s = new Date(y, m, d, h.hour, 0, 0, 0).getTime()
        return [s, s + 3_600_000] as [number, number]
      })
    }
    return days.map((d) => dayBounds(d.date))
  })
  const fullRange = $derived(r ? effectiveFullRange(r.range) : null)
  const tz = createTimeZoom(() => ({
    kind: 'cache',
    full: fullRange,
    filter: $state.snapshot(app.filter),
    tick: app.tick,
    resetKey: JSON.stringify(app.period),
  }))
  const dates = $derived(tz.series ? tz.series.points.map((p) => String(p.start_ms)) : baseDates)
  const values = $derived(
    tz.series
      ? tz.series.points.map((p) => ({
          hit: (p.prompt_tokens ?? 0) > 0 ? ((p.cache_read ?? 0) / (p.prompt_tokens ?? 1)) * 100 : NaN,
        }))
      : baseValues,
  )
  const overviewSeries = $derived(baseValues.map((v) => v.hit))
  const timeAxis = $derived<TimeAxisProps | null>(
    fullRange
      ? {
          full: fullRange,
          view: tz.view,
          resolution: tz.series ? tz.series.resolution : hourly.length ? '1h' : 'day',
          starts: tz.series ? tz.series.points.map((p) => p.start_ms) : baseBounds.map((b) => b[0]),
          ends: tz.series ? tz.series.points.map((p) => p.end_ms) : baseBounds.map((b) => b[1]),
          overviewSeries,
          onview: tz.setView,
        }
      : null,
  )
  const tk = $derived(r?.totals.tokens)
</script>

<LiveCaches />

<!-- the line waits for the hook's state, so it never says "off" before it knows -->
{#if app.settings?.enabled_sources.includes('claude_code') && hook.info}
  <div class="card auto-link">
    <span class="small">{hook.info?.installed ? (app.settings.cache_auto ? t('cache.auto.on') : t('cache.auto.ready')) : t('cache.auto.off')}</span>
    <span class="spacer"></span>
    <button type="button" class="txt" onclick={() => navigate('automations:cache', { from: true })}>{t('limits.auto.open')}</button>
  </div>
{/if}

{#if !r || !tk}
  {#if app.loading}<p class="muted">{t('common.loading')}</p>{/if}
{:else if prompt(tk) === 0}
  <EmptyState icon="cache" />
{:else}
  <section class="card summary">
    <div class="tiles">
      <StatTile hero label={t('cache.hitRate')} hint={t('cache.hitRate.help')} value={fmtPct(hit(tk) ?? 0, 1)} current={hit(tk)} previous={hit(r.previous.tokens)} points />
      <StatTile label={t('cache.savings')} hint={t('cache.savings.help')} value={fmtMoney(r.totals.cache_savings_usd)} current={r.totals.cache_savings_usd} previous={r.previous.cache_savings_usd} />
      <StatTile label={t('cache.reuse')} hint={t('cache.reuse.help')} value={reuse(r.totals) !== null ? `${fmtDec(reuse(r.totals) ?? 0, 1)}×` : '—'} />
      <StatTile label={t('cache.promptTokens')} value={fmtCompact(prompt(tk))}>
        <span class="subtle">{t('cache.uncached')}: {fmtCompact(tk.input)}</span>
      </StatTile>
    </div>

    <div class="grid2 split">
      <div class="part">
        <h2>{t('cache.mix')}</h2>
        <div class="mixbar" role="img" aria-label="{t('metric.cacheRead')} {fmtPct((tk.cache_read / prompt(tk)) * 100, 1)}, {t('metric.cacheWrite')} {fmtPct((tk.cache_write / prompt(tk)) * 100, 1)}, {t('cache.uncached')} {fmtPct((tk.input / prompt(tk)) * 100, 1)}">
          <!-- an empty part draws nothing, so it leaves no gap in the bar -->
          {#each [[tk.cache_read, 'var(--s3)'], [tk.cache_write - tk.cache_write_1h, 'var(--s4)'], [tk.cache_write_1h, 'var(--s2)'], [tk.input, 'var(--s1)']].filter(([v]) => (v as number) > 0) as [v, c] (c)}
            <span style="flex:{v};background:{c}"></span>
          {/each}
        </div>
        <table class="legend">
          <tbody>
            {#each [[t('metric.cacheRead'), tk.cache_read, 'var(--s3)'], [t('cache.write5m'), tk.cache_write - tk.cache_write_1h, 'var(--s4)'], [t('cache.write1h'), tk.cache_write_1h, 'var(--s2)'], [t('cache.uncached'), tk.input, 'var(--s1)']] as [name, v, c] (name)}
              <tr>
                <td><i class="swatch" style="background:{c}"></i></td>
                <td class="name">{name}</td>
                <td class="num">{fmtCompact(v as number)}</td>
                <td class="num subtle">{fmtPct(((v as number) / prompt(tk)) * 100, 1)}</td>
              </tr>
            {/each}
            <tr class="sum">
              <td></td>
              <td class="name">{t('metric.cacheWrite')}</td>
              <td class="num">{fmtCompact(tk.cache_write)}</td>
              <td class="num subtle">{fmtPct((tk.cache_write / prompt(tk)) * 100, 1)}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <div class="part">
        <h2>{trendTitle}</h2>
        <AreaChart {dates} {values} {series} format={(v) => fmtPct(v, 1)} maxBound={100} pct height={200} ariaLabel={trendTitle} {timeAxis} {...hourly.length ? hourLabels : {}} />
      </div>
    </div>
  </section>

  <CacheMisses />

  <SubagentCache />

  <section class="card table-card">
    <div class="th">
      <h2>{t('cache.breakdown')} <Explain text={t('cache.method')} /></h2>
      <span class="spacer"></span>
      <Segmented label={t('cache.breakdown')} bind:value={breakdown} options={[{ value: 'model', label: t('common.model') }, { value: 'client', label: t('common.tool') }, { value: 'project', label: t('common.project') }]} />
    </div>
    <div class="scroll" use:fitColumns>
      <table>
        <thead>
          <tr>
            <th scope="col">{breakdown === 'model' ? t('common.model') : breakdown === 'client' ? t('common.tool') : t('common.project')}</th>
            <th scope="col" class="num opt" data-col="prompt">{t('cache.promptTokens')}</th>
            <th scope="col" class="num opt3" data-col="read">{t('metric.cacheRead')}</th>
            <th scope="col" class="num opt3" data-col="write">{t('metric.cacheWrite')}</th>
            <th scope="col" class="num">{t('cache.hitRate')}</th>
            <th scope="col" class="num opt2" data-col="reuse">{t('cache.reuse')}</th>
            <th scope="col" class="num">{t('cache.savings')}</th>
            <th scope="col" class="row-more"><span class="sr-only">{t('table.more')}</span></th>
          </tr>
        </thead>
        <tbody>
          {#each rows as g (g.key)}
            {@const k = g.totals.tokens}
            {@const h = hit(k) ?? 0}
            <tr>
              <th scope="row" title={label(g)}>
                {#if breakdown === 'client'}<i class="swatch" style="background:{toolColor[g.key.split(':')[0]]}"></i>{/if}
                {label(g)}
              </th>
              <td class="num opt">{fmtCompact(prompt(k))}</td>
              <td class="num opt3">{fmtCompact(k.cache_read)}</td>
              <td class="num opt3">{fmtCompact(k.cache_write)}</td>
              <td class="num"><BarValue pct={h} tone="teal" text={fmtPct(h, 1)} /></td>
              <td class="num opt2">{reuse(g.totals) !== null ? `${fmtDec(reuse(g.totals) ?? 0, 1)}×` : '—'}</td>
              <td class="num" class:neg={g.totals.cache_savings_usd < 0}>{g.totals.unpriced_events === g.totals.events ? '—' : fmtMoney(g.totals.cache_savings_usd)}</td>
              <td class="row-more">
                <RowMore
                  title={label(g)}
                  items={[
                    { col: 'prompt', label: t('cache.promptTokens'), value: fmtCompact(prompt(k)) },
                    { col: 'read', label: t('metric.cacheRead'), value: fmtCompact(k.cache_read) },
                    { col: 'write', label: t('metric.cacheWrite'), value: fmtCompact(k.cache_write) },
                    { col: 'reuse', label: t('cache.reuse'), value: reuse(g.totals) !== null ? `${fmtDec(reuse(g.totals) ?? 0, 1)}×` : '—' },
                  ]}
                />
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </section>
{/if}

<style>
  /* the same line as the one on the Limits page */
  .auto-link {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 10px 16px;
    padding: 12px 16px;
    margin-bottom: 16px;
    color: var(--ink-2);
  }
  .txt {
    padding: 2px 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    font-weight: 520;
    color: var(--ink-2);
    white-space: nowrap;
    text-decoration: underline;
    text-decoration-color: transparent;
    text-underline-offset: 3px;
    transition:
      color var(--dur) var(--ease),
      text-decoration-color var(--dur) var(--ease);
  }
  .txt:hover {
    color: var(--ink);
    text-decoration-color: var(--hairline-strong);
  }
  section {
    margin-bottom: 16px;
  }
  h2 {
    margin-bottom: 12px;
  }
  .tiles {
    display: grid;
    grid-template-columns: 1.3fr 1fr 1fr 1fr;
    gap: 24px;
  }
  .tiles > :global(*) {
    min-width: 0;
  }
  @container main (max-width: 940px) {
    .tiles {
      grid-template-columns: 1fr 1fr;
    }
  }
  .grid2 {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr);
    gap: 24px;
  }
  .split {
    margin-top: 20px;
    padding-top: 18px;
    border-top: 0.5px solid var(--hairline);
  }
  .part {
    min-width: 0;
  }
  @container main (max-width: 940px) {
    .grid2 {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .mixbar {
    display: flex;
    gap: 2px;
    height: 14px;
    border-radius: 5px;
    overflow: hidden;
    margin: 4px 0 14px;
  }
  .mixbar span {
    min-width: 0;
  }
  .legend {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  .legend td {
    padding: 6px 0;
    white-space: nowrap;
  }
  .legend td.num {
    padding-left: 18px;
    width: 1%;
  }
  .legend td:first-child {
    width: 18px;
  }
  .legend .name {
    color: var(--ink-2);
  }
  .legend .sum td {
    padding-top: 8px;
  }
  .legend .sum td + td {
    border-top: 0.5px solid var(--hairline);
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
    padding-left: 12px;
  }
  .table-card {
    padding: 0;
  }
  .th {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding: 18px 20px 10px;
  }
  .th h2 {
    margin: 0;
  }
  .spacer {
    flex: 1;
  }
  /* the card no longer clips, so the scrolling table keeps its rounded bottom corners itself */
  .scroll {
    overflow-x: auto;
    border-radius: 0 0 var(--radius) var(--radius);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  .table-card th,
  .table-card td {
    padding: 10px 14px;
    text-align: left;
    border-top: 0.5px solid var(--hairline);
    white-space: nowrap;
  }
  .table-card th:first-child,
  .table-card td:first-child {
    padding-left: 20px;
  }
  .table-card th:last-child,
  .table-card td:last-child {
    padding-right: 20px;
  }
  .table-card .num {
    text-align: right;
  }
  thead th {
    color: var(--ink-2);
    font-weight: 500;
    font-size: 12px;
    white-space: normal;
    vertical-align: bottom;
  }
  tbody th {
    font-weight: 500;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  tbody th .swatch {
    margin-right: 6px;
  }
  .neg {
    color: var(--bad-ink);
  }
  @container main (max-width: 1040px) {
    .table-card th,
    .table-card td {
      padding-left: 10px;
      padding-right: 10px;
    }
    tbody th {
      max-width: 180px;
    }
  }
  /* a narrow page drops the prompt total, the sum of the parts beside it, then the reuse */
  @container main (max-width: 960px) {
    .opt {
      display: none;
    }
  }
  @container main (max-width: 860px) {
    .opt2 {
      display: none;
    }
  }
  /* narrower than the smallest window, as in a side panel, the read and written tokens go; the summary above has them */
  @container main (max-width: 720px) {
    .opt3 {
      display: none;
    }
  }
  /* the button that shows what a row has dropped, from the first step on */
  .table-card th.row-more,
  .table-card td.row-more {
    display: none;
    width: 26px;
    padding-left: 0;
    padding-right: 14px;
  }
  @container main (max-width: 960px) {
    .table-card th.row-more,
    .table-card td.row-more {
      display: table-cell;
    }
  }
  /* while the details button is hidden, the column before it is the last one and keeps the card's inset */
  @container main not (max-width: 960px) {
    .table-card :is(th, td):has(+ .row-more) {
      padding-right: 20px;
    }
  }
</style>
