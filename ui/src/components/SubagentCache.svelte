<script lang="ts">
  import { fitColumns } from '../lib/fit'
  import { api, type PromptShare, type SubagentCache, type Tokens, type Totals } from '../lib/api'
  import { app, latest, toolColor } from '../lib/store.svelte'
  import { agentLabel, fmtCompact, fmtDec, fmtInt, fmtMoney, fmtPct, t, toolLabel } from '../lib/i18n.svelte'
  import StatTile from './StatTile.svelte'
  import Explain from './Explain.svelte'
  import BarValue from './BarValue.svelte'
  import RowMore from './RowMore.svelte'
  import Icon from './Icon.svelte'

  let data = $state<SubagentCache | null>(null)
  let failed = $state('')
  let compareOpen = $state(false)
  $effect(() => {
    void app.tick
    return latest(
      () => api.subagentCache($state.snapshot(app.period), $state.snapshot(app.filter)),
      (d) => {
        data = d
        failed = ''
      },
      (e) => {
        data = null
        failed = String(e)
      },
    )
  })

  const prompt = (k: Tokens) => k.input + k.cache_read + k.cache_write
  const hit = (k: Tokens) => (prompt(k) > 0 ? (k.cache_read / prompt(k)) * 100 : null)
  const shareHit = (s: PromptShare) => (s.prompt > 0 ? (s.cache_read / s.prompt) * 100 : null)
  const reuse = (x: Totals) => (x.cache_write_with_reads > 0 ? x.cache_read_with_writes / x.cache_write_with_reads : null)
  const oneHour = (k: Tokens) => (k.cache_write > 0 ? (k.cache_write_1h / k.cache_write) * 100 : null)
  const priced = (x: Totals) => x.events > 0 && x.unpriced_events < x.events
  const pct = (v: number | null, digits = 1) => (v === null ? '—' : fmtPct(v, digits))
  const times = (v: number | null) => (v === null ? '—' : `${fmtDec(v, 1)}×`)

  const used = $derived(!!data && data.subagents.events > 0)
  const mainHit = $derived(data ? hit(data.main.tokens) : null)
  const subHit = $derived(data ? hit(data.subagents.tokens) : null)
  const writeCost = $derived(data ? data.main.cost.cache_write + data.subagents.cost.cache_write : 0)
  const writeShare = $derived(data && writeCost > 0 ? (data.subagents.cost.cache_write / writeCost) * 100 : null)
  const perRun = $derived(data && data.runs > 0 ? data.subagents.events / data.runs : null)
  const writePerRun = $derived(data && data.runs > 0 ? data.subagents.tokens.cache_write / data.runs : null)
  const multiTool = $derived(new Set((data?.rows ?? []).map((r) => r.tool)).size > 1)
</script>

{#if failed}
  <div class="banner error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
{:else if data}
  <section class="card intro">
    <header>
      <h2>{t('subcache.title')} <Explain text={t('subcache.method')} /></h2>
      <p class="subtle small lead">{t('subcache.lead')}</p>
    </header>

    {#if !used}
      <p class="muted empty">{t('subcache.none')}</p>
    {:else}
      <div class="tiles">
        <StatTile label={t('subcache.subHit')} hint={t('cache.hitRate.help')} value={pct(subHit)} current={subHit} previous={shareHit(data.previous_subagents)} points />
        <StatTile label={t('subcache.mainHit')} hint={t('cache.hitRate.help')} value={pct(mainHit)} current={mainHit} previous={shareHit(data.previous_main)} points />
        <StatTile label={t('subcache.writeShare')} hint={t('subcache.writeShare.help')} value={priced(data.subagents) && (data.main.events === 0 || priced(data.main)) ? pct(writeShare) : '—'}>
          {#if priced(data.subagents)}<span class="subtle">{fmtMoney(data.subagents.cost.cache_write)}</span>{/if}
        </StatTile>
        <StatTile label={t('subcache.runs')} value={fmtInt(data.runs)}>
          <span class="subtle">{t('subcache.runsIn', { n: fmtInt(data.sessions) })}</span>
        </StatTile>
      </div>

      <details class="more" bind:open={compareOpen}>
        <summary>
          <span class="more-title">{t('subcache.compare')}</span>
          <span class="more-hint">{t(compareOpen ? 'subcache.compareHide' : 'subcache.compareShow')}</span>
          <span class="chev" class:up={compareOpen} aria-hidden="true"><Icon name="chevron" size={12} /></span>
        </summary>
        <div class="details-body">
          <div class="scroll">
            <table class="compare">
              <thead>
                <tr>
                  <th scope="col"><span class="sr">{t('subcache.metric')}</span></th>
                  <th scope="col" class="num">{t('agent.main')}</th>
                  <th scope="col" class="num">{t('agents.title')}</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <th scope="row" title={t('cache.hitRate.help')}>{t('cache.hitRate')}</th>
                  <td class="num"><BarValue pct={mainHit ?? 0} tone="teal" text={pct(mainHit)} /></td>
                  <td class="num"><BarValue pct={subHit ?? 0} tone="teal" text={pct(subHit)} /></td>
                </tr>
                <tr>
                  <th scope="row" title={t('cache.reuse.help')}>{t('cache.reuse')}</th>
                  <td class="num">{times(reuse(data.main))}</td>
                  <td class="num">{times(reuse(data.subagents))}</td>
                </tr>
                <tr>
                  <th scope="row">{t('cache.promptTokens')}</th>
                  <td class="num">{fmtCompact(prompt(data.main.tokens))}</td>
                  <td class="num">{fmtCompact(prompt(data.subagents.tokens))}</td>
                </tr>
                <tr>
                  <th scope="row">{t('metric.cacheWrite')}</th>
                  <td class="num">{fmtCompact(data.main.tokens.cache_write)}</td>
                  <td class="num">{fmtCompact(data.subagents.tokens.cache_write)}</td>
                </tr>
                <tr>
                  <th scope="row">{t('subcache.row.write1h')}</th>
                  <td class="num">{pct(oneHour(data.main.tokens), 0)}</td>
                  <td class="num">{pct(oneHour(data.subagents.tokens), 0)}</td>
                </tr>
                <tr>
                  <th scope="row">{t('subcache.row.writeCost')}</th>
                  <td class="num">{priced(data.main) ? fmtMoney(data.main.cost.cache_write) : '—'}</td>
                  <td class="num">{priced(data.subagents) ? fmtMoney(data.subagents.cost.cache_write) : '—'}</td>
                </tr>
                <tr>
                  <th scope="row" title={t('cache.savings.help')}>{t('cache.savings')}</th>
                  <td class="num" class:neg={data.main.cache_savings_usd < 0}>{priced(data.main) ? fmtMoney(data.main.cache_savings_usd) : '—'}</td>
                  <td class="num" class:neg={data.subagents.cache_savings_usd < 0}>{priced(data.subagents) ? fmtMoney(data.subagents.cache_savings_usd) : '—'}</td>
                </tr>
                <tr>
                  <th scope="row">{t('subcache.row.perRun')}</th>
                  <td class="num subtle">—</td>
                  <td class="num">{perRun === null ? '—' : fmtDec(perRun, 1)}</td>
                </tr>
                <tr>
                  <th scope="row">{t('subcache.row.writePerRun')}</th>
                  <td class="num subtle">—</td>
                  <td class="num">{writePerRun === null ? '—' : fmtCompact(writePerRun)}</td>
                </tr>
              </tbody>
            </table>
          </div>

          <h3>{t('subcache.byAgent')}</h3>
          <div class="scroll" use:fitColumns>
            <table class="agents">
              <thead>
                <tr>
                  <th scope="col">{t('agents.col.agent')}</th>
                  <th scope="col" class="num opt3" data-col="runs" title={t('subcache.perRunHelp')}>{t('agents.col.runs')}</th>
                  <th scope="col" class="num opt" data-col="prompt">{t('cache.promptTokens')}</th>
                  <th scope="col" class="num">{t('subcache.hit')}</th>
                  <th scope="col" class="num opt2" data-col="first" title={t('subcache.col.first.help')}>{t('subcache.col.first')}</th>
                  <th scope="col" class="num opt" data-col="reuse" title={t('cache.reuse.help')}>{t('cache.reuse')}</th>
                  <th scope="col" class="num" title={t('subcache.perRunHelp')}>{t('subcache.row.writeCost')}</th>
                  <th scope="col" class="row-more"><span class="sr">{t('table.more')}</span></th>
                </tr>
              </thead>
              <tbody>
                {#each data.rows as r (`${r.tool}:${r.agent ?? ''}`)}
                  {@const h = hit(r.totals.tokens)}
                  {@const sub = r.agent !== null && r.runs > 0}
                  <tr>
                    <th scope="row" class:main={r.agent === null}>
                      <span class="tname"><i class="dot" style="background:{toolColor[r.tool]}" title={toolLabel(r.tool)}></i><span class="clip" title={agentLabel(r.agent)}>{agentLabel(r.agent)}</span></span>
                      {#if multiTool}<span class="sub tool">{toolLabel(r.tool)}</span>{/if}
                    </th>
                    <td class="num opt3">
                      {#if sub}
                        <span class="v">{fmtInt(r.runs)}</span>
                        <span class="sub">{t('subcache.reqPerRun', { n: fmtDec(r.totals.events / r.runs, 1) })}</span>
                      {:else}<span class="subtle">—</span>{/if}
                    </td>
                    <td class="num opt">{fmtCompact(prompt(r.totals.tokens))}</td>
                    <td class="num"><BarValue pct={h ?? 0} tone="teal" text={pct(h)} /></td>
                    <td class="num opt2">{#if sub}{pct(shareHit(r.first))}{:else}<span class="subtle">—</span>{/if}</td>
                    <td class="num opt">{times(reuse(r.totals))}</td>
                    <td class="num">
                      <span class="v">{priced(r.totals) ? fmtMoney(r.totals.cost.cache_write) : '—'}</span>
                      {#if sub}<span class="sub">{t('subcache.writePerRun', { n: fmtCompact(r.totals.tokens.cache_write / r.runs) })}</span>{/if}
                    </td>
                    <td class="row-more">
                      <RowMore
                        title={agentLabel(r.agent)}
                        sub={multiTool ? toolLabel(r.tool) : ''}
                        items={[
                          { col: 'runs', label: t('agents.col.runs'), value: sub ? fmtInt(r.runs) : '—', extra: sub ? t('subcache.reqPerRun', { n: fmtDec(r.totals.events / r.runs, 1) }) : '' },
                          { col: 'prompt', label: t('cache.promptTokens'), value: fmtCompact(prompt(r.totals.tokens)) },
                          { col: 'first', label: t('subcache.col.first'), value: sub ? pct(shareHit(r.first)) : '—' },
                          { col: 'reuse', label: t('cache.reuse'), value: times(reuse(r.totals)) },
                        ]}
                      />
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>
      </details>
    {/if}
  </section>
{/if}

<style>
  .banner {
    margin-bottom: 16px;
  }
  section {
    margin-bottom: 16px;
  }
  h2 {
    margin: 0;
  }
  h3 {
    margin: 18px 0 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink-2);
  }
  .intro header {
    margin-bottom: 16px;
  }
  .lead {
    margin: 6px 0 0;
    max-width: 760px;
    line-height: 1.5;
  }
  .empty {
    margin: 0;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 24px;
    padding-top: 16px;
    border-top: 0.5px solid var(--hairline);
  }
  @container main (max-width: 940px) {
    .tiles {
      grid-template-columns: 1fr 1fr;
    }
  }
  .more {
    margin-top: 16px;
    padding-top: 12px;
    border-top: 0.5px solid var(--hairline);
  }
  /* a row that opens like the app's other folds, with its own arrow instead of the browser's triangle */
  .more summary {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
    margin: 0 -8px;
    border-radius: 8px;
    list-style: none;
    cursor: default;
    transition: background var(--dur) var(--ease);
  }
  .more summary::-webkit-details-marker {
    display: none;
  }
  .more summary:hover {
    background: var(--surface-hover);
  }
  .more-title {
    flex: 1;
    min-width: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink);
  }
  .more-hint {
    font-size: 12px;
    color: var(--ink-3);
  }
  .chev {
    display: inline-flex;
    color: var(--ink-3);
    transform: rotate(90deg);
    transition: transform var(--dur) var(--ease);
  }
  .chev.up {
    transform: rotate(-90deg);
  }
  .details-body {
    margin-top: 12px;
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
    text-align: left;
    border-top: 0.5px solid var(--hairline);
    white-space: nowrap;
    vertical-align: middle;
  }
  thead th {
    border-top: 0;
    color: var(--ink-2);
    font-weight: 500;
    font-size: 12px;
  }
  tbody th {
    font-weight: 500;
  }
  tbody th.main {
    font-weight: 600;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .tname {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
  }
  .clip {
    max-width: 200px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* a narrow page drops each agent's prompt total and reuse, both in the comparison above, instead of scrolling sideways */
  @container main (max-width: 1060px) {
    .agents .opt {
      display: none;
    }
    .clip {
      max-width: 170px;
    }
  }
  @container main (max-width: 860px) {
    .clip {
      max-width: 150px;
    }
  }
  /* narrower than the smallest window, as in a side panel: the first request's hit rate, then the runs */
  @container main (max-width: 820px) {
    .agents .opt2 {
      display: none;
    }
  }
  @container main (max-width: 690px) {
    .agents .opt3 {
      display: none;
    }
    .clip {
      max-width: 120px;
    }
  }
  .v {
    display: block;
  }
  .sub {
    display: block;
    font-size: 11.5px;
    color: var(--ink-3);
  }
  /* the tool sits under the agent's name, in line with it, so the eight figures fit a normal window */
  .sub.tool {
    padding-left: 15px;
    font-weight: 400;
  }
  .neg {
    color: var(--bad-ink);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  /* the button that shows what a row has dropped, from the first step on */
  .agents th.row-more,
  .agents td.row-more {
    display: none;
    width: 26px;
    padding-left: 0;
    padding-right: 4px;
  }
  @container main (max-width: 1060px) {
    .agents th.row-more,
    .agents td.row-more {
      display: table-cell;
    }
  }
</style>
