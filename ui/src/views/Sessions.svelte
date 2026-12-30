<script lang="ts">
  import { fitColumns } from '../lib/fit'
  import { tick } from 'svelte'
  import { app, latest, toolColor } from '../lib/store.svelte'
  import { api, type SessionModel, type SessionRow, type Sessions } from '../lib/api'
  import { clientLabel, fmtCompact, fmtDateTime, fmtInt, fmtSpan, fmtMoney, fmtPct, lower, searchKey, t, toolLabel } from '../lib/i18n.svelte'
  import { rowToggles, scrollPageTo } from '../lib/scroll'
  import StatStrip from '../components/StatStrip.svelte'
  import StatCell from '../components/StatCell.svelte'
  import Icon from '../components/Icon.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Select from '../components/Select.svelte'
  import SessionTimeline from '../components/SessionTimeline.svelte'
  import Turns from '../components/Turns.svelte'
  import { unfold } from '../lib/motion'

  let data = $state<Sessions | null>(null)
  let failed = $state('')
  let loading = $state(true)
  $effect(() => {
    if (app.sessionsTab !== 'list') return
    void app.tick
    loading = true
    return latest(
      () => api.sessions($state.snapshot(app.period), $state.snapshot(app.filter)),
      (d) => {
        data = d
        failed = ''
        loading = false
      },
      (e) => {
        failed = String(e)
        loading = false
      },
    )
  })

  type Key = 'started' | 'duration' | 'requests' | 'tokens' | 'cost' | 'hit' | 'context'
  let sortKey = $state<Key>("started")
  let desc = $state(true)
  let query = $state('')
  let shown = $state(50)
  let open = $state<string | null>(null)
  let copied = $state<string | null>(null)
  let visibleW = $state(0)
  let list = $state<HTMLElement>()

  const effortText = (m: SessionModel) => {
    const known = m.efforts ?? []
    if (!known.some(([e]) => e !== null)) return ''
    const list = known.length === 1 ? known[0][0] : known.map(([e, n]) => t('effort.sessionPart', { e: e ?? lower(t('effort.none')), n: fmtInt(n) })).join(', ')
    return t('effort.session', { list: list ?? '' })
  }
  const prompt = (s: SessionRow) => s.totals.tokens.input + s.totals.tokens.cache_read + s.totals.tokens.cache_write
  const hit = (s: SessionRow) => (prompt(s) > 0 ? s.totals.tokens.cache_read / prompt(s) : 0)
  const dur = (s: SessionRow) => s.ended_ms - s.started_ms
  const value: Record<Key, (s: SessionRow) => number> = {
    started: (s) => s.started_ms,
    duration: dur,
    requests: (s) => s.totals.events,
    tokens: (s) => s.totals.total_tokens,
    cost: (s) => s.totals.cost_usd,
    hit,
    context: (s) => s.max_context,
  }
  const projectName = (s: SessionRow) => (s.hidden ? `${t('projects.hidden')}${s.project_id !== null ? ` #${s.project_id}` : ''}` : s.project || t('projects.noProject'))

  const rows = $derived.by(() => {
    const q = searchKey(query.trim())
    const list = (data?.sessions ?? []).filter(
      (s) =>
        !q ||
        searchKey(s.session_id).includes(q) ||
        (!s.hidden && searchKey(s.project).includes(q)) ||
        s.models.some((m) => searchKey(m.model).includes(q)),
    )
    const f = value[sortKey]
    return list.sort((a, b) => (desc ? f(b) - f(a) : f(a) - f(b)) || b.started_ms - a.started_ms)
  })
  $effect(() => {
    void query
    void sortKey
    shown = 50
  })
  $effect(() => {
    const key = app.openSession
    // the list of the period before a change may not have it yet
    if (!key || !data || loading) return
    const s = data.sessions.find((x) => x.tool + x.session_id === key)
    if (s) {
      app.sessionsTab = 'list'
      query = s.session_id
      open = key
      void tick().then(() => requestAnimationFrame(() => scrollPageTo(() => list)))
    }
    app.openSession = null
  })
  // a conversation asked for while this page was open but never shown is not opened on a later visit
  $effect(() => () => {
    app.openSession = null
  })

  const summary = $derived.by(() => {
    const list = data?.sessions ?? []
    const n = list.length
    // a session none of whose requests has a price cost an unknown amount, not nothing
    const priced = list.filter((s) => s.totals.unpriced_events < s.totals.events)
    const cost = priced.reduce((a, s) => a + s.totals.cost_usd, 0)
    const costliest = list.reduce<SessionRow | null>((a, s) => (!a || s.totals.cost_usd > a.totals.cost_usd ? s : a), null)
    const durations = list.map(dur).sort((a, b) => a - b)
    return {
      n,
      avgDuration: n ? durations.reduce((a, b) => a + b, 0) / n : 0,
      avgCost: priced.length ? cost / priced.length : null,
      costliest,
      maxContext: list.reduce((a, s) => Math.max(a, s.max_context), 0),
    }
  })

  function sortBy(k: Key) {
    if (sortKey === k) desc = !desc
    else {
      sortKey = k
      desc = true
    }
  }
  async function copy(id: string) {
    try {
      await navigator.clipboard.writeText(id)
      copied = id
      setTimeout(() => (copied = null), 1500)
    } catch {
      /* clipboard unavailable */
    }
  }
  type Drop = 'opt' | 'opt2' | 'opt3' | 'opt4' | 'opt5'
  // a narrow page drops the models, the cache hit rate, the request count, the largest context and the length in turn,
  // which a row's details still show; a sorted column stays, and in the smallest window the length makes way for it
  const dropOf = (k: Key | null, drop?: Drop) => {
    if (drop === 'opt') return drop
    if (drop && sortKey === k) return ''
    if (k === 'duration' && (sortKey === 'hit' || sortKey === 'requests')) return 'opt3'
    return drop ?? ''
  }
  // the right-most column in a narrow window, which keeps the card's inset: the cost, or the cache hit rate sorted by it
  // (sorted by the largest context, that column is the last one anyway)
  const edgeKey = $derived(sortKey === 'hit' ? 'hit' : sortKey === 'context' ? null : 'cost')
  // a row's details show the request count and the length while their columns are dropped
  const requestsDrop = $derived(dropOf('requests', 'opt3'))
  const durationDrop = $derived(dropOf('duration', 'opt5'))
  const cols: [Key | null, string, boolean, Drop?][] = [
    ['started', 'sessions.started', false],
    [null, 'sessions.project', false],
    [null, 'sessions.models', false, 'opt'],
    ['duration', 'sessions.duration', true, 'opt5'],
    ['requests', 'sessions.requests', true, 'opt3'],
    ['tokens', 'metric.tokens', true],
    ['cost', 'metric.apiEq', true],
    ['hit', 'sessions.hit', true, 'opt2'],
    ['context', 'sessions.maxContext', true, 'opt4'],
  ]
</script>

<div class="tabs">
  <Segmented
    tabs
    id="sessions"
    label={t('nav.sessions')}
    bind:value={app.sessionsTab}
    options={[
      { value: 'list', label: t('sessions.tab.list') },
      { value: 'turns', label: t('sessions.tab.turns') },
    ]}
  />
</div>

<div role="tabpanel" id="sessions-panel" aria-labelledby="sessions-tab-{app.sessionsTab}">
  {#if app.sessionsTab === 'turns'}
    <Turns always />
  {:else if failed}
    <div class="banner error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
  {:else if !data}
    <p class="muted">{t('common.loading')}</p>
  {:else}
    <StatStrip>
      <StatCell label={t('sessions.count')} value={fmtInt(summary.n)} />
      <StatCell label={t('sessions.avgDuration')} hint={t('sessions.durationHelp')} value={summary.n ? fmtSpan(summary.avgDuration) : '—'} />
      <StatCell
        label={t('sessions.avgCost')}
        hint={t('metric.apiEq.help')}
        value={summary.avgCost === null ? '—' : fmtMoney(summary.avgCost)}
        sub={summary.costliest && summary.avgCost !== null ? `${t('sessions.costliest')}: ${fmtMoney(summary.costliest.totals.cost_usd)}` : ''}
      />
      <StatCell label={t('sessions.maxContext')} value={summary.maxContext ? fmtCompact(summary.maxContext) : '—'} />
    </StatStrip>

    <section class="card table-card" bind:this={list}>
    <div class="head">
      <h2>{t('sessions.list')}</h2>
      <span class="spacer"></span>
      <!-- where a sortable column makes way, its order is still picked here -->
      {#if (data?.sessions.length ?? 0) > 1}
        <span class="narrow-sort">
          <Select
            label={t('table.sort')}
            prefix={t('table.sort')}
            value={sortKey}
            options={cols.flatMap(([k, label]) => (k ? [{ value: k, label: t(label) }] : []))}
            onchange={(v) => {
              sortKey = v as Key
              desc = true
            }}
          />
        </span>
      {/if}
      <input class="field search" type="search" placeholder={t('sessions.search')} aria-label={t('sessions.search')} bind:value={query} />
    </div>
    {#if data.sessions.length === 0}
      <p class="muted pad">{t('sessions.none')}</p>
    {:else if rows.length === 0}
      <p class="muted pad">{t('sessions.noMatch')}</p>
    {:else}
      <div class="scroll" use:fitColumns bind:clientWidth={visibleW} style:--visible={visibleW ? `${visibleW}px` : undefined}>
        <table>
          <thead>
            <tr>
              <th scope="col" class="toggle-col"><span class="sr-only">{t('sessions.detail')}</span></th>
              {#each cols as [k, label, num, drop] (label)}
                <th scope="col" class={dropOf(k, drop)} class:num class:edge={k !== null && k === edgeKey} aria-sort={k && sortKey === k ? (desc ? 'descending' : 'ascending') : undefined}>
                  {#if k}
                    <button class="sort" class:active={sortKey === k} onclick={() => sortBy(k)}>
                      {t(label)}{#if sortKey === k}<span aria-hidden="true">{desc ? '↓' : '↑'}</span>{/if}
                    </button>
                  {:else}{t(label)}{/if}
                </th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each rows.slice(0, shown) as s (s.tool + s.session_id)}
              {@const isOpen = open === s.tool + s.session_id}
              <tr class="toggles" class:open={isOpen} onclick={(e) => rowToggles(e) && (open = isOpen ? null : s.tool + s.session_id)}>
                <td class="toggle-col">
                  <button class="btn ghost icon" aria-expanded={isOpen} aria-label="{t('sessions.detail')}: {fmtDateTime(s.started_ms)}" onclick={() => (open = isOpen ? null : s.tool + s.session_id)}>
                    <span class="chev" class:down={isOpen}><Icon name="chevron" size={13} /></span>
                  </button>
                </td>
                <td class="nowrap">
                  <i class="dot" style="background:{toolColor[s.tool]}" title={toolLabel(s.tool)}></i>{fmtDateTime(s.started_ms)}
                </td>
                <td class="proj" title={projectName(s)}>{projectName(s)}</td>
                <td class="models opt">
                  {#each s.models.slice(0, 2) as m (m.model)}<span class="chip">{m.model}</span>{/each}
                  {#if s.models.length > 2}<span class="subtle small">+{s.models.length - 2}</span>{/if}
                </td>
                <td class="num {dropOf('duration', 'opt5')}">{fmtSpan(dur(s))}</td>
                <td class="num {dropOf('requests', 'opt3')}">{fmtInt(s.totals.events)}</td>
                <td class="num">{fmtCompact(s.totals.total_tokens)}</td>
                <td class="num" class:edge={edgeKey === 'cost'}>{s.totals.unpriced_events === s.totals.events ? '—' : fmtMoney(s.totals.cost_usd)}</td>
                <td class="num {dropOf('hit', 'opt2')}" class:edge={edgeKey === 'hit'}>{prompt(s) > 0 ? fmtPct(hit(s) * 100, 1) : '—'}</td>
                <td class="num {dropOf('context', 'opt4')}">{s.max_context ? fmtCompact(s.max_context) : '—'}</td>
              </tr>
              {#if isOpen}
                <tr class="detail">
                  <td></td>
                  <td colspan={cols.length}>
                    <div class="unfold" transition:unfold>
                      <div class="grid">
                        <div class="panel">
                          <div class="stats">
                            {#each [
                              [t('metric.input'), fmtCompact(s.totals.tokens.input), 'var(--ink-3)'],
                              [t('metric.cacheRead'), fmtCompact(s.totals.tokens.cache_read), 'var(--s1)'],
                              [t('metric.cacheWrite'), fmtCompact(s.totals.tokens.cache_write), 'var(--warning)'],
                              [t('metric.output'), fmtCompact(s.totals.tokens.output), 'var(--s7)'],
                              [t('sessions.avgContext'), s.avg_context ? fmtCompact(s.avg_context) : '—', null],
                              [t('sessions.hit'), prompt(s) > 0 ? fmtPct(hit(s) * 100, 1) : '—', null],
                            ] as [label, v, color] (label)}
                              <div class="stat">
                                <span class="label">{label}</span>
                                <span class="value num">{v}</span>
                                {#if color}<i class="tick" style:background={color}></i>{/if}
                              </div>
                            {/each}
                          </div>
                          <div class="by-model">
                            <span class="label">{t('sessions.models')}</span>
                            <div class="used">
                              {#each s.models as m (m.model)}
                                <span class="model">
                                  <span class="chip" title={m.model}>{m.model}</span>
                                  <span class="subtle">{t('sessions.requestCount', { n: fmtInt(m.events) })}</span>
                                  <span class="num">{fmtCompact(m.total_tokens)}</span>
                                  <b class="num">{m.unpriced ? '—' : fmtMoney(m.cost_usd)}</b>
                                  {#if effortText(m)}<span class="subtle effort">{effortText(m)}</span>{/if}
                                </span>
                              {/each}
                            </div>
                          </div>
                          <div class="meta">
                            <span class="lead">
                              <span class="tool" title={t('sessions.tool')}>
                                <i class="dot" style:background={toolColor[s.tool]}></i><span class="ink">{toolLabel(s.tool)}</span>
                                {#if s.client}<span>{clientLabel(`${s.tool}:${s.client}`, s.client)}</span>{/if}
                              </span>
                              <!-- each where its column has gone at this width and order -->
                              {#if requestsDrop}<span class="when-{requestsDrop}">{t('sessions.requests')} <span class="ink">{fmtInt(s.totals.events)}</span></span>{/if}
                              {#if durationDrop}<span class="when-{durationDrop}">{t('sessions.duration')} <span class="ink">{fmtSpan(dur(s))}</span></span>{/if}
                            </span>
                            <span class="id">
                              <code title={t('sessions.id')}>{s.session_id}</code>
                              <button class="btn ghost icon" aria-label={copied === s.session_id ? t('sessions.copied') : t('sessions.copy')} title={copied === s.session_id ? t('sessions.copied') : t('sessions.copy')} onclick={() => copy(s.session_id)}>
                                <Icon name={copied === s.session_id ? 'check' : 'copy'} size={14} />
                              </button>
                            </span>
                          </div>
                        </div>
                        <SessionTimeline session={s} />
                      </div>
                    </div>
                  </td>
                </tr>
              {/if}
            {/each}
          </tbody>
        </table>
      </div>
      {#if rows.length > shown}
        <div class="more"><button class="btn" onclick={() => (shown += 50)}>{t('sessions.more', { n: fmtInt(rows.length - shown) })}</button></div>
      {/if}
    {/if}
    <p class="subtle small pad note">
      {t('sessions.partial')}
      {#if data.events_without_session > 0}{t('sessions.withoutId', { n: fmtInt(data.events_without_session) })}{/if}
    </p>
  </section>
  {/if}
</div>

<style>
  .tabs {
    margin-bottom: 16px;
  }
  .table-card {
    padding: 6px 0;
    scroll-margin-top: 12px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 20px 10px;
    flex-wrap: wrap;
  }
  .search {
    width: min(320px, 100%);
  }
  .narrow-sort {
    display: none;
  }
  @container main (max-width: 970px) {
    .narrow-sort {
      display: block;
    }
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
    padding: 8px 10px;
    border-bottom: 0.5px solid var(--hairline);
    text-align: left;
    vertical-align: middle;
  }
  th {
    font-weight: 500;
    color: var(--ink-2);
    font-size: 12px;
    white-space: nowrap;
  }
  /* the card's edge closes the table, so the last row needs no line of its own */
  tbody tr:last-child > td {
    border-bottom: 0;
  }
  /* the last cells and the expand arrow line up with the card's heading */
  th:last-child,
  td:last-child {
    padding-right: 20px;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .sort {
    background: none;
    border: 0;
    padding: 0;
    font: inherit;
    color: inherit;
    display: inline-flex;
    gap: 4px;
  }
  .sort.active {
    color: var(--ink);
  }
  .toggle-col {
    width: 34px;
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
  .nowrap {
    white-space: nowrap;
  }
  .dot {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 2px;
    margin-right: 8px;
    vertical-align: 1px;
  }
  .proj {
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .models {
    white-space: nowrap;
  }
  @container main (max-width: 1160px) {
    .proj {
      max-width: 140px;
    }
  }
  @container main (max-width: 1120px) {
    .opt {
      display: none;
    }
  }
  @container main (max-width: 970px) {
    .opt2 {
      display: none;
    }
  }
  /* the request count and the length move into a row's details once their columns have gone */
  .when-opt3,
  .when-opt5 {
    display: none;
  }
  @container main (max-width: 880px) {
    .opt3 {
      display: none;
    }
    .when-opt3 {
      display: inline;
    }
  }
  /* narrower than the smallest window, as in a side panel */
  @container main (max-width: 770px) {
    .opt4 {
      display: none;
    }
    .edge {
      padding-right: 20px;
    }
  }
  @container main (max-width: 690px) {
    .opt5 {
      display: none;
    }
    .when-opt5 {
      display: inline;
    }
  }
  /* the same when the table drops them to fit (lib/fit.ts) */
  .scroll:global([data-fit~='opt3']) .when-opt3,
  .scroll:global([data-fit~='opt5']) .when-opt5 {
    display: inline;
  }
  .scroll:global([data-fit~='opt4']) .edge {
    padding-right: 20px;
  }
  @container main (max-width: 640px) {
    th,
    th.num {
      white-space: normal;
    }
    /* narrow enough for a sorted column to stay beside the others in English too */
    .proj {
      max-width: 88px;
    }
  }
  .chip {
    display: inline-block;
    font-size: 11.5px;
    padding: 1px 7px;
    border-radius: 6px;
    background: var(--surface-press);
    margin-right: 4px;
    white-space: nowrap;
  }
  /* while its details are still folding shut too, so no line or tint flashes back */
  tr.open td,
  tr.toggles:has(+ tr.detail) > td {
    border-bottom-color: transparent;
  }
  /* as with the findings on the Tips page, a row that opens shows it when the pointer is over it */
  .toggles > td {
    transition: background-color 150ms var(--ease);
  }
  @media (hover: hover) and (pointer: fine) {
    tr.toggles:not(.open):not(:has(+ tr.detail)):hover > td {
      background: color-mix(in srgb, var(--ink) 2.5%, transparent);
    }
    tr.toggles:hover .toggle-col .btn {
      background: var(--surface-hover);
      color: var(--ink);
    }
  }
  /* the room above and below the details opens with them */
  .detail td {
    background: var(--surface-hover, transparent);
    padding-top: 0;
    padding-bottom: 0;
  }
  .unfold {
    padding: 14px 0 16px;
  }
  /* a wide table scrolls sideways; the details keep to what is in view, less the arrow column (39px) and the cell's padding */
  .grid {
    position: sticky;
    left: 0;
    max-width: calc(var(--visible, 100%) - 39px - 30px);
    /* an open row takes the width the columns give it and never reshapes them */
    contain: inline-size;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .panel {
    container: panel / inline-size;
    border: 0.5px solid var(--hairline-strong);
    border-radius: 12px;
    overflow: hidden;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    overflow: hidden;
    border-bottom: 0.5px solid var(--hairline);
  }
  /* a Turkish label would wrap and push its value below the others */
  @container panel (max-width: 800px) {
    .stats {
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }
  }
  .stat {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 14px;
    min-width: 0;
    /* the outer edges fall outside .stats, so only the lines between cells show */
    margin: 0 -0.5px -0.5px 0;
    border-right: 0.5px solid var(--hairline);
    border-bottom: 0.5px solid var(--hairline);
  }
  .label {
    font-size: 11.5px;
    color: var(--ink-3);
  }
  .value {
    font-size: 18px;
    font-weight: 600;
    text-align: left;
  }
  .tick {
    width: 22px;
    height: 3px;
    border-radius: 2px;
  }
  .by-model {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 14px;
  }
  .by-model .label {
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
    min-width: 64px;
    line-height: 26px;
  }
  .used {
    flex: 1;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    min-width: 0;
  }
  .model {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    padding: 3px 8px 3px 3px;
    border-radius: 8px;
    border: 0.5px solid var(--hairline);
    background: var(--surface-2);
    white-space: nowrap;
    max-width: 100%;
    min-width: 0;
    box-sizing: border-box;
  }
  /* a long name gives way, so its requests, tokens and cost stay in view */
  .model .chip {
    margin-right: 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .model > :not(.chip) {
    flex: none;
  }
  .model .subtle {
    font-size: 12px;
  }
  /* several efforts take a line of their own in a narrow window instead of being cut off */
  .model:has(.effort) {
    flex-wrap: wrap;
    row-gap: 2px;
  }
  .model > .effort {
    flex: 0 1 auto;
    min-width: 0;
    white-space: normal;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 6px 16px;
    padding: 6px 8px 6px 14px;
    border-top: 0.5px solid var(--hairline);
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .tool {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  /* the tool, then what the dropped columns held, wrapping in a narrow window instead of being cut off */
  /* spaced by the gap, so a part that wraps starts at the left edge */
  .lead {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    min-width: 0;
  }
  .tool .dot {
    margin-right: 2px;
    vertical-align: 0;
  }
  .ink {
    color: var(--ink);
  }
  .id {
    display: flex;
    gap: 4px;
    align-items: center;
    min-width: 0;
  }
  .id code {
    font-size: 11.5px;
    color: var(--ink-3);
    overflow-wrap: anywhere;
  }
  .more {
    display: flex;
    justify-content: center;
    padding: 12px;
  }
  .pad {
    padding: 0 20px;
  }
  .note {
    padding-top: 10px;
    padding-bottom: 14px;
    margin: 0;
  }
  .spacer {
    flex: 1;
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>
