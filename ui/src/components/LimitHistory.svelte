<script lang="ts" module>
  import type { LimitHistoryView } from '../lib/api'

  const FIRST_RANGE = 28
  // the last history read, so coming back to the tab shows it at once while a fresh one loads
  let last: { days: number; restart: number; view: LimitHistoryView } | null = null
</script>

<script lang="ts">
  import { api, providersOf, type Provider, type WindowRecord } from '../lib/api'
  import { accountKey, accountName, accountOf, app, latest, markTint, providerAccount, restartCount } from '../lib/store.svelte'
  import { fmtCompact, fmtDateTime, fmtDuration, fmtInt, fmtMoney, fmtPct, fmtSpan, i18n, limitName, limitWindow, t, windowLabel } from '../lib/i18n.svelte'
  import Segmented from './Segmented.svelte'
  import Select from './Select.svelte'
  import Icon from './Icon.svelte'
  import Explain from './Explain.svelte'
  import BrandIcon from './BrandIcon.svelte'
  import BarValue from './BarValue.svelte'
  import RowMore from './RowMore.svelte'
  import WindowHistory from './charts/WindowHistory.svelte'
  import { fitColumns } from '../lib/fit'

  const DAY = 864e5
  let provider: 'all' | Provider = $state('all')
  /** 'all', or an account as `provider:id` (`provider:` for windows of no known account) */
  let acct = $state('all')
  let win: 'five_hour' | 'seven_day' = $state('five_hour')
  let range = $state(FIRST_RANGE)
  let status: 'all' | 'full' | 'high' | 'complete' = $state('all')
  let sortKey: 'start' | 'peak' | 'toFull' | 'local' = $state('start')
  let sortDesc = $state(true)
  let showAll = $state(false)

  let view = $state<LimitHistoryView | null>(last?.days === FIRST_RANGE && last.restart === restartCount() ? last.view : null)
  /** The range the shown view was read for: until another range's comes, its axis and title stay with its windows. */
  let loaded = $state(FIRST_RANGE)
  let failed = $state('')
  $effect(() => {
    void app.tick
    const days = range
    const restart = restartCount()
    return latest(
      () => api.limitHistory(days),
      (v) => {
        last = { days, restart, view: v }
        view = v
        loaded = days
        failed = ''
      },
      (e) => {
        view = null
        failed = String(e)
      },
    )
  })

  const enabled = $derived(providersOf(app.settings?.enabled_sources ?? []).filter((p) => (view?.advice ?? []).some((a) => a.provider === p) || (view?.history.series ?? []).some((x) => x.provider === p)))
  // a provider no longer shown falls back to all, which the control then shows
  const chosen = $derived(provider !== 'all' && enabled.includes(provider) ? provider : 'all')
  const providers = $derived(chosen === 'all' ? enabled : [chosen])
  const series = $derived(
    (view?.history.series ?? []).filter((s) => s.window === win && providers.includes(s.provider) && (acct === 'all' || accountKey(s.provider, s.account) === acct)),
  )
  const accountChoices = $derived(app.accounts.filter((a) => providers.includes(a.provider)))
  // an account of a provider no longer shown is no longer picked
  $effect(() => {
    if (acct !== 'all' && !accountChoices.some((a) => accountKey(a.provider, a.id) === acct)) acct = 'all'
  })
  const accountsShown = $derived(new Set(series.map((s) => accountOf(s))).size > 1)
  const nameOf = (s: { provider: Provider; limit_id: string; account: string | null }) => limitName(s.provider, s.limit_id, accountOf(s))
  type Row = WindowRecord & { provider: Provider; limit_id: string; account: string | null }
  const startOf = (w: WindowRecord) => w.start_ms ?? w.first_ms
  const toFull = (w: WindowRecord) => (w.full_at_ms !== null && w.start_ms !== null ? w.full_at_ms - w.start_ms : null)
  const highAt = $derived(app.settings?.widget.high_at ?? 90)
  const all = $derived<Row[]>(series.flatMap((s) => s.windows.map((w) => ({ ...w, provider: s.provider, limit_id: s.limit_id, account: s.account }))))
  const rows = $derived.by(() => {
    const kept = all.filter((w) =>
      status === 'full' ? w.full : status === 'high' ? w.peak_pct >= highAt : status === 'complete' ? w.complete && !w.in_progress : true,
    )
    const key = (w: Row) => (sortKey === 'peak' ? w.peak_pct : sortKey === 'toFull' ? toFull(w) : sortKey === 'local' ? w.local.cost_usd : startOf(w))
    // a window that never filled has no time to full, so it goes last whichever way the column runs
    return kept.sort((a, b) => {
      const x = key(a)
      const y = key(b)
      if (x === null || y === null) return x === y ? 0 : x === null ? 1 : -1
      return sortDesc ? y - x : x - y
    })
  })
  const visible = $derived(showAll ? rows : rows.slice(0, 30))
  const keyOf = (s: { provider: Provider; limit_id: string; account: string | null }, w: WindowRecord) => `${s.provider}:${s.account ?? ''}:${s.limit_id}:${w.first_ms}:${w.resets_at_ms ?? 0}`
  const kept = $derived(new Set(rows.map((w) => keyOf(w, w))))
  // range >= 3650 means "all": start at the first window shown
  const chartFrom = $derived(
    loaded >= 3650 && all.length ? Math.min(...all.map(startOf)) : (view?.history.to_ms ?? Date.now()) - loaded * DAY,
  )

  const stats = $derived.by(() => {
    const peaks = rows.map((w) => w.peak_pct).sort((a, b) => a - b)
    const full = rows.filter((w) => w.full)
    const fills = rows.map(toFull).filter((x): x is number => x !== null)
    const n = peaks.length
    return {
      n,
      full: full.length,
      fullMinutes: full.reduce((s, w) => s + (w.full_minutes ?? 0), 0),
      avg: n ? peaks.reduce((s, p) => s + p, 0) / n : null,
      median: n ? (n % 2 ? peaks[(n - 1) / 2] : (peaks[n / 2 - 1] + peaks[n / 2]) / 2) : null,
      max: n ? peaks[n - 1] : null,
      toFull: fills.length ? fills.reduce((s, x) => s + x, 0) / fills.length : null,
    }
  })
  const buckets = $derived.by(() => {
    const edges = [
      { label: '0–20', test: (p: number) => p < 20 },
      { label: '20–40', test: (p: number) => p >= 20 && p < 40 },
      { label: '40–60', test: (p: number) => p >= 40 && p < 60 },
      { label: '60–80', test: (p: number) => p >= 60 && p < 80 },
      { label: '80–99', test: (p: number) => p >= 80 && p < 99.5 },
      { label: t('history.dist.full'), test: (p: number) => p >= 99.5, full: true },
    ]
    return edges.map((e) => ({ ...e, n: rows.filter((w) => e.test(w.peak_pct)).length }))
  })
  const bucketTop = $derived(Math.max(1, ...buckets.map((b) => b.n)))

  const ariaSort = (k: typeof sortKey) => (sortKey === k ? (sortDesc ? 'descending' : 'ascending') : undefined)
  function sortBy(k: typeof sortKey) {
    if (sortKey === k) sortDesc = !sortDesc
    else {
      sortKey = k
      sortDesc = true
    }
  }
  const stateOf = (w: WindowRecord) => (w.full ? 'full' : w.in_progress ? 'running' : w.complete ? 'complete' : 'partial')
  const early = (w: WindowRecord) => w.end_ms !== null && w.resets_at_ms !== null && w.end_ms < w.resets_at_ms
  const ranges = [7, 28, 56, 90, 365, 3650]
  const lower = (s: string) => s.charAt(0).toLocaleLowerCase(i18n.lang) + s.slice(1)
</script>

<div class="toolbar">
  {#if enabled.length > 1}
    <Segmented label={t('history.filter.provider')} value={chosen} onchange={(v) => (provider = v)} options={[{ value: 'all', label: t('history.filter.all') }, ...enabled.map((p) => ({ value: p, label: t(`provider.${p}`) }))]} />
  {/if}
  <Segmented label={t('history.filter.window')} bind:value={win} options={[{ value: 'five_hour', label: t('history.window.five_hour') }, { value: 'seven_day', label: t('history.window.seven_day') }]} />
  {#if accountChoices.length}
    {@const mixed = new Set(accountChoices.map((a) => a.provider)).size > 1}
    <Select
      label={t('accounts.filter')}
      prefix={t('accounts.filter')}
      value={acct}
      options={[{ value: 'all', label: t('history.filter.all') }, ...accountChoices.map((a) => ({ value: accountKey(a.provider, a.id), label: mixed ? providerAccount(a.provider, a.id) : accountName(a.id, a.provider) }))]}
      onchange={(v) => (acct = v)}
    />
  {/if}
  <Select label={t('history.filter.range')} value={String(range)} options={ranges.map((d) => ({ value: String(d), label: t(`history.range.${d}`) }))} onchange={(v) => (range = Number(v))} />
  <Select
    label={t('history.filter.status')}
    prefix={t('history.filter.status')}
    value={status}
    options={[{ value: 'all', label: t('history.status.all') }, { value: 'full', label: t('history.status.full') }, { value: 'high', label: t('history.status.high', { pct: fmtPct(highAt) }) }, { value: 'complete', label: t('history.status.complete') }]}
    onchange={(v) => (status = v as typeof status)}
  />
  <span class="spacer"></span>
  <Explain text={t('history.lead')} link={t('history.explain')} />
</div>

{#if view}
  <div class="card stats">
    <div class="strip">
      <div class="cell">
        <span class="lab">{t('history.stat.windows')}</span>
        <b class="val">{fmtInt(stats.n)}</b>
        <span class="sub">{t('history.stat.scope', { range: t(`history.range.${loaded}`), window: lower(windowLabel(win)) })}</span>
      </div>
      <div class="cell">
        <span class="lab">{t('history.stat.full')}</span>
        <b class="val">{fmtInt(stats.full)}</b>
        {#if stats.fullMinutes > 0}<span class="sub">{t('history.stat.fullSub', { d: fmtDuration(stats.fullMinutes * 60000) })}</span>{/if}
      </div>
      <div class="cell">
        <span class="lab">{t('history.stat.peak')}</span>
        <b class="val">{stats.avg === null ? '—' : fmtPct(stats.avg)}</b>
        {#if stats.median !== null}<span class="sub">{t('history.stat.peakSub', { m: fmtPct(stats.median), max: fmtPct(stats.max ?? 0) })}</span>{/if}
      </div>
      <div class="cell">
        <span class="lab">{t('history.stat.toFull')}</span>
        <b class="val">{stats.toFull === null ? '—' : fmtSpan(stats.toFull)}</b>
        <span class="sub">{t('history.stat.toFullSub')}</span>
      </div>
    </div>
  </div>

  {#if series.some((s) => s.capacity)}
    <section class="card capacity">
      <div class="cap-head">
        <h2>{t('history.cap.title')}</h2>
        <span class="sub">{t('history.cap.note')}</span>
        <!-- worked out from every window watched to its end, whatever the status filter keeps -->
        {#if status !== 'all'}<span class="sub">{t('history.cap.allStates')}</span>{/if}
        <span class="spacer"></span>
        <Explain text={t('history.stat.capacityHelp')} link={t('history.cap.how')} />
      </div>
      {#each series.filter((s) => s.capacity) as s (s.provider + (s.account ?? '') + s.limit_id)}
        {@const c = s.capacity!}
        <div class="cap-row">
          <span class="cap-name brandname"><BrandIcon provider={s.provider} size={13} color={markTint(s.provider)} />{limitWindow(nameOf(s), s.window)}</span>
          <b class="cap-val num">≈ {fmtMoney(c.median_usd)}</b>
          <span class="cap-range num">{t('history.stat.capacitySub', { n: c.windows, min: fmtMoney(c.min_usd), max: fmtMoney(c.max_usd) })}</span>
        </div>
      {/each}
    </section>
  {/if}

  <div class="grid">
    <section class="card">
      <div class="legend" aria-hidden="true">
        <span><i class="sw complete"></i>{t('history.legend.complete')}</span>
        <span><i class="sw partial"></i>{t('history.legend.partial')}</span>
        <span><i class="sw full"></i>{t('history.legend.full')}</span>
        <span><i class="sw running"></i>{t('history.legend.running')}</span>
      </div>
      <!-- the status filter applies to the charts too: no matching window, no empty chart -->
      {#if rows.length === 0}
        <p class="muted empty">{t(series.length ? 'history.none' : 'history.empty')}</p>
      {/if}
      {#each series as s (s.provider + (s.account ?? '') + s.limit_id)}
        {@const shownW = s.windows.filter((w) => kept.has(keyOf(s, w)))}
        {#if shownW.length}
        <div class="chart">
          {#if series.length > 1}<h3 class="brandname"><BrandIcon provider={s.provider} color={markTint(s.provider)} />{nameOf(s)}</h3>{/if}
          <WindowHistory
            windows={shownW}
            fromMs={chartFrom}
            toMs={view.history.to_ms}
            resetKey={`${loaded}:${win}:${chosen}:${acct}`}
            height={190}
            ariaLabel={limitWindow(nameOf(s), win)}
          />
        </div>
        {/if}
      {/each}
    </section>
    <section class="card">
      <h2>{t('history.dist')}</h2>
      <ul class="dist" aria-label={t('history.dist')}>
        {#each buckets as b (b.label)}
          <li>
            <span class="lbl">{b.full ? b.label : i18n.lang === 'tr' ? `%${b.label}` : `${b.label} %`}</span>
            <span class="track" aria-hidden="true"><span class="fill" class:full={b.full} style="width:{(b.n / bucketTop) * 100}%"></span></span>
            <span class="num">{fmtInt(b.n)}</span>
          </li>
        {/each}
      </ul>
    </section>
  </div>

  <section class="card table-card">
    <div class="pad head">
      <h2>{t('history.table')}</h2>
      <!-- where a sortable column makes way, its order is still picked here -->
      {#if rows.length > 1}
        <span class="narrow-sort">
          <Select
            label={t('table.sort')}
            prefix={t('table.sort')}
            value={sortKey}
            options={(['start', 'peak', 'toFull', 'local'] as const).map((k) => ({ value: k, label: t(`history.col.${k}`) }))}
            onchange={(v) => {
              sortKey = v as typeof sortKey
              sortDesc = true
            }}
          />
        </span>
      {/if}
    </div>
    {#if rows.length === 0}
      <p class="muted pad empty">{t('history.none')}</p>
    {:else}
      <div class="scroll" use:fitColumns={['opt', 'opt2', 'opt3', 'opt4']}>
        <table>
          <thead>
            <tr>
              {#if series.length > 1 || accountsShown}<th scope="col">{t('history.col.provider')}</th>{/if}
              <th scope="col" aria-sort={ariaSort('start')}><button class="sort" onclick={() => sortBy('start')}>{t('history.col.start')}{sortKey === 'start' ? (sortDesc ? ' ↓' : ' ↑') : ''}</button></th>
              <th scope="col" class="opt2">{t('history.col.end')}</th>
              <th scope="col" class="num" aria-sort={ariaSort('peak')}><button class="sort" onclick={() => sortBy('peak')}>{t('history.col.peak')}{sortKey === 'peak' ? (sortDesc ? ' ↓' : ' ↑') : ''}</button></th>
              <th scope="col">{t('history.col.status')}</th>
              <th scope="col" class="num" data-col="toFull" class:opt3={sortKey === 'local'} class:opt4={sortKey !== 'toFull'} aria-sort={ariaSort('toFull')}><button class="sort" onclick={() => sortBy('toFull')}>{t('history.col.toFull')}{sortKey === 'toFull' ? (sortDesc ? ' ↓' : ' ↑') : ''}</button></th>
              <th scope="col" class="num" data-col="local" class:opt3={sortKey !== 'local'} title={t('history.localHelp')} aria-sort={ariaSort('local')}><button class="sort" onclick={() => sortBy('local')}>{t('history.col.local')}{sortKey === 'local' ? (sortDesc ? ' ↓' : ' ↑') : ''}</button></th>
              <th scope="col" class="num opt" data-col="readings">{t('history.col.readings')}</th>
              <th scope="col" class="row-more"><span class="sr-only">{t('table.more')}</span></th>
            </tr>
          </thead>
          <tbody>
            {#each visible as w (keyOf(w, w))}
              {@const st = stateOf(w)}
              <tr>
                {#if series.length > 1 || accountsShown}<td><span class="brandname" title={nameOf(w)}><BrandIcon provider={w.provider} size={13} color={markTint(w.provider)} /><span class="clip">{nameOf(w)}</span></span></td>{/if}
                <td>{fmtDateTime(startOf(w))}</td>
                <td class="opt2">
                  {fmtDateTime(w.end_ms ?? w.resets_at_ms ?? w.last_ms)}
                  {#if early(w)}<span class="subtle small trail">{t('history.state.early')}</span>{/if}
                </td>
                <td class="num">
                  <BarValue pct={w.peak_pct} tone={w.full ? 'critical' : 'series'} text="{w.complete || w.full || w.in_progress ? '' : '≥ '}{fmtPct(w.peak_pct)}" />
                </td>
                <td class="status">
                  <span class="state {st}"><i></i>{t(`history.state.${st}`)}</span>
                  {#if w.full_minutes}<span class="subtle small under">{t('history.state.fullFor', { d: fmtDuration(w.full_minutes * 60000) })}</span>{/if}
                  {#if early(w)}<span class="subtle small trail early">{t('history.state.early')}</span>{/if}
                </td>
                <td class="num" class:opt3={sortKey === 'local'} class:opt4={sortKey !== 'toFull'}>{toFull(w) === null ? '—' : fmtSpan(toFull(w)!)}</td>
                <td class="num local" class:opt3={sortKey !== 'local'}>
                  {#if w.local.requests === 0}—{:else}{fmtCompact(w.local.tokens)} <span class="subtle trail">{fmtMoney(w.local.cost_usd)}</span>{/if}
                </td>
                <td class="num opt">{fmtInt(w.readings)}</td>
                <td class="row-more">
                  <RowMore
                    title={nameOf(w)}
                    sub={t('history.tip.span', { from: fmtDateTime(startOf(w)), to: fmtDateTime(w.end_ms ?? w.resets_at_ms ?? w.last_ms) })}
                    items={[
                      { col: 'toFull', label: t('history.col.toFull'), value: toFull(w) === null ? '—' : fmtSpan(toFull(w)!) },
                      { col: 'local', label: t('history.col.local'), value: w.local.requests === 0 ? '—' : fmtCompact(w.local.tokens), extra: w.local.requests === 0 ? '' : fmtMoney(w.local.cost_usd) },
                      { col: 'readings', label: t('history.col.readings'), value: fmtInt(w.readings) },
                    ]}
                  />
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
      {#if rows.length > 30}
        <div class="pad foot"><button class="btn ghost small" onclick={() => (showAll = !showAll)}>{showAll ? t('tools.showLess') : t('tools.showAll', { n: rows.length })}</button></div>
      {/if}
    {/if}
  </section>
{:else if failed}
  <div class="banner error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
{:else}
  <p class="muted small">{t('common.loading')}</p>
{/if}

<style>
  section {
    margin-bottom: 16px;
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 12px;
    margin-bottom: 16px;
  }
  .spacer {
    flex: 1;
  }
  /* four numbers as one strip: two by two, then one under another, never three over one */
  .stats {
    padding: 0;
    overflow: hidden;
    margin-bottom: 16px;
  }
  .strip {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 1px;
    background: var(--hairline);
  }
  @container main (max-width: 760px) {
    .strip {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
  @container main (max-width: 420px) {
    .strip {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .cell {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    padding: 16px 18px;
    background: var(--surface);
  }
  .lab,
  .sub {
    font-size: 12px;
    color: var(--ink-3);
  }
  .val {
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }
  /* no clipping here: the note opens below its link */
  .capacity {
    padding: 0;
  }
  .cap-head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 6px 12px;
    padding: 14px 18px 12px;
    border-bottom: 0.5px solid var(--hairline);
  }
  .cap-head h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 650;
  }
  .cap-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 280px);
    align-items: baseline;
    gap: 4px 20px;
    padding: 13px 18px;
  }
  @container main (max-width: 640px) {
    .cap-row {
      grid-template-columns: minmax(0, 1fr) auto;
    }
    .cap-row .cap-range {
      grid-column: 1 / -1;
      text-align: left;
    }
  }
  .cap-row + .cap-row {
    border-top: 0.5px solid var(--hairline);
  }
  .cap-name {
    min-width: 0;
    font-size: 13px;
    font-weight: 600;
  }
  .cap-val {
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .cap-range {
    font-size: 12px;
    color: var(--ink-3);
    text-align: right;
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(260px, 1fr);
    gap: 16px;
    align-items: start;
    margin-bottom: 16px;
  }
  @container main (max-width: 1040px) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .grid section {
    margin: 0;
  }
  .chart + .chart {
    margin-top: 18px;
  }
  h3 {
    font-size: 13px;
    font-weight: 600;
    margin: 0 0 6px;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 16px;
    font-size: 12px;
    color: var(--ink-2);
    margin-bottom: 12px;
  }
  .legend span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .sw {
    width: 12px;
    height: 12px;
    border-radius: 3px;
    display: inline-block;
    background: var(--s1);
  }
  .sw.partial {
    background: repeating-linear-gradient(45deg, var(--s1) 0 2px, var(--surface) 2px 4px);
    box-shadow: inset 0 0 0 1px var(--s1);
  }
  .sw.full {
    background: var(--critical);
  }
  .sw.running {
    opacity: 0.55;
  }
  .empty {
    padding: 24px 0;
  }
  .dist {
    list-style: none;
    margin: 10px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  .dist li {
    display: grid;
    grid-template-columns: 64px 1fr 40px;
    gap: 10px;
    align-items: center;
    font-size: 13px;
  }
  .dist .track {
    height: 10px;
    border-radius: 4px;
    background: var(--surface-hover);
    overflow: hidden;
  }
  .dist .fill {
    display: block;
    height: 100%;
    border-radius: 4px;
    background: var(--s1);
  }
  .dist .fill.full {
    background: var(--critical);
  }
  .table-card {
    padding: 6px 0;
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
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .head h2 {
    flex: 1;
    margin: 0;
  }
  .narrow-sort {
    display: none;
  }
  @container main (max-width: 890px) {
    .narrow-sort {
      display: block;
    }
  }
  .foot {
    padding-bottom: 10px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
    margin-top: 8px;
  }
  th,
  td {
    padding: 7px 10px;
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
  tbody tr:last-child td {
    border-bottom: 0;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .sort {
    border: 0;
    background: transparent;
    padding: 0;
    font: inherit;
    color: inherit;
    text-align: inherit;
  }
  .sort:hover {
    color: var(--ink);
  }
  .state {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .state i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--s1);
  }
  .state.full i {
    background: var(--critical);
  }
  .state.partial i {
    background: transparent;
    box-shadow: inset 0 0 0 1.5px var(--s1);
  }
  .state.running i {
    opacity: 0.55;
  }
  .clip {
    max-width: 160px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* shown under the status, in line with its label, once the end column has made way */
  /* how long a filled limit stayed at 100%, under its status in line with the label */
  .under {
    display: block;
    margin-left: 14px;
  }
  .early {
    display: none;
  }
  /* a narrow page drops columns in turn instead of scrolling sideways, the readings first */
  @container main (max-width: 1090px) {
    .opt {
      display: none;
    }
    .clip {
      max-width: 130px;
    }
  }
  @container main (max-width: 1040px) {
    th,
    td {
      padding-left: 8px;
      padding-right: 8px;
    }
  }
  /* then the end, derived from the start but for an early reset */
  @container main (max-width: 1010px) {
    .opt2 {
      display: none;
    }
    .early {
      display: block;
      margin-left: 14px;
    }
  }
  .scroll:global([data-fit~='opt2']) .early {
    display: block;
    margin-left: 14px;
  }
  /* then the local usage, or the time to fill when the table is sorted by local usage */
  @container main (max-width: 890px) {
    .opt3 {
      display: none;
    }
  }
  /* narrower than the smallest window, as in a side panel: the provider keeps only its mark, then the time to fill goes */
  @container main (max-width: 740px) {
    .brandname .clip {
      display: none;
    }
  }
  @container main (max-width: 640px) {
    .opt4 {
      display: none;
    }
    /* sorted by time to fill or local use, that column stays: its heading and its cost go on two lines */
    th[data-col] .sort {
      white-space: normal;
    }
    .local .trail {
      display: block;
      margin-left: 0;
    }
  }
  @container main (max-width: 600px) {
    .status {
      white-space: normal;
    }
    /* a state over two lines keeps its dot by the first */
    .state {
      align-items: flex-start;
    }
    .state i {
      flex: none;
      margin-top: 6px;
    }
  }
  /* the button that shows what the row has dropped, from the first step on */
  .table-card th.row-more,
  .table-card td.row-more {
    display: none;
    width: 26px;
    padding-left: 0;
    padding-right: 14px;
  }
  @container main (max-width: 1090px) {
    .table-card th.row-more,
    .table-card td.row-more {
      display: table-cell;
    }
  }
  /* while the details button is hidden, the column before it is the last one and keeps the card's inset */
  @container main not (max-width: 1090px) {
    .table-card :is(th, td):has(+ .row-more) {
      padding-right: 20px;
    }
  }
</style>
