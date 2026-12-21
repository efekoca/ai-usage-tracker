<script lang="ts">
  import { fitColumns } from '../lib/fit'
  import { app, toolColor } from '../lib/store.svelte'
  import { clientLabel, fmtCompact, fmtMoney, fmtPct, t, toolLabel } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import BarList from '../components/charts/BarList.svelte'
  import Composition from '../components/charts/Composition.svelte'
  import HourHeatmap from '../components/charts/HourHeatmap.svelte'
  import Icon from '../components/Icon.svelte'
  import CompareModels from '../components/CompareModels.svelte'
  import BarValue from '../components/BarValue.svelte'
  import RowMore from '../components/RowMore.svelte'
  import AgentsTools from '../components/AgentsTools.svelte'
  import EmptyState from '../components/EmptyState.svelte'

  let metric: 'tokens' | 'cost' = $state(app.settings?.primary_metric ?? 'tokens')
  const r = $derived(app.report)
  const fmt = $derived(metric === 'tokens' ? fmtCompact : (v: number) => fmtMoney(v))
  const total = $derived(Math.max(1e-9, metric === 'tokens' ? (r?.totals.total_tokens ?? 0) : (r?.totals.cost_usd ?? 0)))
  // the report lists models by cost
  const models = $derived(metric === 'tokens' ? [...(r?.by_model ?? [])].sort((a, b) => b.totals.total_tokens - a.totals.total_tokens || a.key.localeCompare(b.key)) : (r?.by_model ?? []))
</script>

{#if !r}
  {#if app.loading}<p class="muted">{t('common.loading')}</p>{/if}
{:else if r.totals.events === 0}
  <EmptyState />
{:else}
  <div class="head">
    <Segmented label={t('chart.metric')} options={[{ value: 'tokens', label: t('metric.tokens') }, { value: 'cost', label: t('metric.cost') }]} bind:value={metric} />
  </div>

  <section class="card table-card">
    <h2 class="pad">{t('breakdown.models')}</h2>
    <div class="scroll" use:fitColumns>
      <table>
        <thead>
          <tr>
            <th scope="col">{t('common.model')}</th>
            <th scope="col" class="num opt2" data-col="input">{t('metric.input')}</th>
            <th scope="col" class="num opt2" data-col="output">{t('metric.output')}</th>
            <th scope="col" class="num opt" data-col="read">{t('metric.cacheRead')}</th>
            <th scope="col" class="num opt" data-col="write">{t('metric.cacheWrite')}</th>
            <th scope="col" class="num">{t('metric.apiEq')}</th>
            <th scope="col" class="num">{t('breakdown.share')}</th>
            <th scope="col" class="row-more"><span class="sr-only">{t('table.more')}</span></th>
          </tr>
        </thead>
        <tbody>
          {#each models as g (g.key)}
            {@const v = metric === 'tokens' ? g.totals.total_tokens : g.totals.cost_usd}
            <tr>
              <th scope="row" title={g.label}>{g.label}</th>
              <td class="num opt2">{fmtCompact(g.totals.tokens.input)}</td>
              <td class="num opt2">{fmtCompact(g.totals.tokens.output)}</td>
              <td class="num opt">{fmtCompact(g.totals.tokens.cache_read)}</td>
              <td class="num opt">{fmtCompact(g.totals.tokens.cache_write)}</td>
              <td class="num">
                {#if g.totals.unpriced_events > 0}
                  <span class="unpriced" title={t('settings.pricing.noPrice')}><Icon name="warning" size={13} /> —</span>
                {:else}
                  {fmtMoney(g.totals.cost_usd)}
                {/if}
              </td>
              {#if metric === 'cost' && g.totals.unpriced_events > 0}
                <td class="num subtle">—</td>
              {:else}
                <td class="num"><BarValue pct={(v / total) * 100} text={fmtPct((v / total) * 100, 1)} /></td>
              {/if}
              <td class="row-more">
                <RowMore
                  title={g.label}
                  items={[
                    { col: 'input', label: t('metric.input'), value: fmtCompact(g.totals.tokens.input) },
                    { col: 'output', label: t('metric.output'), value: fmtCompact(g.totals.tokens.output) },
                    { col: 'read', label: t('metric.cacheRead'), value: fmtCompact(g.totals.tokens.cache_read) },
                    { col: 'write', label: t('metric.cacheWrite'), value: fmtCompact(g.totals.tokens.cache_write) },
                  ]}
                />
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </section>

  <div class="grid2">
    <section class="card">
      <h2>{t('breakdown.tools')}</h2>
      <BarList
        ariaLabel={t('breakdown.tools')}
        items={r.by_client.map((g) => {
          const tool = g.key.split(':')[0]
          return { key: g.key, label: clientLabel(g.key, g.label), sub: toolLabel(tool), value: metric === 'tokens' ? g.totals.total_tokens : g.totals.cost_usd, color: toolColor[tool] }
        })}
        format={fmt}
      />
    </section>
    <section class="card">
      <h2>{t('breakdown.categories')}</h2>
      <Composition tokens={r.totals.tokens} />
      <table class="costs">
        <tbody>
          <tr><td>{t('metric.input')}</td><td class="num">{fmtMoney(r.totals.cost.input)}</td></tr>
          <tr><td>{t('metric.output')}</td><td class="num">{fmtMoney(r.totals.cost.output)}</td></tr>
          <tr><td>{t('metric.cacheRead')}</td><td class="num">{fmtMoney(r.totals.cost.cache_read)}</td></tr>
          <tr><td>{t('metric.cacheWrite')}</td><td class="num">{fmtMoney(r.totals.cost.cache_write)}</td></tr>
          {#if r.totals.cost.web_search > 0}<tr><td>{t('metric.webSearch')}</td><td class="num">{fmtMoney(r.totals.cost.web_search)}</td></tr>{/if}
          <tr class="sum"><td>{t('metric.apiEq')}</td><td class="num">{fmtMoney(r.totals.cost_usd)}</td></tr>
        </tbody>
      </table>
    </section>
  </div>

  <AgentsTools />

  <section class="card">
    <h2>{t('breakdown.hours')}</h2>
    <HourHeatmap
      grid={metric === 'cost' && r.heatmap_cost?.length ? r.heatmap_cost : r.heatmap}
      format={metric === 'cost' ? (v) => fmtMoney(v) : (v) => t('breakdown.hoursTokens', { v: fmtCompact(v) })}
      ariaLabel={t('breakdown.hours')}
      exportTitle={t('breakdown.hours')}
    />
  </section>

  <CompareModels />
{/if}

<style>
  .head {
    margin-bottom: 16px;
  }
  section {
    margin-bottom: 16px;
  }
  h2 {
    margin-bottom: 12px;
  }
  .pad {
    padding: 12px 20px 0;
  }
  .grid2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px;
  }
  @container main (max-width: 900px) {
    .grid2 {
      grid-template-columns: 1fr;
    }
  }
  .table-card {
    padding: 6px 0;
  }
  /* only the table scrolls sideways; the card's heading and its controls stay put */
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
    text-align: left;
    border-bottom: 0.5px solid var(--hairline);
    white-space: nowrap;
  }
  thead th {
    color: var(--ink-2);
    font-weight: 500;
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
  /* a long model id is cut short, so the figures keep their room */
  tbody th {
    font-weight: 500;
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  tbody tr:last-child td,
  tbody tr:last-child th {
    border-bottom: 0;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .unpriced {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    color: var(--ink-2);
  }
  .costs {
    margin-top: 14px;
  }
  .costs td {
    padding: 5px 0;
    color: var(--ink-2);
  }
  .costs .sum td {
    color: var(--ink);
    font-weight: 600;
  }
  @container main (max-width: 1040px) {
    th,
    td {
      padding-left: 8px;
      padding-right: 8px;
    }
  }
  /* narrower than the smallest window, as in a side panel, the cache columns go instead of scrolling sideways */
  @container main (max-width: 720px) {
    .opt {
      display: none;
    }
  }
  @container main (max-width: 600px) {
    .opt2 {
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
  @container main (max-width: 720px) {
    .table-card th.row-more,
    .table-card td.row-more {
      display: table-cell;
    }
  }
  /* while the details button is hidden, the column before it is the last one and keeps the card's inset */
  @container main not (max-width: 720px) {
    .table-card :is(th, td):has(+ .row-more) {
      padding-right: 20px;
    }
  }
</style>
