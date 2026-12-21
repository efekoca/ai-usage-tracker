<script lang="ts">
  import { accountOf, app, latest, markTint, navigate, tint, toolColor } from '../lib/store.svelte'
  import { api, type Accuracy, type LimitView, type Provider, type TimeSeries, type Tips } from '../lib/api'
  import { fmtCompact, fmtDate, fmtDuration, fmtHour, fmtLimit, fmtMoney, fmtPct, fmtTime, fmtWhen, hourLabels, limitName, limitShown, limitWindow, listText, t, toolLabel, weekdayNames, windowLabel } from '../lib/i18n.svelte'
  import { elapsedPct, groupLimits, kindAt, pickHeadline } from '../lib/limitRows'
  import { createTimeZoom, dayBounds, effectiveFullRange, formatBucketTip, type TimeAxisProps } from '../lib/timeZoom.svelte'
  import { formatTip } from '../lib/tips'
  import StatTile from '../components/StatTile.svelte'
  import Segmented from '../components/Segmented.svelte'
  import AreaChart, { type CompareSeries } from '../components/charts/AreaChart.svelte'
  import BarList from '../components/charts/BarList.svelte'
  import AccuracyBadge from '../components/AccuracyBadge.svelte'
  import BrandIcon from '../components/BrandIcon.svelte'
  import Icon from '../components/Icon.svelte'
  import PlanValue from '../components/PlanValue.svelte'
  import BudgetCard from '../components/BudgetCard.svelte'
  import LimitNotices from '../components/LimitNotices.svelte'
  import LiveCaches from '../components/LiveCaches.svelte'
  import EmptyState from '../components/EmptyState.svelte'

  let metric: 'tokens' | 'cost' = $state(app.settings?.primary_metric ?? 'tokens')
  let compareOn = $state(false)
  let zoomedCompare = $state<{ key: string; series: TimeSeries } | null>(null)
  let covered = $state<Provider[]>([])
  let tips = $state<Tips | null>(null)
  let now = $state(Date.now())

  $effect(() => {
    const id = setInterval(() => (now = Date.now()), 30_000)
    return () => clearInterval(id)
  })

  $effect(() => {
    void app.tick
    const period = $state.snapshot(app.period)
    const filter = $state.snapshot(app.filter)
    return latest(
      () => api.tips(period, filter),
      (d) => (tips = d),
      () => (tips = null),
    )
  })

  const r = $derived(app.report)
  const toolsPresent = $derived((r?.by_tool ?? []).map((g) => g.key).filter((k) => k in toolColor).sort())
  const series = $derived(toolsPresent.map((k) => ({ key: k, label: toolLabel(k), color: toolColor[k] })))
  const points = $derived(r?.hourly.length ? r.hourly : (r?.daily ?? []))
  const baseDates = $derived(r?.hourly.length ? r.hourly.map((h) => String(h.hour)) : (r?.daily ?? []).map((d) => d.date))
  const baseValues = $derived(points.map((d) => (metric === 'tokens' ? d.by_tool : d.cost_by_tool)))
  const baseBounds = $derived.by(() => {
    if (r?.hourly.length) {
      const start = new Date(r.range.from_ms)
      const y = start.getFullYear()
      const m = start.getMonth()
      const d = start.getDate()
      return r.hourly.map((h) => {
        const s = new Date(y, m, d, h.hour, 0, 0, 0).getTime()
        return [s, s + 3_600_000] as [number, number]
      })
    }
    return (r?.daily ?? []).map((d) => dayBounds(d.date))
  })
  const fullRange = $derived(r ? effectiveFullRange(r.range) : null)
  const tz = createTimeZoom(() => ({
    kind: 'usage',
    full: fullRange,
    filter: $state.snapshot(app.filter),
    tick: app.tick,
    resetKey: JSON.stringify(app.period),
  }))
  const dates = $derived(tz.series ? tz.series.points.map((p) => String(p.start_ms)) : baseDates)
  const values = $derived(
    tz.series ? tz.series.points.map((p) => (metric === 'tokens' ? (p.by_tool ?? {}) : (p.cost_by_tool ?? {}))) : baseValues,
  )
  const overviewSeries = $derived(
    baseValues.map((row) => series.reduce((acc, s) => acc + (row[s.key] ?? 0), 0)),
  )
  const hasPrevious = $derived((r?.previous_series?.length ?? 0) > 0)
  const activeZoomKey = $derived(
    tz.series && r ? `${tz.series.from_ms}:${tz.series.to_ms}:${tz.series.resolution}:${r.days_in_range}` : '',
  )
  // Drive shifted comparison strictly from the debounced `tz.series` using calendar-day shifting (DST-safe)
  $effect(() => {
    const rep = r
    const cur = tz.series
    const key = activeZoomKey
    if (!compareOn || !rep || !hasPrevious || !cur || !key || rep.days_in_range <= 0) {
      zoomedCompare = null
      return
    }
    const filter = $state.snapshot(app.filter)
    return latest(
      () => api.timeSeries('usage', cur.from_ms, cur.to_ms, filter, rep.days_in_range),
      (s) => (zoomedCompare = { key, series: s }),
      () => (zoomedCompare = null),
    )
  })
  const compareSeries = $derived.by((): CompareSeries | null => {
    if (!compareOn || !r || !hasPrevious) return null
    // Never overlay daily `previous_series` onto a zoomed/sub-day chart while zoomed comparison is loading
    if (tz.view || tz.series) {
      if (!tz.series || !zoomedCompare || zoomedCompare.key !== activeZoomKey) return null
      const cmp = zoomedCompare.series
      if (cmp.resolution !== tz.series.resolution) return null
      const pts = cmp.points
      return {
        label: t('chart.compare.previous'),
        values: tz.series.points.map((_, i) => {
          const p = pts[i]
          if (!p) return null
          const bag = metric === 'tokens' ? (p.by_tool ?? {}) : (p.cost_by_tool ?? {})
          return Object.values(bag).reduce((a, v) => a + v, 0)
        }),
        byKey: tz.series.points.map((_, i) => {
          const p = pts[i]
          return p ? (metric === 'tokens' ? (p.by_tool ?? {}) : (p.cost_by_tool ?? {})) : {}
        }),
        dates: tz.series.points.map((_, i) => {
          const p = pts[i]
          return p ? formatBucketTip(p.start_ms, p.end_ms, cmp.resolution) : ''
        }),
      }
    }
    const prev = r.previous_series ?? []
    if (!prev.length) return null
    return {
      label: t('chart.compare.previous'),
      values: prev.map((p) => (metric === 'tokens' ? p.tokens : p.cost_usd)),
      byKey: prev.map((p) => (metric === 'tokens' ? (p.by_tool ?? {}) : (p.cost_by_tool ?? {}))),
      dates: prev.map((p, i) => (r.hourly.length ? `${fmtDate(p.date, 'short')} ${fmtHour(i)}` : fmtDate(p.date, 'short'))),
    }
  })
  const timeAxis = $derived<TimeAxisProps | null>(
    fullRange
      ? {
          full: fullRange,
          view: tz.view,
          resolution: tz.series ? tz.series.resolution : r?.hourly.length ? '1h' : 'day',
          starts: tz.series ? tz.series.points.map((p) => p.start_ms) : baseBounds.map((b) => b[0]),
          ends: tz.series ? tz.series.points.map((p) => p.end_ms) : baseBounds.map((b) => b[1]),
          overviewSeries,
          overviewRows: baseValues,
          onview: tz.setView,
        }
      : null,
  )
  const labels = $derived(r?.hourly.length ? hourLabels : {})
  const fmt = $derived(metric === 'tokens' ? fmtCompact : (v: number) => fmtMoney(v, { compact: true }))
  const hasClaude = $derived(toolsPresent.includes('claude_code'))
  const unpriced = $derived(r?.unpriced_models ?? [])
  const cataloged = $derived(r?.catalog_models ?? [])
  // a cost with nothing priced has no figure, and one with part of it unpriced is a floor; comparing periods with unpriced requests mixes scopes
  const allUnpriced = $derived(!!r && r.totals.events > 0 && r.totals.unpriced_events === r.totals.events)
  const costValue = $derived(!r ? '—' : allUnpriced ? '—' : `${r.totals.unpriced_events > 0 ? '≥ ' : ''}${fmtMoney(r.totals.cost_usd)}`)
  const costComparable = $derived(!!r && (r.totals.unpriced_events ?? 0) === 0 && (r.previous.unpriced_events ?? 0) === 0)

  const mode = $derived(app.settings?.limit_display ?? 'used')
  const warnAt = $derived(app.settings?.widget.warn_at ?? 70)
  const highAt = $derived(app.settings?.widget.high_at ?? 90)
  const level = (pct: number) => (pct >= 99.5 ? 'full' : pct >= highAt ? 'high' : pct >= warnAt ? 'warn' : 'ok')
  const ago = (ms: number | null) => (ms === null ? '' : fmtDuration(now - ms))
  const limitRows = $derived(
    groupLimits(app.limits.filter((l) => l.active))
      .map((g) => ({ g, pick: pickHeadline(g.rows, now) }))
      .filter((x): x is { g: (typeof x)['g']; pick: NonNullable<(typeof x)['pick']> } => x.pick !== null),
  )
  const newestObserved = $derived.by(() => {
    const times = limitRows.flatMap(({ g }) => g.rows.map((r) => r.observed_ms)).filter((ms): ms is number => ms !== null)
    return times.length ? Math.max(...times) : null
  })

  const accuracy = $derived.by(() => {
    const by = r?.by_accuracy ?? {}
    const kinds = (['estimated', 'captured', 'exact'] as Accuracy[]).filter((k) => (by[k] ?? 0) > 0)
    const total = kinds.reduce((a, k) => a + by[k], 0)
    return {
      kind: kinds[0] ?? 'exact',
      detail: kinds.length > 1 ? listText(kinds.map((k) => `${t(`acc.${k}`)} ${fmtPct((by[k] / total) * 100, 0)}`)) : '',
    }
  })

  const topTip = $derived(tips?.tips[0] ? formatTip(tips.tips[0]) : null)

  /** The window of a provider that fills soonest at its pace, whichever one heads the row. */
  function soonestFill(rows: LimitView[]): { row: LimitView; at: number } | null {
    let best: { row: LimitView; at: number } | null = null
    for (const r of rows) {
      const at = r.forecast?.kind === 'fills' ? r.forecast.fills_at_ms : null
      if (kindAt(r, now) !== 'current' || at === null || (r.used_pct ?? 0) >= 99.5) continue
      if (!best || at < best.at) best = { row: r, at }
    }
    return best
  }

  function secondaryText(l: LimitView): string {
    const k = kindAt(l, now)
    const used = Math.max(0, Math.min(100, l.used_pct ?? 0))
    if (k === 'current' || k === 'estimate') return `${k === 'estimate' ? '≈ ' : ''}${fmtLimit(used, mode)}`
    if (k === 'outdated') return `${l.observed_ms ? `${t('limits.row.ago', { t: ago(l.observed_ms) })} ` : ''}${fmtLimit(used, mode)}`
    if (k === 'locked') return t('limits.row.locked')
    if (k === 'unused') return t('limits.row.unused')
    return l.state === 'reset' ? t('limits.row.waiting') : t('limits.row.noPct')
  }
</script>

<!-- Limits and live caches stay visible even when the chosen period has no usage. -->
<section class="card limits-card">
  <div class="card-head">
    <h2>{t('overview.limitsNow')}</h2>
    {#if newestObserved}<span class="subtle small">{t('limits.observed', { t: ago(newestObserved) })}</span>{/if}
    <span class="spacer"></span>
    <button class="btn ghost small" aria-label={t('overview.openLimits')} title={t('overview.openLimits')} onclick={() => navigate('limits', { from: true })}>
      {t('nav.limits')}<Icon name="chevron" size={13} />
    </button>
  </div>
  <LimitNotices bind:covered />
  {#if limitRows.length === 0 && covered.length === 0}
    <p class="muted small">{t('limits.none')}</p>
  {:else if limitRows.length > 0}
    <div class="lrows">
      {#each limitRows as { g, pick } (g.key)}
        {@const main = pick.main}
        {@const k = kindAt(main, now)}
        {@const used = Math.max(0, Math.min(100, main.used_pct ?? 0))}
        {@const color = tint(g.provider)}
        {@const fill = soonestFill([main, ...pick.rest])}
        <div class="lrow">
          <div class="ltop">
            <span class="lwho">
              <BrandIcon provider={g.provider} size={13} color={markTint(g.provider)} />
              <span>{limitName(g.provider, g.limit_id, accountOf(main))}</span>
            </span>
            <span class="lwin">{windowLabel(main.window)}</span>
            {#if k === 'current' || k === 'estimate'}
              <b class="lval num" class:full={k === 'current' && used >= 99.5}>{k === 'estimate' ? '≈ ' : ''}{fmtLimit(used, mode)}</b>
            {:else if k === 'outdated'}
              <span class="lval num muted" title={t('limits.state.behind.help')}>{#if main.observed_ms}{t('limits.row.ago', { t: ago(main.observed_ms) })}{' '}{/if}{fmtLimit(used, mode)}</span>
            {:else if k === 'locked'}
              <span class="lval muted icon-text"><Icon name="lock" size={13} />{t('limits.row.locked')}</span>
            {:else if k === 'unused'}
              <span class="lval muted">{t('limits.row.unused')}</span>
            {:else}
              <span class="lval muted">{main.state === 'reset' ? t('limits.row.waiting') : t('limits.row.noPct')}</span>
            {/if}
            <span class="spacer"></span>
            {#if k === 'current' && main.resets_at}
              <span class="lwhen" title={fmtTime(main.resets_at * 1000)}>{t('limits.resetsIn', { t: fmtDuration(main.resets_at * 1000 - now) })}</span>
            {:else if (k === 'current' || k === 'waiting') && main.observed_ms}
              <span class="lwhen">{t('limits.observed', { t: ago(main.observed_ms) })}</span>
            {:else if k === 'estimate'}
              <span class="lwhen">{t('limits.row.estimate')}</span>
            {/if}
          </div>
          {#if k === 'current' || k === 'estimate' || k === 'outdated'}
            {@const ran = k === 'current' ? elapsedPct(main, now) : null}
            {@const mark = ran === null ? null : limitShown(ran, mode)}
            <div class="bar-wrap">
              <div class="track" role="meter" aria-label={limitWindow(limitName(g.provider, g.limit_id, accountOf(main)), main.window)} aria-valuemin="0" aria-valuemax="100" aria-valuenow={limitShown(used, mode)} aria-valuetext={fmtLimit(used, mode)}>
                <span class="fill {k === 'outdated' ? 'old' : level(used)}" style:width="{limitShown(used, mode)}%" style:--fill={color}></span>
              </div>
              {#if mark !== null}
                <span
                  class="pace-mark"
                  style:left="{mark}%"
                  title={t(mode === 'remaining' ? 'limits.pace.remaining' : 'limits.pace.used', { time: fmtPct(mark), pct: fmtPct(limitShown(used, mode)) })}
                ></span>
              {/if}
            </div>
          {/if}
          {#if pick.rest.length || fill}
            <div class="lsub small">
              {#if fill}
                <span class="fills icon-text" title={t('forecast.help')}
                  ><Icon name="warning" size={12} />{fill.row === main ? t('forecast.fillsShort', { t: fmtWhen(fill.at) }) : t('forecast.fillsWindow', { w: windowLabel(fill.row.window), t: fmtWhen(fill.at) })}</span
                >
              {/if}
              {#each pick.rest as w (w.window + w.source)}
                <span class="subtle" title={w.resets_at ? fmtTime(w.resets_at * 1000) : ''}>{windowLabel(w.window)} <span class="num">{secondaryText(w)}</span></span>
              {/each}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</section>

<LiveCaches strip />

{#if !r || r.totals.events === 0}
  <!-- a report that failed leaves the banner's error, not an endless wait -->
  {#if !r && app.loading}
    <p class="muted">{t('common.loading')}</p>
  {:else if r}
    <div class="empty-period"><EmptyState /></div>
  {/if}
  <!-- these read their own 30 days and month, so an empty, unread or still loading period does not hide them -->
  <PlanValue compact />
  {#if (app.settings?.monthly_budget_usd ?? 0) > 0}<BudgetCard />{/if}
{:else}
  <section class="tiles card">
    <StatTile hero label={t('overview.totalTokens')} hint={hasClaude ? t('overview.excludesAux') : ''} value={fmtCompact(r.totals.total_tokens)} current={r.totals.total_tokens} previous={r.previous.total_tokens}>
      <AccuracyBadge kind={accuracy.kind} detail={accuracy.detail} />
    </StatTile>
    <StatTile hero label={t('metric.apiEq')} hint={t('metric.apiEq.help')} value={costValue} current={costComparable ? r.totals.cost_usd : null} previous={costComparable ? r.previous.cost_usd : null}>
      {#if unpriced.length}
        <button class="inline-link" title={unpriced.join(', ')} onclick={() => navigate('settings:pricing', { from: true })}>{t('overview.excludedModels', { n: unpriced.length })}</button>
      {/if}
      {#if cataloged.length}
        <button class="inline-link" title={cataloged.join(', ')} onclick={() => navigate('settings:pricing', { from: true })}>{t('overview.catalogShort', { n: cataloged.length })}</button>
      {/if}
    </StatTile>
  </section>

  <section class="card">
    <div class="card-head">
      <h2>{t('overview.trend')}</h2>
      <span class="spacer"></span>
      {#if hasPrevious}
        <button
          type="button"
          class="btn ghost small cmp-toggle"
          class:active={compareOn}
          aria-pressed={compareOn}
          title={t('chart.compare.help')}
          onclick={() => (compareOn = !compareOn)}
        ><i class="dash-mark" aria-hidden="true"></i>{t('chart.compare')}</button>
      {/if}
      <Segmented label={t('overview.trend')} options={[{ value: 'tokens', label: t('metric.tokens') }, { value: 'cost', label: t('metric.cost') }]} bind:value={metric} />
    </div>
    <AreaChart
      {dates}
      {values}
      {...labels}
      {series}
      {timeAxis}
      compare={compareSeries}
      exportTitle={t('overview.trend')}
      format={fmt}
      ariaLabel="{t('overview.trend')}: {metric === 'tokens' ? fmtCompact(r.totals.total_tokens) : costValue}"
    />
  </section>

  <section class="card">
    <div class="card-head">
      <h2>{t('overview.byTool')}</h2>
      <span class="spacer"></span>
      <button class="btn ghost small" onclick={() => navigate('usage:projects', { from: true })}>
        {t('overview.seeProjects')}<Icon name="chevron" size={13} />
      </button>
    </div>
    <BarList
      ariaLabel={t('overview.byTool')}
      items={r.by_tool.map((g) => ({ key: g.key, label: toolLabel(g.key), value: metric === 'tokens' ? g.totals.total_tokens : g.totals.cost_usd, color: toolColor[g.key] }))}
      format={fmt}
    />
    {#if r.peak_hour !== null || r.peak_weekday !== null}
      <div class="facts small muted">
        {#if r.peak_hour !== null}<span>{t('overview.peakHour')}: <b>{fmtHour(r.peak_hour)}</b></span>{/if}
        {#if r.peak_weekday !== null}<span>{t('overview.peakDay')}: <b>{weekdayNames()[r.peak_weekday]}</b></span>{/if}
      </div>
    {/if}
  </section>

  <PlanValue compact />

  {#if (app.settings?.monthly_budget_usd ?? 0) > 0}<BudgetCard />{/if}

  {#if topTip}
    <article class="card tip-card">
      <span class="mark" aria-hidden="true"><Icon name={topTip.icon} size={16} /></span>
      <div class="tip-copy">
        <h3>{topTip.title}</h3>
        <p class="tip-body">{topTip.body}</p>
      </div>
      <div class="tip-aside">
        {#if topTip.amount}
          <div class="tip-metric">
            <b class="num">{topTip.amount}</b>
            {#if topTip.share}<span class="subtle small">{t('tips.share', { pct: topTip.share })}</span>{/if}
          </div>
        {/if}
        <button class="btn ghost small" onclick={() => navigate('efficiency:tips', { from: true })}>
          {t('overview.seeTips')}<Icon name="chevron" size={13} />
        </button>
      </div>
    </article>
  {/if}
{/if}

<style>
  .empty-period {
    margin-bottom: 16px;
  }
  section,
  .tip-card {
    margin-bottom: 16px;
  }
  .card-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    margin-bottom: 12px;
    min-height: 28px;
  }
  .cmp-toggle {
    gap: 6px;
    border: 0.5px solid var(--hairline);
    color: var(--ink-2);
  }
  .cmp-toggle.active {
    background: color-mix(in srgb, var(--accent) 12%, var(--surface-2));
    border-color: color-mix(in srgb, var(--accent) 40%, var(--hairline));
    color: var(--ink);
  }
  .dash-mark {
    width: 12px;
    height: 0;
    border-top: 2px dashed currentColor;
    display: inline-block;
  }
  .spacer {
    flex: 1;
  }
  .lrows {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .lrow {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .ltop {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px 10px;
    line-height: 1.25;
  }
  .lwho {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
  }
  .lwho :global(.brand) {
    vertical-align: 0;
  }
  .lwin {
    font-size: 13px;
    color: var(--ink-2);
  }
  .lval {
    font-size: 13.5px;
  }
  b.lval {
    font-weight: 650;
  }
  /* as the limit cards write a full window */
  b.lval.full {
    color: var(--bad-ink);
  }
  .lval.muted {
    font-size: 12.5px;
  }
  .lwhen {
    font-size: 12px;
    color: var(--ink-3);
  }
  .bar-wrap {
    position: relative;
  }
  .track {
    height: 6px;
    border-radius: 3px;
    background: var(--surface-hover);
    overflow: hidden;
  }
  .bar-wrap .pace-mark {
    position: absolute;
    top: -3px;
    bottom: -3px;
    width: 2px;
    margin-left: -1px;
    border-radius: 1px;
    background: var(--ink);
    box-shadow: 0 0 0 1.5px var(--surface);
  }
  .fill {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--fill, var(--accent));
    transition: width 600ms var(--ease);
  }
  .fill.warn {
    background: var(--serious);
  }
  .fill.high,
  .fill.full {
    background: var(--critical);
  }
  .fill.old {
    background: var(--ink-3);
    opacity: 0.45;
  }
  .lsub {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 14px;
  }
  .fills {
    color: var(--ink);
  }
  .fills :global(svg) {
    color: var(--warn-ink);
  }
  .tiles {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 24px;
  }
  @container main (max-width: 620px) {
    .tiles {
      grid-template-columns: 1fr;
    }
  }
  .inline-link {
    display: inline-flex;
    align-items: center;
    padding: 1px 8px;
    border: 0;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent) 11%, transparent);
    color: var(--accent-text);
    font: inherit;
    font-size: 12px;
    font-weight: 500;
    transition: background var(--dur) var(--ease);
  }
  .inline-link:hover {
    background: color-mix(in srgb, var(--accent) 20%, transparent);
  }
  .facts {
    display: flex;
    gap: 14px;
    margin-top: 10px;
  }
  .tip-card {
    display: grid;
    grid-template-columns: 36px minmax(0, 1fr) auto;
    align-items: center;
    gap: 14px 18px;
  }
  .tip-card .mark {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    align-self: start;
    margin-top: 1px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink-2);
  }
  .tip-copy {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .tip-copy h3 {
    margin: 0;
    font-size: 14.5px;
    font-weight: 600;
    line-height: 1.3;
  }
  .tip-body {
    margin: 0;
    font-size: 13px;
    color: var(--ink-2);
    line-height: 1.5;
  }
  .tip-aside {
    display: flex;
    align-items: center;
    gap: 16px;
    padding-left: 18px;
    border-left: 0.5px solid var(--hairline);
  }
  .tip-metric {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 1px;
    text-align: right;
    white-space: nowrap;
  }
  .tip-metric b {
    font-size: 19px;
    font-weight: 650;
    letter-spacing: -0.02em;
    color: var(--ink);
  }
  @container main (max-width: 760px) {
    .tip-card {
      grid-template-columns: 36px minmax(0, 1fr);
    }
    .tip-aside {
      grid-column: 2;
      padding-left: 0;
      padding-top: 10px;
      border-left: 0;
      border-top: 0.5px solid var(--hairline);
      justify-content: space-between;
    }
    .tip-metric {
      align-items: flex-start;
      text-align: left;
    }
  }
</style>
