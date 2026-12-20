<script lang="ts">
  import { api, type CacheMisses, type MissEvent, type MissProject } from '../lib/api'
  import { app, latest, navigate } from '../lib/store.svelte'
  import { fmtCompact, fmtDate, fmtDateTime, fmtInt, fmtMoney, fmtPct, has, localDate, t } from '../lib/i18n.svelte'
  import { shortModel } from '../lib/caches'
  import { rowToggles } from '../lib/scroll'
  import StatTile from './StatTile.svelte'
  import Explain from './Explain.svelte'
  import BarValue from './BarValue.svelte'
  import Icon from './Icon.svelte'
  import Columns from './charts/Columns.svelte'
  import { unfold } from '../lib/motion'

  let data = $state<CacheMisses | null>(null)
  let failed = $state('')
  $effect(() => {
    void app.tick
    return latest(
      () => api.cacheMisses($state.snapshot(app.period), $state.snapshot(app.filter)),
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

  const shown = $derived(!!app.settings?.enabled_sources.includes('claude_code'))
  const bridge = $derived(!!app.settings?.capture.statusline)
  const any = $derived(!!data && (data.misses > 0 || data.rebuilds > 0))
  /** The rewrites' extra cost as a share of Claude Code's; unknown while a rewrite's cost is. */
  const share = $derived(!data || data.recached_tokens === 0 ? 0 : data.extra_usd !== null && data.cost_usd > 0 ? (data.extra_usd / data.cost_usd) * 100 : null)

  const UNKNOWN = 'undetermined'
  // Claude Code may name a cause this version does not know yet: it is shown as written
  const label = (cause: string) =>
    cause === UNKNOWN ? t('cachemiss.undetermined') : has(`cachemiss.cause.${cause}`) ? t(`cachemiss.cause.${cause}`) : cause.replaceAll('_', ' ').replace(/^./, (c) => c.toUpperCase())
  const help = (cause: string) => (has(`cachemiss.cause.${cause}.help`) ? t(`cachemiss.cause.${cause}.help`) : undefined)
  // a cause keeps its color whatever else the period holds
  const KNOWN: Record<string, string> = { ttl_expired_5m: 'var(--s4)', tools_changed: 'var(--s1)', system_prompt_changed: 'var(--s7)', likely_server_side: 'var(--s5)', [UNKNOWN]: 'var(--axis)' }
  const SPARE = ['var(--s3)', 'var(--s2)', 'var(--s6)', 'var(--s8)']
  const colorOf = $derived.by(() => {
    const other = (data?.causes ?? []).map((c) => c.cause).filter((c) => !KNOWN[c])
    return (cause: string) => KNOWN[cause] ?? SPARE[Math.max(0, other.indexOf(cause)) % SPARE.length]
  })

  /** Misses Claude Code gave no cause for count as one more slice. */
  const slices = $derived(data ? [...data.causes, ...(data.undetermined ? [{ cause: UNKNOWN, misses: data.undetermined }] : [])] : [])

  /** Misses day by day, by cause, from the first day with one to the last. */
  const daily = $derived.by(() => {
    if (!data?.days.length) return null
    const by = new Map(data.days.map((d) => [d.date, Object.fromEntries([...d.causes.map((c) => [c.cause, c.misses]), ...(d.undetermined ? [[UNKNOWN, d.undetermined]] : [])])]))
    const at = (date: string) => new Date(`${date}T12:00:00`)
    const dates: string[] = []
    for (const d = at(data.days[0].date), end = at(data.days.at(-1)!.date); d <= end; d.setDate(d.getDate() + 1)) dates.push(localDate(d))
    const kept = dates.slice(-92)
    return { dates: kept, values: kept.map((d) => by.get(d) ?? {}), series: slices.map((s) => ({ key: s.cause, label: label(s.cause), color: colorOf(s.cause) })) }
  })

  const keyOf = (p: MissProject) => (p.project_id === null ? 'none' : String(p.project_id))
  const name = (p: MissProject) => (p.hidden ? `${t('projects.hidden')}${p.project_id !== null ? ` #${p.project_id}` : ''}` : p.project || t('projects.noProject'))
  /** Its main cause, the misses Claude Code could not explain, or a rebuild alone. */
  const mainCause = (p: MissProject) => p.cause ?? (p.misses ? UNKNOWN : null)
  const most = $derived(Math.max(1, ...(data?.projects ?? []).map((p) => p.misses)))
  let opened = $state<string | null>(null)

  /** "Tool definitions changed", "Tool definitions changed (2 misses)", or a rebuild Claude Code expected. */
  function what(e: MissEvent): string {
    if (!e.misses) return t('cachemiss.rebuild')
    const why = e.causes.length ? e.causes.map(label).join(', ') : t('cachemiss.undetermined')
    return e.misses > 1 ? `${why} (${t('cachemiss.count', { n: fmtInt(e.misses) })})` : why
  }
  function openSession(e: MissEvent) {
    app.openSession = 'claude_code' + e.session_id
    navigate('sessions', { from: true })
  }
</script>

{#if shown}
  {#if failed}
    <div class="banner error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
  {:else if data}
    <section class="card" aria-labelledby="cache-misses">
      <header>
        <h2 id="cache-misses">{t('cachemiss.title')}</h2>
        <p class="subtle small lead">{t('cachemiss.lead')}</p>
      </header>

      {#if !data.reported}
        <div class="setup">
          <p class="muted">{bridge ? t('cachemiss.waiting') : t('cachemiss.setup')}</p>
          {#if !bridge}<button class="btn" onclick={() => navigate('sources:statusline', { from: true })}>{t('settings.cacheTimer.statusline.open')}</button>{/if}
        </div>
      {:else if !any}
        <p class="muted empty">{t('cachemiss.none')}</p>
      {:else}
        <div class="tiles">
          <StatTile label={t('cachemiss.misses')} hint={t('cachemiss.misses.help')} value={fmtInt(data.misses)}>
            <span class="subtle">{t('cachemiss.in', { n: fmtInt(data.sessions) })}</span>
          </StatTile>
          <StatTile label={t('cachemiss.recached')} value={fmtCompact(data.recached_tokens)} />
          <StatTile label={t('cachemiss.share')} hint={t('cachemiss.share.help')} value={share === null ? '—' : fmtPct(share, 1)}>
            <span class="subtle">{data.extra_usd === null ? t(data.extra_unknown === 'unsure' ? 'cachemiss.share.unsure' : 'cachemiss.share.unpriced') : t('cachemiss.share.extra', { usd: fmtMoney(data.extra_usd) })}</span>
          </StatTile>
          <StatTile label={t('cachemiss.rebuilds')} hint={t('cachemiss.rebuilds.help')} value={fmtInt(data.rebuilds)} />
        </div>

        {#if data.misses > 0}
          <div class="split">
            <div class="part">
              <h3>{t('cachemiss.causes')}</h3>
              <div class="mixbar" role="img" aria-label={slices.map((s) => `${label(s.cause)} ${fmtInt(s.misses)}`).join(', ')}>
                {#each slices as s (s.cause)}<span style:flex={s.misses} style:background={colorOf(s.cause)} title="{label(s.cause)}: {fmtInt(s.misses)}"></span>{/each}
              </div>
              <table class="legend">
                <tbody>
                  {#each slices as s (s.cause)}
                    <tr>
                      <td><i class="swatch" style:background={colorOf(s.cause)}></i></td>
                      <td class="name">
                        <span class="cname">{label(s.cause)}</span>
                        {#if help(s.cause)}
                          <span class="tip"><Explain text={help(s.cause)} label={t('cachemiss.about', { cause: label(s.cause) })} /></span>
                        {/if}
                      </td>
                      <td class="num">{fmtInt(s.misses)}</td>
                      <td class="num subtle">{fmtPct((s.misses / data.misses) * 100, 0)}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
              {#if slices.length > 1}<p class="subtle small note">{t('cachemiss.causes.note')}</p>{/if}
            </div>
            {#if daily}
              <div class="part">
                <h3>{t('cachemiss.byDay')}</h3>
                <Columns dates={daily.dates} values={daily.values} series={daily.series} format={fmtInt} integerY height={190} legend={false} ariaLabel={t('cachemiss.byDay')} xLabel={(k) => fmtDate(k, 'short')} />
              </div>
            {/if}
          </div>
        {/if}

        {#if data.projects.length}
          <h3 class="projects-title">{t('cachemiss.byProject')}</h3>
          <div class="scroll">
            <table class="projects">
              <thead>
                <tr>
                  <th scope="col" class="toggle-col"><span class="sr-only">{t('sessions.detail')}</span></th>
                  <th scope="col">{t('cachemiss.col.project')}</th>
                  <th scope="col" class="count">{t('cachemiss.misses')}</th>
                  <th scope="col">{t('cachemiss.col.mainCause')}</th>
                  <th scope="col" class="num opt2">{t('cachemiss.col.recached')}</th>
                  <th scope="col" class="num opt">{t('cachemiss.col.last')}</th>
                </tr>
              </thead>
              <tbody>
                {#each data.projects as g (keyOf(g))}
                  {@const isOpen = opened === keyOf(g)}
                  {@const cause = mainCause(g)}
                  <!-- the whole row opens with a click; the arrow button carries it for the keyboard and screen readers -->
                  <tr class="group" class:open={isOpen} onclick={(e) => rowToggles(e) && (opened = isOpen ? null : keyOf(g))}>
                    <td class="toggle-col">
                      <button class="btn ghost icon" aria-expanded={isOpen} aria-label="{t('sessions.detail')}: {name(g)}" onclick={() => (opened = isOpen ? null : keyOf(g))}>
                        <span class="chev" class:down={isOpen}><Icon name="chevron" size={13} /></span>
                      </button>
                    </td>
                    <td class="conv"><span class="pname" class:dim={g.hidden || !g.project}>{name(g)}</span></td>
                    <td class="count">{#if g.misses}<BarValue pct={(g.misses / most) * 100} text={fmtInt(g.misses)} />{:else}<span class="subtle">—</span>{/if}</td>
                    <td class="why" class:soft={!cause}>
                      {#if cause}<span class="cause"><i class="dot" style:background={colorOf(cause)}></i><span>{label(cause)}</span></span>{:else}{t('cachemiss.rebuild')}{/if}
                    </td>
                    <td class="num opt2">{g.recached_tokens ? fmtCompact(g.recached_tokens) : '—'}</td>
                    <td class="num when opt">{fmtDateTime(g.last_ms)}</td>
                  </tr>
                  {#if isOpen}
                    <tr class="detail">
                      <td class="toggle-col"></td>
                      <td colspan="5">
                        <div class="unfold" transition:unfold>
                          <ul class="events">
                            {#each g.events as e}
                              <li class:rebuild={!e.misses}>
                                <i class="dot" class:hollow={!e.misses} style:background={e.misses ? colorOf(e.causes[0] ?? UNKNOWN) : undefined}></i>
                                <span class="at">{fmtDateTime(e.ts_ms)}</span>
                                <span class="where">
                                  {#if e.model}<span class="model">{shortModel(e.model)}</span>{/if}
                                  {#if e.branch}<span class="chip" title={e.branch}><Icon name="branch" size={11} /><span class="branch">{e.branch}</span></span>{/if}
                                </span>
                                <span class="what" title={e.misses ? undefined : t('cachemiss.rebuilds.help')}>{what(e)}</span>
                                <span class="tok">{e.recached_tokens ? fmtCompact(e.recached_tokens) : '—'}</span>
                                <button class="btn ghost icon" aria-label="{t('cachemiss.open')}: {name(g)}, {fmtDateTime(e.ts_ms)}" title={t('cachemiss.open')} onclick={() => openSession(e)}><Icon name="external" size={13} /></button>
                              </li>
                            {/each}
                            {#if g.more}<li class="older">{t('cachemiss.older', { n: fmtInt(g.more) })}</li>{/if}
                            <!-- the project's total, once its column has gone: the older entries are not listed to add up -->
                            {#if g.recached_tokens}<li class="older total">{t('cachemiss.col.recached')}: {fmtCompact(g.recached_tokens)}</li>{/if}
                          </ul>
                        </div>
                      </td>
                    </tr>
                  {/if}
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      {/if}
    </section>
  {/if}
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
    margin: 0 0 12px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink-2);
  }
  header {
    margin-bottom: 18px;
  }
  .lead {
    margin: 6px 0 0;
    max-width: 760px;
    line-height: 1.5;
  }
  .empty {
    margin: 0;
  }
  .setup {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px 16px;
  }
  .setup p {
    margin: 0;
    max-width: 640px;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 24px;
    padding-top: 16px;
    border-top: 0.5px solid var(--hairline);
  }
  .split {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.25fr);
    gap: 32px;
    margin-top: 20px;
    padding-top: 18px;
    border-top: 0.5px solid var(--hairline);
  }
  @container main (max-width: 860px) {
    .split {
      grid-template-columns: minmax(0, 1fr);
    }
    .tiles {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
  @container main (max-width: 520px) {
    .tiles {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .part {
    min-width: 0;
  }
  .mixbar {
    display: flex;
    gap: 2px;
    height: 14px;
    border-radius: 5px;
    overflow: hidden;
    margin: 4px 0 12px;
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
  .legend td:first-child {
    width: 18px;
  }
  .legend .name {
    color: var(--ink-2);
    cursor: default;
  }
  .tip {
    display: inline-flex;
    margin-left: 4px;
    vertical-align: -2px;
    white-space: normal;
  }
  .legend td.num {
    width: 1%;
    padding-left: 18px;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .note {
    margin: 8px 0 0;
  }
  .projects-title {
    margin-top: 22px;
    padding-top: 18px;
    border-top: 0.5px solid var(--hairline);
  }
  .scroll {
    overflow-x: auto;
  }
  .projects {
    width: 100%;
    min-width: 640px;
    border-collapse: separate;
    border-spacing: 0;
    font-size: 13px;
  }
  /* narrower than the smallest window, as in a side panel: the last time and then the re-written tokens go, both in a row's details */
  @container main (max-width: 780px) {
    .projects {
      min-width: 0;
    }
    .projects .opt {
      display: none;
    }
  }
  .events li.older.total {
    display: none;
  }
  @container main (max-width: 620px) {
    .projects .opt2 {
      display: none;
    }
    .events li.older.total {
      display: block;
    }
  }
  .projects th,
  .projects td {
    padding: 9px 10px;
    text-align: left;
    vertical-align: middle;
  }
  .projects th {
    padding-top: 0;
    border-bottom: 0.5px solid var(--hairline);
    font-weight: 500;
    color: var(--ink-2);
    font-size: 12px;
    white-space: nowrap;
  }
  .projects th:last-child,
  .projects td:last-child {
    padding-right: 12px;
  }
  .projects th.num,
  .projects td.num {
    text-align: right;
  }
  .toggle-col {
    width: 26px;
    padding-left: 4px !important;
    padding-right: 4px !important;
  }
  .icon {
    width: 26px;
    height: 26px;
    padding: 0;
    justify-content: center;
    color: var(--ink-3);
  }
  /* the arrow lives inside the row's band, not in a box of its own */
  .group .icon:hover,
  .group .icon:active {
    background: transparent;
  }
  .chev {
    display: inline-flex;
    transition: transform var(--dur) var(--ease);
  }
  .chev.down {
    transform: rotate(90deg);
  }
  /* a band, open or under the pointer, sits 3px inside the row's top and bottom edges so its content stays
     centered and its rounded corners never meet a straight hairline or another band */
  .group td {
    position: relative;
    border-top: 3px solid transparent;
    border-bottom: 3px solid transparent;
    padding-top: 7px;
    padding-bottom: 7px;
    background-clip: padding-box;
    transition: background-color 150ms var(--ease);
  }
  .group td::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: -3px;
    border-bottom: 0.5px solid var(--hairline);
    pointer-events: none;
    transition: opacity 150ms var(--ease);
  }
  .projects tbody tr.group:last-child > td::after {
    content: none;
  }
  /* corners stay rounded while the hover tint fades out, instead of snapping square mid-transition */
  .group > td:first-child {
    border-radius: 10px 0 0 10px / 13px 0 0 13px;
  }
  .group > td:last-child {
    border-radius: 0 10px 10px 0 / 0 13px 13px 0;
  }
  /* as with the findings on the Tips page, a row that opens shows it when the pointer is over it */
  @media (hover: hover) and (pointer: fine) {
    .group:not(.open):hover > td {
      background: color-mix(in srgb, var(--ink) 3.5%, transparent);
    }
    .group:not(.open):hover > td::after,
    .projects tbody tr.group:has(+ tr.group:not(.open):hover) > td::after {
      opacity: 0;
    }
    .group:hover .icon {
      color: var(--ink);
    }
  }
  /* an open project and its events share one band, with no seam between them (including while folding shut) */
  .projects .group.open > td,
  .projects .group:has(+ tr.detail) > td,
  .detail > td {
    background: var(--surface-hover);
    background-clip: padding-box;
  }
  .projects .group.open > td,
  .projects .group:has(+ tr.detail) > td {
    border-bottom-width: 0;
  }
  .projects .group.open > td::after,
  .projects .group:has(+ tr.detail) > td::after,
  .projects tbody tr.group:has(+ tr.group.open) > td::after {
    opacity: 0;
  }
  .projects .group.open > td:first-child,
  .projects .group:has(+ tr.detail) > td:first-child {
    border-radius: 10px 0 0 0 / 13px 0 0 0;
  }
  .projects .group.open > td:last-child,
  .projects .group:has(+ tr.detail) > td:last-child {
    border-radius: 0 10px 0 0 / 0 13px 0 0;
  }
  .detail > td {
    border-bottom: 2px solid transparent;
    padding-top: 0;
    padding-bottom: 0;
  }
  .detail > td:first-child {
    border-bottom-left-radius: 10px 12px;
  }
  .detail > td:last-child {
    border-bottom-right-radius: 10px 12px;
  }
  /* once the last columns have gone, the round corners and the edge's inset move to the cell now at the end */
  @container main (max-width: 780px) {
    .projects th.opt2,
    .projects td.opt2 {
      padding-right: 12px;
    }
    .group > td.opt2 {
      border-radius: 0 10px 10px 0 / 0 13px 13px 0;
    }
    .projects .group.open > td.opt2,
    .projects .group:has(+ tr.detail) > td.opt2 {
      border-radius: 0 10px 0 0 / 0 13px 0 0;
    }
  }
  @container main (max-width: 620px) {
    .projects td.why {
      padding-right: 12px;
    }
    .group > td.why {
      border-radius: 0 10px 10px 0 / 0 13px 13px 0;
    }
    .projects .group.open > td.why,
    .projects .group:has(+ tr.detail) > td.why {
      border-radius: 0 10px 0 0 / 0 13px 0 0;
    }
  }
  /* the project takes the room the rest leaves, and a long name shortens */
  .conv {
    width: 34%;
    max-width: 0;
  }
  .pname {
    display: block;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pname.dim {
    color: var(--ink-2);
    font-weight: 500;
  }
  /* counts are small integers, not percentages: keep them beside their bar and well clear of the cause column */
  .projects .count {
    width: 124px;
    padding-right: 22px;
    white-space: nowrap;
  }
  .count :global(.val) {
    min-width: 22px;
  }
  .why {
    white-space: nowrap;
  }
  /* in a narrow window the project and the reason share the room, the reason wrapping when it must */
  @container main (max-width: 900px) {
    .conv {
      width: 20%;
    }
    .why {
      white-space: normal;
    }
  }
  .why.soft {
    color: var(--ink-3);
  }
  .cause {
    display: inline-flex;
    align-items: flex-start;
    gap: 8px;
  }
  .dot {
    display: inline-block;
    flex: none;
    width: 8px;
    height: 8px;
    margin-right: 8px;
    border-radius: 50%;
    vertical-align: 1px;
  }
  .cause .dot {
    margin: 5.5px 0 0;
  }
  .dot.hollow {
    box-sizing: border-box;
    border: 1.5px solid var(--ink-3);
    background: transparent;
  }
  .when {
    color: var(--ink-2);
  }
  /* the room below the events opens with them */
  .unfold {
    padding-bottom: 8px;
  }
  /* an open row takes the width the columns give it and never reshapes them */
  .events {
    list-style: none;
    margin: 0;
    padding: 0;
    contain: inline-size;
  }
  .events li:first-child {
    border-top: 0.5px solid var(--hairline);
  }
  .events li {
    display: grid;
    grid-template-columns: 8px 112px minmax(0, 1.1fr) minmax(0, 1.3fr) 64px 26px;
    grid-template-areas: 'dot at where what tok open';
    align-items: center;
    gap: 12px;
    padding: 7px 0;
    font-size: 12.5px;
  }
  .events li > .dot {
    grid-area: dot;
  }
  .events li > .btn {
    grid-area: open;
  }
  .events .icon:hover {
    background: var(--surface-press);
    color: var(--ink);
  }
  .events li + li {
    border-top: 0.5px solid var(--hairline);
  }
  .events .dot {
    margin: 0;
  }
  .at {
    grid-area: at;
    color: var(--ink-2);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .where {
    grid-area: where;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
  }
  .model {
    flex: none;
    color: var(--ink-2);
  }
  /* a long branch name shortens and shows whole on hover */
  .chip {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 100%;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 7px;
    border-radius: 6px;
    background: var(--surface-press);
    font-size: 11.5px;
    color: var(--ink-2);
  }
  .chip :global(svg) {
    flex: none;
  }
  .branch {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .what {
    grid-area: what;
    min-width: 0;
  }
  .rebuild .what {
    color: var(--ink-3);
  }
  .tok {
    grid-area: tok;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  /* narrower than the smallest window, as in a side panel: the name keeps more room and an event's reason takes a line of its own */
  @container main (max-width: 700px) {
    .conv {
      width: 30%;
    }
    .projects .count {
      width: auto;
      padding-right: 18px;
    }
    .events li {
      grid-template-columns: 8px auto minmax(0, 1fr) auto 26px;
      grid-template-areas:
        'dot at where tok open'
        '. what what what .';
      row-gap: 2px;
    }
  }
  .events li.older {
    display: block;
    padding-left: 34px;
    color: var(--ink-3);
  }
</style>
