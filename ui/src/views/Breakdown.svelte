<script lang="ts">
  import { fitColumns } from '../lib/fit'
  import { effortParts, mainEfforts } from '../lib/effort'
  import { unfold } from '../lib/motion'
  import { rowToggles } from '../lib/scroll'
  import { app, toolColor } from '../lib/store.svelte'
  import { clientLabel, fmtCompact, fmtInt, fmtMoney, fmtPct, t, toolLabel } from '../lib/i18n.svelte'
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
  const efforts = $derived(new Map(models.map((g) => [g.key, effortParts(r?.by_effort ?? [], g.key, metric)])))
  const anyEffort = $derived([...efforts.values()].some((p) => p.length > 0))
  let open = $state<string | null>(null)
  let visibleW = $state(0)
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
    <div class="scroll" use:fitColumns bind:clientWidth={visibleW} style:--visible={visibleW ? `${visibleW}px` : undefined}>
      <table>
        <thead>
          <tr>
            {#if anyEffort}<th scope="col" class="toggle-col"><span class="sr-only">{t('effort.title')}</span></th>{/if}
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
            {@const parts = efforts.get(g.key) ?? []}
            {@const main = mainEfforts(parts)}
            {@const isOpen = parts.length > 0 && open === g.key}
            <tr class:toggles={parts.length > 0} class:open={isOpen} onclick={(e) => parts.length > 0 && rowToggles(e) && (open = isOpen ? null : g.key)}>
              {#if anyEffort}
                <td class="toggle-col">
                  {#if parts.length > 0}
                    <button class="btn ghost icon" aria-expanded={isOpen} aria-label={t('effort.toggle', { m: g.label })} onclick={() => (open = isOpen ? null : g.key)}>
                      <span class="chev" class:down={isOpen}><Icon name="chevron" size={13} /></span>
                    </button>
                  {/if}
                </td>
              {/if}
              <th scope="row" title={g.label}>
                {g.label}
                {#if main.length > 0}
                  <span class="main-efforts" title={t(`effort.mainHelp.${metric}`)}>{main.map((e) => t('effort.mainShare', { e: e.effort, p: fmtPct(e.share) })).join(', ')}</span>
                {/if}
              </th>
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
            {#if isOpen}
              <tr class="detail">
                <td></td>
                <td colspan="8">
                  <div class="unfold" transition:unfold>
                    <div class="efforts">
                      <table aria-label={t('effort.toggle', { m: g.label })}>
                        <thead>
                          <tr>
                            <th scope="col">{t('effort.title')}</th>
                            <th scope="col" class="num">{t('sessions.requests')}</th>
                            <th scope="col" class="num">{t('metric.tokens')}</th>
                            <th scope="col" class="num">{t('metric.apiEq')}</th>
                            <th scope="col" class="num">{t('effort.share')}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {#each parts as p (p.effort)}
                            <tr>
                              <th scope="row" class:subtle={p.effort === null} title={p.effort === null ? t('effort.noneHelp') : undefined}>{p.effort ?? t('effort.none')}</th>
                              <td class="num">{fmtInt(p.group.totals.events)}</td>
                              <td class="num">{fmtCompact(p.group.totals.total_tokens)}</td>
                              <td class="num">{p.group.totals.unpriced_events > 0 ? '—' : fmtMoney(p.group.totals.cost_usd)}</td>
                              <td class="num">{#if p.share === null}—{:else}<BarValue pct={p.share} text={fmtPct(p.share, 1)} />{/if}</td>
                            </tr>
                          {/each}
                        </tbody>
                      </table>
                      {#if parts.length > 1}<p class="subtle note">{t('effort.note')}</p>{/if}
                    </div>
                  </div>
                </td>
              </tr>
            {/if}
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
  /* direct children only, so the last row leaves the lines of a table inside it alone */
  tbody > tr:last-child > :is(td, th) {
    border-bottom: 0;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .toggle-col {
    width: 34px;
  }
  .table-card th.toggle-col,
  .table-card td.toggle-col {
    padding-left: 13px;
    padding-right: 0;
  }
  .icon {
    width: 26px;
    height: 26px;
    padding: 0;
    justify-content: center;
  }
  .chev {
    display: inline-flex;
    transition: transform var(--dur) var(--ease);
  }
  .chev.down {
    transform: rotate(90deg);
  }
  /* wraps to the width the model's name and the other columns leave it, and never widens the table */
  .main-efforts {
    display: block;
    contain: inline-size;
    margin-top: 1px;
    font-size: 11.5px;
    font-weight: 400;
    white-space: normal;
    color: var(--ink-3);
  }
  /* while its details are still folding shut too, so no line or tint flashes back */
  tr.open > :is(td, th),
  tr.toggles:has(+ tr.detail) > :is(td, th) {
    border-bottom-color: transparent;
  }
  .toggles > :is(td, th) {
    transition: background-color 150ms var(--ease);
  }
  @media (hover: hover) and (pointer: fine) {
    tr.toggles:not(.open):not(:has(+ tr.detail)):hover > :is(td, th) {
      background: color-mix(in srgb, var(--ink) 2.5%, transparent);
    }
    tr.toggles:hover .toggle-col .btn {
      background: var(--surface-hover);
      color: var(--ink);
    }
  }
  .detail > td {
    background: var(--surface-hover, transparent);
    padding-top: 0;
    padding-bottom: 0;
  }
  .unfold {
    padding: 10px 0 14px;
  }
  /* the details keep to what is in view, less the arrow column and the cell's padding, and never widen the table */
  .efforts {
    position: sticky;
    left: 0;
    max-width: calc(var(--visible, 100%) - 39px - 30px);
    contain: inline-size;
    overflow-x: auto;
    border: 0.5px solid var(--hairline-strong);
    border-radius: 12px;
    background: var(--surface);
  }
  .table-card .efforts :is(th, td):first-child {
    padding-left: 14px;
  }
  .table-card .efforts :is(th, td):last-child {
    padding-right: 14px;
  }
  .note {
    margin: 0;
    padding: 8px 14px 10px;
    border-top: 0.5px solid var(--hairline);
    font-size: 12px;
    white-space: normal;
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
