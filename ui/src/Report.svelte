<script lang="ts">
  // Rendered in a hidden window and saved as a PDF by the app.
  import { onMount, tick } from 'svelte'
  import { invoke } from '@tauri-apps/api/core'
  import { applyAppearance, nameAccount, toolColor } from './lib/store.svelte'
  import { api, providersOf, type Account, type ContextStats, type LimitView, type PlansFile, type PlanValue, type Provider, type Report, type Sessions, type Settings, type Totals } from './lib/api'
  import { valueRow, valueSplit } from './lib/plans'
  import { lastWeekRange } from './lib/periods'
  import { fmtCompact, fmtDate, fmtDateTime, fmtDec, fmtInt, fmtLimit, fmtMoney, fmtPct, fmtSpan, limitName, limitWindow, listText, localDate, t, toolLabel } from './lib/i18n.svelte'
  import Columns from './components/charts/Columns.svelte'

  const qs = new URLSearchParams(location.search)
  // opened without dates (only the dev preview does that), it shows last week
  const fallback = lastWeekRange(localDate())
  const from = qs.get('from') || fallback.from
  const to = qs.get('to') || fallback.to

  let s = $state<Settings | null>(null)
  let r = $state<Report | null>(null)
  // each part beside the usage report is `null` when it could not be read: the rest still prints, and that part says so
  let sessions = $state<Sessions | null>(null)
  let ctx = $state<ContextStats | null>(null)
  let limits = $state<LimitView[] | null>([])
  let plans = $state<PlansFile | null>(null)
  let accounts = $state<Account[] | null>([])
  /** Only the use that goes through a plan, as the Plans page counts it. */
  let worth = $state<PlanValue | null>(null)
  let failed = $state('')
  const part = <T,>(p: Promise<T>) => p.catch(() => null)

  onMount(async () => {
    // a page that fails while drawing must not be saved as a report either
    let broken = false
    const onError = () => (broken = true)
    window.addEventListener('error', onError)
    window.addEventListener('unhandledrejection', onError)
    try {
      s = await api.getSettings()
      applyAppearance(s, null)
      // paper is always light
      document.documentElement.dataset.theme = 'light'
      const period = { kind: 'custom' as const, from, to }
      ;[r, sessions, ctx, limits, plans, accounts, worth] = await Promise.all([
        api.report(period),
        part(api.sessions(period)),
        part(api.contextStats(period)),
        part(api.limits()),
        part(api.plans()),
        part(api.accounts()),
        part(api.planValue(period)),
      ])
    } catch (e) {
      failed = String(e)
    }
    await tick()
    await document.fonts.ready
    // let the charts measure their width and draw before printing; a hidden macOS window gets no frames
    await Promise.race([
      new Promise((res) => requestAnimationFrame(() => requestAnimationFrame(res))),
      new Promise((res) => setTimeout(res, 500)),
    ])
    // a page without its data must not be saved as a report
    window.removeEventListener('error', onError)
    window.removeEventListener('unhandledrejection', onError)
    invoke('report_ready', { ok: !failed && !broken }).catch(() => {})
  })

  const mode = $derived(s?.limit_display ?? 'used')
  const hideAll = $derived(!!s?.hide_project_names)
  const prompt = $derived(r ? r.totals.tokens.input + r.totals.tokens.cache_read + r.totals.tokens.cache_write : 0)
  const change = (cur: number, prev: number) => (prev > 0 ? ((cur - prev) / prev) * 100 : null)
  const series = $derived(
    (r?.by_tool ?? []).map((g) => ({ key: g.key, label: toolLabel(g.key), color: toolColor[g.key] ?? 'var(--s5)' })),
  )
  // a long period reads better by month than as hundreds of thin days
  const monthly = $derived((r?.daily.length ?? 0) > 92)
  const chart = $derived.by(() => {
    const daily = r?.daily ?? []
    if (!monthly) return { dates: daily.map((d) => d.date), values: daily.map((d) => d.by_tool) }
    const months = new Map<string, Record<string, number>>()
    for (const d of daily) {
      const sum = months.get(d.date.slice(0, 7)) ?? {}
      for (const [k, v] of Object.entries(d.by_tool)) sum[k] = (sum[k] ?? 0) + v
      months.set(d.date.slice(0, 7), sum)
    }
    return { dates: [...months.keys()].map((m) => `${m}-01`), values: [...months.values()] }
  })
  const topSessions = $derived([...(sessions?.sessions ?? [])].sort((a, b) => b.totals.cost_usd - a.totals.cost_usd).slice(0, 5))
  const projectLabel = (name: string, hidden: boolean, id: string | number | null) =>
    hideAll || hidden ? `${t('projects.hidden')}${id !== null ? ` #${id}` : ''}` : name || t('projects.noProject')

  // the use and prices are the Plans page's: a model of another provider used through a tool is no plan's use. The plan is paid for every day of the period.
  const days = $derived(r ? r.days_in_range : 7)
  const shareOf = (usd: number | null) => (usd !== null && usd > 0 ? (usd * days) / (365.25 / 12) : null)
  const valueIn = $derived({ plans, settings: s, accounts: accounts ?? [], value: worth })
  function value(p: Provider) {
    const m = (accounts ?? []).some((a) => a.provider === p) ? valueSplit(valueIn, p) : null
    if (m && m.parts.length) {
      // use on a free or API plan is not paid for by the plans counted here
      const paid = m.parts.filter((x) => x.plan?.id !== 'api' && x.price.usd !== 0)
      const names = [...new Set(paid.map((x) => x.plan?.name).filter(Boolean))].join(' + ')
      const label = listText([names, paid.length > 1 && t('value.accounts', { n: paid.length })])
      const share = m.missing ? null : shareOf(m.monthly)
      const note = paid.some((x) => !x.plan) ? t('rep.noPlan') : m.missing ? t('value.enterPrice') : m.parts.every((x) => x.plan?.id === 'api') ? t('value.api') : t('value.free')
      return { label, cost: m.cost, share, ratio: share ? m.cost / share : null, note }
    }
    const row = valueRow(valueIn, p)
    const share = shareOf(row.price.usd)
    const note = !row.plan ? t('rep.noPlan') : row.plan.id === 'api' ? t('value.api') : row.plan.monthly_usd === 0 ? t('value.free') : t('value.enterPrice')
    return { label: row.plan?.name ?? '', cost: row.cost, share, ratio: share ? row.cost / share : null, note }
  }
  const providers = $derived(providersOf((r?.by_tool ?? []).map((g) => g.key)))
  const valued = $derived(providers.filter((p) => (worth?.providers.find((x) => x.provider === p)?.events ?? 0) > 0))
  const REPORT_WINDOWS = new Set(['five_hour', 'seven_day', 'seven_day_fable', 'one_day', 'thirty_day'])
  const currentLimits = $derived((limits ?? []).filter((l) => l.active && REPORT_WINDOWS.has(l.window)))
  // several accounts of a provider are told apart, as in the app
  const accountOf = (l: LimitView) =>
    (accounts ?? []).some((a) => a.provider === l.provider) ? (l.account === null ? t('accounts.unknown') : nameAccount(l.account, l.provider, accounts ?? [], s?.account_names, true)) : ''
  /** A cost with nothing priced has no figure, and one with part of it unpriced is at least this much. */
  const cost = (x: Totals, usd = x.cost_usd) => (x.events > 0 && x.unpriced_events === x.events ? '—' : `${x.unpriced_events > 0 ? '≥ ' : ''}${fmtMoney(usd)}`)
</script>

<main class="page">
  <header>
    <div class="brand">
      <img src="/app-icon.png" alt="" width="28" height="28" />
      <div>
        <h1>{t('rep.title')}</h1>
        <p class="range">
          {from ? fmtDate(from, 'long') : ''} – {to ? fmtDate(to, 'long') : ''}
          {#if r}<span class="muted trail">{t('rep.days', { n: r.days_in_range })}</span>{/if}
        </p>
      </div>
    </div>
    <p class="muted small">{t('rep.generated', { d: fmtDateTime(Date.now()) })}</p>
  </header>

  {#if failed}
    <p>{t('common.error', { e: failed })}</p>
  {:else if r}
    {#if r.totals.events === 0}
      <p class="muted">{t('rep.none')}</p>
    {:else}
      {@const ct = change(r.totals.total_tokens, r.previous.total_tokens)}
      <!-- a cost that leaves unpriced requests out in either period would compare different scopes -->
      {@const cc = r.totals.unpriced_events > 0 || r.previous.unpriced_events > 0 ? null : change(r.totals.cost_usd, r.previous.cost_usd)}
      <section class="kpis block">
        <div class="kpi">
          <span class="lab">{t('rep.tokens')}</span>
          <b class="num">{fmtCompact(r.totals.total_tokens)}</b>
          <span class="muted small">{t('rep.requests', { n: fmtInt(r.totals.events) })}{#if ct !== null}{' '}<span class="trail">{ct >= 0 ? '+' : ''}{fmtPct(ct)} {t('rep.vsPrev')}</span>{/if}</span>
        </div>
        <div class="kpi">
          <span class="lab">{t('rep.cost')}</span>
          <b class="num">{cost(r.totals)}</b>
          <span class="muted small">{#if cc !== null}{cc >= 0 ? '+' : ''}{fmtPct(cc)} {t('rep.vsPrev')}{/if}</span>
        </div>
        <div class="kpi">
          <span class="lab">{t('rep.activeDays')}</span>
          <b class="num">{r.active_days} / {r.days_in_range}</b>
          <span class="muted small">{r.peak_day ? `${t('overview.peakDay')}: ${fmtDate(r.peak_day.date, 'short')}` : ''}</span>
        </div>
        <div class="kpi">
          <span class="lab">{t('rep.cacheHit')}</span>
          <b class="num">{prompt > 0 ? fmtPct((r.totals.tokens.cache_read / prompt) * 100, 1) : '—'}</b>
          <span class="muted small">{r.totals.unpriced_events < r.totals.events ? t('rep.cacheSaved', { v: cost(r.totals, r.totals.cache_savings_usd) }) : ''}</span>
        </div>
      </section>

      <section class="block">
        <h2>{t(monthly ? 'rep.monthly' : 'rep.daily')}</h2>
        <Columns
          dates={chart.dates}
          values={chart.values}
          {series}
          format={fmtCompact}
          height={190}
          interactive={false}
          ariaLabel={t(monthly ? 'rep.monthly' : 'rep.daily')}
          xLabel={monthly ? (k) => fmtDate(k, 'month') : undefined}
          tipLabel={monthly ? (k) => fmtDate(k, 'monthLong') : undefined}
        />
      </section>

      <div class="two">
        <section class="block">
          <h2>{t('rep.byTool')}</h2>
          <table>
            <tbody>
              {#each r.by_tool as g (g.key)}
                <tr>
                  <th scope="row"><i class="sw" style="background:{toolColor[g.key]}"></i>{toolLabel(g.key)}</th>
                  <td class="num">{fmtCompact(g.totals.total_tokens)}</td>
                  <td class="num">{cost(g.totals)}</td>
                </tr>
              {/each}
            </tbody>
          </table>

          {#if !worth || !plans || !accounts}
            <h2 class="gap">{t('rep.value')}</h2>
            <p class="muted small">{t('rep.partFailed')}</p>
          {:else if valued.length}
            <h2 class="gap">{t('rep.value')}</h2>
            {#each valued as p (p)}
              {@const v = value(p)}
              <p class="line">
                <b>{t(`provider.${p}`)}</b>{#if v.label}{' '}<span class="muted trail">{v.label}</span>{/if}<br />
                {#if v.share !== null}
                  <span class="big num">{fmtDec(v.ratio ?? 0, (v.ratio ?? 0) < 10 ? 1 : 0)}×</span>
                  <span class="muted small">{t('rep.valueLine', { c: fmtMoney(v.cost), n: days, s: fmtMoney(v.share) })}</span>
                {:else}
                  <span class="muted small">{v.note}</span>
                {/if}
              </p>
            {/each}
          {/if}
        </section>

        <section class="block">
          <h2>{t('rep.limits')}</h2>
          {#if limits === null}
            <p class="muted small">{t('rep.limitFailed')}</p>
          {:else if currentLimits.length === 0}
            <p class="muted small">{t('rep.limitNone')}</p>
          {:else}
            <table>
              <tbody>
                {#each currentLimits as l (l.provider + (l.account ?? '') + l.limit_id + l.window + l.source)}
                  <tr>
                    <th scope="row">{limitWindow(limitName(l.provider, l.limit_id, accountOf(l)), l.window)}</th>
                    <td class="num">
                      <!-- a five-hour window its full week locks, as every other view shows it -->
                      {#if l.blocked && (l.state === 'fresh' || l.state === 'behind')}{t('limits.status.locked')}
                      {:else if l.state === 'fresh' && l.used_pct !== null}{fmtLimit(l.used_pct, mode)}
                      {:else if l.state === 'behind' && l.used_pct !== null}?{:else}—{/if}
                    </td>
                  </tr>
                  {#if !l.blocked && l.state === 'fresh' && (l.used_pct ?? 0) < 99.5 && l.forecast && (l.forecast.kind === 'fills' || l.forecast.kind === 'safe')}
                    <tr class="sub">
                      <td colspan="2" class="muted small">
                        {#if l.forecast.kind === 'fills' && l.forecast.fills_at_ms}{t('forecast.fillsShort', { t: fmtDateTime(l.forecast.fills_at_ms) })}
                        {:else if l.forecast.at_reset_pct !== null}{t('forecast.safe', { pct: fmtLimit(l.forecast.at_reset_pct, mode, true) })}{/if}
                      </td>
                    </tr>
                  {/if}
                {/each}
              </tbody>
            </table>
          {/if}

          {#if !ctx}
            <h2 class="gap">{t('rep.context')}</h2>
            <p class="muted small">{t('rep.partFailed')}</p>
          {:else if ctx.requests > 0}
            <h2 class="gap">{t('rep.context')}</h2>
            <p class="small">{t('rep.contextLine', { avg: fmtCompact(ctx.avg), p90: fmtCompact(ctx.p90), max: fmtCompact(ctx.max), extra: fmtMoney(ctx.long_context_extra_usd), n: fmtInt(ctx.long_context_requests) })}</p>
          {/if}
        </section>
      </div>

      <section class="block">
        <h2>{t('rep.models')}</h2>
        <table>
          <thead>
            <tr>
              <th scope="col">{t('common.model')}</th>
              <th scope="col" class="num">{t('metric.input')}</th>
              <th scope="col" class="num">{t('metric.output')}</th>
              <th scope="col" class="num">{t('metric.cacheRead')}</th>
              <th scope="col" class="num">{t('metric.apiEq')}</th>
              <th scope="col" class="num">{t('rep.share')}</th>
            </tr>
          </thead>
          <tbody>
            {#each r.by_model.slice(0, 8) as g (g.key)}
              <tr>
                <th scope="row">{g.label}</th>
                <td class="num">{fmtCompact(g.totals.tokens.input)}</td>
                <td class="num">{fmtCompact(g.totals.tokens.output)}</td>
                <td class="num">{fmtCompact(g.totals.tokens.cache_read)}</td>
                <td class="num">{g.totals.unpriced_events > 0 ? '—' : fmtMoney(g.totals.cost_usd)}</td>
                <td class="num">{r.totals.cost_usd > 0 && g.totals.unpriced_events === 0 ? fmtPct((g.totals.cost_usd / r.totals.cost_usd) * 100, 1) : '—'}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>

      <div class="two">
        <section class="block">
          <h2>{t('rep.projects')}</h2>
          <table>
            <tbody>
              {#each r.by_project.slice(0, 6) as g (g.key)}
                <tr>
                  <th scope="row" class="ell">{g.key === 'none' ? t('projects.noProject') : projectLabel(g.label, g.hidden, g.key)}</th>
                  <td class="num">{fmtCompact(g.totals.total_tokens)}</td>
                  <td class="num">{cost(g.totals)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </section>
        <section class="block">
          <h2>{t('rep.sessions')}</h2>
          {#if !sessions}<p class="muted small">{t('rep.partFailed')}</p>{/if}
          <table>
            <tbody>
              {#each topSessions as x (x.tool + x.session_id)}
                <tr>
                  <th scope="row" class="ell">
                    <i class="sw" style="background:{toolColor[x.tool]}"></i>{fmtDateTime(x.started_ms)}
                    <span class="muted trail">{projectLabel(x.project, x.hidden, x.project_id)}</span>
                  </th>
                  <td class="num">{fmtSpan(x.ended_ms - x.started_ms)}</td>
                  <td class="num">{cost(x.totals)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </section>
      </div>

      <section class="block notes">
        <h2>{t('rep.notes')}</h2>
        <p class="small muted">{t('rep.note1')}</p>
        <p class="small muted">{t('rep.note2')}</p>
        {#if r.unpriced_models.length}<p class="small muted">{t('rep.note3', { m: r.unpriced_models.join(', ') })}</p>{/if}
        {#if r.catalog_models?.length}<p class="small muted">{t('rep.note4', { m: r.catalog_models.join(', ') })}</p>{/if}
        <p class="small muted">{t('rep.footer')}</p>
      </section>
    {/if}
  {/if}
</main>

<style>
  /* undo the app shell's fixed-height, overflow-hidden root so the report flows across pages */
  :global(html),
  :global(body),
  :global(#app) {
    background: #fff;
    margin: 0;
    height: auto;
    overflow: visible;
    /* print the color keys (legend and session swatches), which are backgrounds */
    print-color-adjust: exact;
    -webkit-print-color-adjust: exact;
  }
  .page {
    /* the printable width of A4 with 12 mm margins */
    width: 698px;
    margin: 0 auto;
    padding: 4px 0;
    color: var(--ink);
    font-size: 12.5px;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    border-bottom: 1px solid var(--hairline-strong);
    padding-bottom: 12px;
    margin-bottom: 14px;
  }
  .brand {
    display: flex;
    gap: 12px;
    align-items: center;
  }
  h1 {
    font-size: 22px;
    margin: 0;
    letter-spacing: -0.02em;
  }
  .range {
    margin: 2px 0 0;
    font-size: 13px;
  }
  h2 {
    font-size: 13px;
    font-weight: 650;
    margin: 0 0 8px;
    break-after: avoid;
  }
  h2.gap {
    margin-top: 16px;
  }
  .block {
    break-inside: avoid;
    margin-bottom: 18px;
  }
  .kpis {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 10px;
  }
  .kpi {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 12px;
    border: 1px solid var(--hairline-strong);
    border-radius: 10px;
  }
  .lab {
    font-size: 11px;
    color: var(--ink-2);
  }
  .kpi b {
    font-size: 20px;
    letter-spacing: -0.02em;
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 22px;
    /* WebKit does not keep grid items whole across pages, so the pair moves as one */
    break-inside: avoid;
  }
  .two > section {
    min-width: 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th,
  td {
    padding: 4px 6px;
    border-bottom: 0.5px solid var(--hairline);
    text-align: left;
    font-weight: 400;
  }
  thead th {
    font-size: 11px;
    color: var(--ink-2);
  }
  tbody th {
    font-weight: 500;
  }
  tr.sub td {
    border-bottom: 0.5px solid var(--hairline);
    padding-top: 0;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .ell {
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sw {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 2px;
    margin-right: 6px;
  }
  .line {
    margin: 0 0 8px;
  }
  .big {
    font-size: 16px;
    font-weight: 700;
    margin-right: 6px;
  }
  .muted {
    color: var(--ink-2);
  }
  .small {
    font-size: 11px;
  }
  .notes p {
    margin: 0 0 4px;
  }
  @page {
    size: A4;
  }
</style>
