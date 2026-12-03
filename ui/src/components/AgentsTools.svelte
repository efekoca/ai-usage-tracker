<script lang="ts">
  import { fitColumns } from '../lib/fit'
  import { api, type AgentsTools, type Tool, type ToolRow } from '../lib/api'
  import { app, latest, toolColor } from '../lib/store.svelte'
  import { agentLabel, fmtCompact, fmtInt, fmtMoney, fmtPct, has, t, toolLabel } from '../lib/i18n.svelte'
  import Select from './Select.svelte'
  import Icon from './Icon.svelte'
  import Explain from './Explain.svelte'
  import BarValue from './BarValue.svelte'
  import RowMore from './RowMore.svelte'

  let data = $state<AgentsTools | null>(null)
  let failed = $state('')
  $effect(() => {
    void app.tick
    return latest(
      () => api.agentsTools($state.snapshot(app.period), $state.snapshot(app.filter)),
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

  let agentTool: 'all' | Tool = $state('all')
  const tools = $derived([...new Set((data?.agents ?? []).map((a) => a.tool))] as Tool[])
  const agentPick = $derived(agentTool !== 'all' && tools.includes(agentTool) ? agentTool : 'all')
  const agentRows = $derived((data?.agents ?? []).filter((a) => agentPick === 'all' || a.tool === agentPick))
  function shareOf(tool: Tool, cost: number, tokens: number) {
    const rows = (data?.agents ?? []).filter((a) => a.tool === tool)
    const c = rows.reduce((s, a) => s + a.totals.cost_usd, 0)
    if (c > 0) return cost / c
    const n = rows.reduce((s, a) => s + a.totals.total_tokens, 0)
    return n > 0 ? tokens / n : 0
  }
  const hasSubagents = $derived(agentRows.some((a) => a.agent !== null))

  let which: 'all' | Tool = $state('all')
  let showAll = $state(false)
  const toolTools = $derived([...new Set((data?.tools ?? []).map((x) => x.tool))] as Tool[])
  // a tool the new period no longer has falls back to all, which the control then shows
  const pick = $derived(which !== 'all' && toolTools.includes(which) ? which : 'all')
  const rows = $derived((data?.tools ?? []).filter((x) => pick === 'all' || x.tool === pick))
  const totalCalls = $derived(rows.reduce((s, x) => s + x.calls, 0))
  const visible = $derived(showAll ? rows : rows.slice(0, 15))

  function toolName(r: ToolRow): { main: string; sub: string } {
    const mcp = r.name.match(/^mcp__(.+?)__(.+)$/)
    if (mcp) return { main: mcp[2], sub: t('tools.mcp', { server: mcp[1].replaceAll('_', ' ') }) }
    if (has(`tools.${r.tool}.${r.name}`)) return { main: t(`tools.${r.tool}.${r.name}`), sub: r.name }
    return { main: r.name, sub: '' }
  }
  // a name two tools share also shows the tool's name, so the color is not the only difference
  const shared = $derived.by(() => {
    const by = new Map<string, Set<Tool>>()
    for (const r of rows) {
      const main = toolName(r).main
      by.set(main, (by.get(main) ?? new Set<Tool>()).add(r.tool))
    }
    return new Set([...by].filter(([, tools]) => tools.size > 1).map(([main]) => main))
  })
</script>

{#if data}
  <div class="grid2">
    <section class="card table-card">
      <div class="pad head">
        <h2>{t('agents.title')} <Explain text={t('agents.lead')} /></h2>
        {#if tools.length > 1}
          {@const choices = [{ value: 'all', label: t('tools.all') }, ...tools.map((x) => ({ value: x, label: toolLabel(x) }))]}
          <Select label="{t('agents.title')}: {t('common.tool')}" prefix={t('common.tool')} value={agentPick} onchange={(v) => (agentTool = v as typeof agentTool)} options={choices} />
        {/if}
      </div>
      {#if !hasSubagents}
        <p class="muted pad empty">{t('agents.none')}</p>
      {/if}
      {#if agentRows.length}
        <div class="scroll" use:fitColumns={['opt2', 'opt', 'opt3']}>
          <table class="agent-table" class:has-tool={agentPick === 'all' && tools.length > 1}>
            <thead>
              <tr>
                <th scope="col">{t('agents.col.agent')}</th>
                {#if agentPick === 'all' && tools.length > 1}<th scope="col" class="opt2" data-col="tool">{t('common.tool')}</th>{/if}
                <th scope="col" class="num">{t('agents.col.runs')}</th>
                <th scope="col" class="num opt" data-col="requests">{t('agents.col.requests')}</th>
                <th scope="col" class="num">{t('metric.tokens')}</th>
                <th scope="col" class="num" title={t('metric.apiEq')}>{t('metric.cost')}</th>
                <th scope="col" class="num opt3" data-col="share" title={t('agents.shareHelp')}>{t('agents.col.share')}</th>
                <th scope="col" class="row-more"><span class="sr-only">{t('table.more')}</span></th>
              </tr>
            </thead>
            <tbody>
              {#each agentRows as a (`${a.tool}:${a.agent ?? ''}`)}
                {@const share = shareOf(a.tool, a.totals.cost_usd, a.totals.total_tokens)}
                {@const noShare = a.totals.unpriced_events === a.totals.events && a.totals.events > 0 && data.agents.some((x) => x.tool === a.tool && x.totals.cost_usd > 0)}
                <tr>
                  <th scope="row" class:main={a.agent === null}>
                    <span class="tname"><i class="dot" style="background:{toolColor[a.tool]}" title={toolLabel(a.tool)}></i><span class="clip" title={agentLabel(a.agent)}>{agentLabel(a.agent)}</span></span>
                  </th>
                  {#if agentPick === 'all' && tools.length > 1}<td class="subtle small opt2">{toolLabel(a.tool)}</td>{/if}
                  <td class="num">{a.agent === null ? '—' : fmtInt(a.runs)}</td>
                  <td class="num opt">{fmtInt(a.totals.events)}</td>
                  <td class="num">{fmtCompact(a.totals.total_tokens)}</td>
                  <td class="num">
                    {#if a.totals.unpriced_events === a.totals.events}<span class="unpriced" title={t('settings.pricing.noPrice')}><Icon name="warning" size={13} /> —</span>{:else}{fmtMoney(a.totals.cost_usd)}{/if}
                  </td>
                  {#if noShare}
                    <td class="num subtle opt3" title={t('settings.pricing.noPrice')}>—</td>
                  {:else}
                    <td class="num opt3"><BarValue pct={share * 100} text={fmtPct(share * 100, 1)} /></td>
                  {/if}
                  <td class="row-more">
                    <RowMore
                      title={agentLabel(a.agent)}
                      sub={agentPick === 'all' && tools.length > 1 ? toolLabel(a.tool) : ''}
                      items={[
                        { col: 'tool', label: t('common.tool'), value: toolLabel(a.tool) },
                        { col: 'requests', label: t('agents.col.requests'), value: fmtInt(a.totals.events) },
                        { col: 'share', label: t('agents.col.share'), value: noShare ? '—' : fmtPct(share * 100, 1) },
                      ]}
                    />
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>

    <section class="card table-card">
      <div class="pad head top">
        <div>
          <h2>
            {t('tools.title')}
            <Explain>
              <p>{t('tools.errorsHelp')}</p>
              {#if toolTools.includes('codex')}<p>{t('tools.codexNote')}</p>{/if}
            </Explain>
          </h2>
          <p class="subtle small lead">{t('tools.lead')}</p>
        </div>
        {#if toolTools.length > 1}
          {@const choices = [{ value: 'all', label: t('tools.all') }, ...toolTools.map((x) => ({ value: x, label: toolLabel(x) }))]}
          <Select label="{t('tools.title')}: {t('common.tool')}" prefix={t('common.tool')} value={pick} onchange={(v) => (which = v as typeof which)} options={choices} />
        {/if}
      </div>
      {#if rows.length === 0}
        <p class="muted pad empty">{t('tools.none')}</p>
      {:else}
        <div class="scroll" use:fitColumns={['opt4', 'opt5']}>
          <table class="tool-table">
            <thead>
              <tr>
                <th scope="col">{t('tools.col.tool')}</th>
                <th scope="col" class="num">{t('tools.col.calls')}</th>
                <th scope="col" class="num opt5" data-col="share">{t('tools.col.share')}</th>
                <th scope="col" class="num" title={t('tools.errorsHelp')}>{t('tools.col.errors')}</th>
                <th scope="col" class="num opt4" data-col="sub">{t('tools.col.sub')}</th>
                <th scope="col" class="row-more"><span class="sr-only">{t('table.more')}</span></th>
              </tr>
            </thead>
            <tbody>
              {#each visible as r (r.tool + r.name)}
                {@const n = toolName(r)}
                <tr>
                  <th scope="row">
                    <span class="tname"><i class="dot" style="background:{toolColor[r.tool]}" title={toolLabel(r.tool)}></i><span class="clip" title={n.main}>{n.main}</span></span>
                    {#if shared.has(n.main)}<span class="subtle small sub">{toolLabel(r.tool)}</span>{/if}
                    {#if n.sub}<span class="subtle small sub">{n.sub}</span>{/if}
                  </th>
                  <td class="num">{fmtInt(r.calls)}</td>
                  <td class="num opt5"><BarValue pct={(r.calls / Math.max(1, totalCalls)) * 100} text={fmtPct((r.calls / Math.max(1, totalCalls)) * 100, 1)} /></td>
                  <td class="num">
                    {#if r.known === 0}<span class="subtle small" title={t('tools.errorsHelp')}>{t('tools.noOutcome')}</span>{:else}{fmtPct((r.failed / r.known) * 100, 1)} <span class="subtle small">({fmtInt(r.failed)})</span>{/if}
                  </td>
                  <td class="num opt4">{r.by_subagents ? fmtInt(r.by_subagents) : '—'}</td>
                  <td class="row-more">
                    <RowMore
                      title={n.main}
                      sub={n.sub ?? ''}
                      items={[
                        { col: 'share', label: t('tools.col.share'), value: fmtPct((r.calls / Math.max(1, totalCalls)) * 100, 1) },
                        { col: 'sub', label: t('tools.col.sub'), value: r.by_subagents ? fmtInt(r.by_subagents) : '—' },
                      ]}
                    />
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
        <div class="pad foot">
          {#if rows.length > 15}
            <button class="btn ghost small" onclick={() => (showAll = !showAll)}>{showAll ? t('tools.showLess') : t('tools.showAll', { n: rows.length })}</button>
          {/if}
          <span class="subtle small">{t('tools.total', { n: fmtInt(totalCalls) })}</span>
        </div>
        {#if data.filtered_by_session}<p class="subtle small pad note">{t('tools.bySession')}</p>{/if}
      {/if}
    </section>
  </div>
{:else if failed}
  <div class="banner error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
{/if}

<style>
  .grid2 {
    display: grid;
    grid-template-columns: 1fr;
    gap: 16px;
    margin-bottom: 16px;
  }
  .table-card {
    padding: 6px 0;
    min-width: 0;
  }
  /* only the table scrolls sideways; the card's heading and its controls stay put */
  .scroll {
    overflow-x: auto;
  }
  .pad {
    padding: 10px 20px 0;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px 12px;
    flex-wrap: wrap;
    padding-bottom: 6px;
  }
  .head h2 {
    margin: 0;
  }
  .head.top {
    align-items: flex-start;
  }
  .lead {
    margin: 4px 0 8px;
    max-width: 560px;
  }
  .empty {
    padding-bottom: 12px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  th,
  td {
    padding: 7px 12px;
    text-align: left;
    border-bottom: 0.5px solid var(--hairline);
    white-space: nowrap;
  }
  thead th {
    color: var(--ink-2);
    font-weight: 500;
    font-size: 12px;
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
  /* a tool's maker and server go below its name when the column is narrow */
  tbody th {
    font-weight: 500;
    white-space: normal;
  }
  tbody:last-child tr:last-child > * {
    border-bottom: 0;
  }
  tbody th.main {
    font-weight: 600;
  }
  .dot {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    margin-right: 7px;
    vertical-align: 1px;
  }
  .tname {
    display: inline-flex;
    align-items: center;
  }
  .clip {
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @container main (max-width: 900px) {
    .clip {
      max-width: 170px;
    }
  }
  /* a narrow page drops the request count instead of scrolling sideways */
  @container main (max-width: 820px) {
    .opt {
      display: none;
    }
  }
  /* narrower than the smallest window, as in a side panel: the tool, which the dot already shows, then the share and the subagents' calls */
  @container main (max-width: 830px) {
    .opt2 {
      display: none;
    }
    .clip {
      max-width: 120px;
    }
  }
  @container main (max-width: 640px) {
    .opt3 {
      display: none;
    }
  }
  @container main (max-width: 680px) {
    .opt4 {
      display: none;
    }
  }
  @container main (max-width: 600px) {
    .opt5 {
      display: none;
    }
  }
  .sub {
    margin-left: 6px;
    white-space: nowrap;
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
  .foot {
    display: flex;
    align-items: center;
    gap: 12px;
    padding-bottom: 4px;
  }
  .note {
    padding-bottom: 10px;
    white-space: normal;
    max-width: 640px;
  }
  /* the button that shows what a row has dropped, from each table's first step on */
  .table-card th.row-more,
  .table-card td.row-more {
    display: none;
    width: 26px;
    padding-left: 0;
    padding-right: 14px;
  }
  /* from where the tool column goes, or the request count when there is no tool column */
  @container main (max-width: 830px) {
    .table-card .agent-table.has-tool .row-more {
      display: table-cell;
    }
  }
  @container main (max-width: 820px) {
    .table-card .agent-table .row-more {
      display: table-cell;
    }
  }
  @container main (max-width: 680px) {
    .table-card .tool-table .row-more {
      display: table-cell;
    }
  }
  /* while the details button is hidden, the column before it is the last one and keeps the card's inset */
  @container main not (max-width: 830px) {
    .table-card .agent-table.has-tool :is(th, td):has(+ .row-more) {
      padding-right: 20px;
    }
  }
  @container main not (max-width: 820px) {
    .table-card .agent-table:not(.has-tool) :is(th, td):has(+ .row-more) {
      padding-right: 20px;
    }
  }
  @container main not (max-width: 680px) {
    .table-card .tool-table :is(th, td):has(+ .row-more) {
      padding-right: 20px;
    }
  }
</style>
