<script lang="ts">
  // Chat use is not in local logs, so the figure is a lower bound.
  import { untrack } from 'svelte'
  import { accountName, app, latest, markTint, navigate, providerColor, saveSettings, tint } from '../lib/store.svelte'
  import { api, providersOf, type PlanDef, type PlansFile, type PlanValue, type Provider, type ProviderValue } from '../lib/api'
  import { choosePlan, cycleOf, priceKey, valueRow, valueSplit, type Cycle } from '../lib/plans'
  import { fmtDate, fmtDec, fmtInt, fmtMoney, i18n, listText, localDate, parseNumber, t } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'
  import BrandIcon from './BrandIcon.svelte'
  import AccuracyBadge from './AccuracyBadge.svelte'
  import Explain from './Explain.svelte'
  import Select from './Select.svelte'

  let { compact = false }: { compact?: boolean } = $props()

  let plans = $state<PlansFile | null>(null)
  let value = $state<PlanValue | null>(null)
  let failed = $state('')
  /** A plan or price the app refused to keep; said above the table. */
  let saveFailed = $state('')
  const kept = (p: Promise<void>) => p.then(() => (saveFailed = ''), (e) => (saveFailed = String(e)))

  const today = $derived(new Date(`${app.today}T00:00:00`))
  // a billing period can start a day before the last 30 days
  const reach = $derived.by(() => {
    const month = localDate(new Date(today.getFullYear(), today.getMonth(), today.getDate() - 29))
    const first = Object.values(app.settings?.renewal_days ?? {}).map((d) => cycleOf(d, today).from).sort()[0]
    return first && first < month ? first : ''
  })

  $effect(() => {
    void app.tick
    const known = untrack(() => plans)
    const from = reach
    // a new day refreshes the data, and its tick reloads this
    const to = untrack(() => app.today)
    return latest(
      () => Promise.all([known ? Promise.resolve(known) : api.plans(), api.planValue(from ? { kind: 'custom', from, to } : undefined)]),
      ([p, v]) => {
        plans = p
        value = v
        failed = ''
      },
      (e) => (failed = String(e)),
    )
  })

  const providers = $derived(providersOf(app.settings?.enabled_sources ?? []))
  // a tool without use in the period would only fill a column with "no use"
  const used = $derived(providers.filter((p) => (value?.providers.find((x) => x.provider === p)?.events ?? 0) > 0))

  function setPlan(p: Provider, id: string) {
    kept(saveSettings((c) => choosePlan(c, p, id)))
  }
  /** False for text that is not a price, which changes nothing; an empty field removes the custom price. */
  function setPrice(p: Provider, raw: string): boolean {
    const v = parseNumber(raw)
    if (raw.trim() !== '' && !(v !== null && v > 0)) return false
    kept(
      saveSettings((c) => {
        const next = { ...c.plan_prices }
        if (v !== null && v > 0) next[p] = v
        else delete next[p]
        return { plan_prices: next }
      }),
    )
    return true
  }

  function setAccountPlan(id: string, plan: string) {
    kept(saveSettings((c) => ({ account_plans: { ...c.account_plans, [id]: plan } })))
  }
  function setAccountPrice(key: string, raw: string): boolean {
    const v = parseNumber(raw)
    if (!(v !== null && v > 0)) return false
    kept(saveSettings((c) => ({ account_prices: { ...c.account_prices, [key]: v } })))
    return true
  }

  const input = $derived({ plans, settings: app.settings, accounts: app.accounts, value, cycles: true, today })
  const row = (p: Provider) => valueRow(input, p)
  const split = (p: Provider) => valueSplit(input, p)
  const multiple = (r: number | null) => t('value.multiple', { n: fmtDec(r ?? 0, r !== null && r < 10 ? 1 : 0) })

  const W = 240
  const H = 64
  /** `span` days fill the width, so a billing period shows how far into it you are. */
  function path(cum: number[], top: number, span = cum.length) {
    if (!cum.length) return { line: '', area: '' }
    const x = (i: number) => (span <= 1 ? W : (i / (span - 1)) * W)
    const y = (v: number) => H - 2 - (v / top) * (H - 6)
    const pts = cum.map((v, i) => `${x(i).toFixed(1)},${y(v).toFixed(1)}`)
    return { line: `M${pts.join('L')}`, area: `M0,${H}L${pts.join('L')}L${x(cum.length - 1).toFixed(1)},${H}Z` }
  }
  const shift = (day: string, n: number) => {
    const d = new Date(`${day}T12:00:00`)
    d.setDate(d.getDate() + n)
    return localDate(d)
  }
  const renewsOn = (c: Cycle) => t(c.renews.length === 1 ? 'value.renews' : 'value.renewsMany', { d: c.renews.join(', ') })
  const cycles = $derived(used.map((p) => (app.accounts.some((a) => a.provider === p) && split(p).parts.length ? split(p).cycle : row(p).cycle)))
  const lead = $derived(cycles.length && cycles.every(Boolean) ? 'value.leadCycle' : cycles.some(Boolean) ? 'value.leadMixed' : 'value.lead')
  const anyRenewal = $derived(Object.keys(app.settings?.renewal_days ?? {}).length > 0)
  // a renewal day matters only to a plan that is paid for
  const onPaid = (plan: PlanDef | undefined, usd: number | null) => !!plan && plan.id !== 'api' && usd !== 0
  const paid = $derived(
    used.some((p) => {
      const m = app.accounts.some((a) => a.provider === p) ? split(p) : null
      if (m && m.parts.length) return m.parts.some((x) => onPaid(x.plan, x.price.usd))
      const r = row(p)
      return onPaid(r.plan, r.price.usd)
    }),
  )
  const summary = $derived.by(() => {
    const lines: { provider: Provider; ratio: number; cycle: boolean; plan: string }[] = []
    let missing = false
    if (!value || !plans) return { lines, missing }
    for (const p of used) {
      const m = app.accounts.some((a) => a.provider === p) ? split(p) : null
      if (m && m.parts.length) {
        if (m.missing) missing = true
        else if (m.share > 0 && m.events > 0 && m.ratio !== null)
          lines.push({ provider: p, ratio: m.ratio, cycle: !!m.cycle, plan: listText([...new Set(m.parts.map((x) => x.plan?.name).filter((n): n is string => !!n))]) })
      } else {
        const r = row(p)
        if (!r.plan || (r.plan.id !== 'api' && r.price.usd === null)) missing = true
        else if (r.share && r.share > 0 && r.pv && r.pv.events > 0 && r.ratio !== null) lines.push({ provider: p, ratio: r.ratio, cycle: !!r.cycle, plan: r.plan.name })
      }
    }
    return { lines, missing }
  })
  // one scale for every row, so the plan mark sits at the same place and the bars compare: whole multiples, at least 2
  const scale = $derived(Math.max(2, Math.ceil(Math.max(0, ...summary.lines.map((l) => l.ratio)))))
  const at = (x: number) => `${Math.min(100, (x / scale) * 100)}%`
  const period = $derived(
    summary.lines.every((l) => l.cycle) ? 'cycle' : summary.lines.every((l) => !l.cycle) ? 'rolling' : 'mixed',
  )
</script>

{#snippet usage(p: Provider, pv: ProviderValue | undefined)}
  {#if pv && pv.events > 0}
    {@const g = path(pv.cumulative, pv.cost_usd * 1.08 || 1)}
    <div class="figure">
      <div class="big num">{fmtMoney(pv.cost_usd)}</div>
      <span class="subtle small">{t('value.apiEq')}</span>
    </div>
    <svg class="spark" viewBox="0 0 {W} {H}" preserveAspectRatio="none" role="img" aria-label="{t('value.chart.api')}: {fmtMoney(pv.cost_usd)}">
      <path d={g.area} class="area" style="--c:{tint(p) ?? providerColor[p]}" />
      <path d={g.line} class="line" style="--c:{tint(p) ?? providerColor[p]}" />
    </svg>
  {:else}
    <p class="muted small">{t('value.noUse')}</p>
  {/if}
{/snippet}

{#snippet compare(p: Provider, cost: number, share: number, ratio: number | null, day: number, cumulative: number[], note: string, cyc: Cycle | null)}
  {@const top = Math.max(cost, share) * 1.08 || 1}
  {@const g = path(cumulative, top, cyc?.days)}
  {@const planY = H - 2 - (share / top) * (H - 6)}
  <div class="figure">
    <div class="big num" title={t(cyc ? 'value.multipleHelpCycle' : 'value.multipleHelp')}>{multiple(ratio)}</div>
    <dl>
      <dt>{t(cyc ? 'value.apiEqCycle' : 'value.apiEq')}</dt>
      <dd class="num">{fmtMoney(cost)}</dd>
      <dt>{t(cyc ? 'value.planShareCycle' : 'value.planShare')}</dt>
      <dd class="num">{fmtMoney(share)}</dd>
      <dd class="note subtle small">{cyc ? listText([note, renewsOn(cyc)]) : note}</dd>
    </dl>
  </div>
  <svg class="spark" viewBox="0 0 {W} {H}" preserveAspectRatio="none" role="img"
    aria-label={listText([`${t('value.chart.api')}: ${fmtMoney(cost)}`, `${t('value.chart.plan')}: ${fmtMoney(share)}`])}>
    <path d={g.area} class="area" style="--c:{tint(p) ?? providerColor[p]}" />
    <path d={g.line} class="line" style="--c:{tint(p) ?? providerColor[p]}" />
    <line x1="0" x2={W} y1={planY} y2={planY} class="plan" />
  </svg>
  <div class="legend small subtle">
    <span><i class="sw" style="background:{tint(p) ?? providerColor[p]}"></i>{t('value.chart.api')}</span>
    <span><i class="sw dash"></i>{t('value.chart.plan')}</span>
    <span class="spacer"></span>
    {#if cyc}
      <span title={t('value.cycleDay', { n: cyc.elapsed, of: cyc.days })}>{fmtDate(cyc.from, 'short')} – {fmtDate(shift(cyc.to, -1), 'short')}</span>
    {:else if value?.dates.length}
      {@const last = value.dates[value.dates.length - 1]}
      <span>{fmtDate(shift(last, 1 - Math.max(1, cumulative.length)), 'short')} – {fmtDate(last, 'short')}</span>
    {/if}
  </div>
  <p class="verdict small icon-text" class:good={(ratio ?? 0) >= 1}>
    {#if (ratio ?? 0) >= 1}
      <Icon name="check" size={13} />
      {t('value.saved', { v: fmtMoney(cost - share) })} {day >= 0 ? t(cyc ? 'value.breakevenCycle' : 'value.breakeven', { d: day + 1 }) : t('value.notYet')}
    {:else if cyc}
      <Icon name="info" size={13} />
      {t('value.toGo', { v: fmtMoney(share - cost), n: Math.max(0, cyc.days - cyc.elapsed) })}
    {:else}
      <Icon name="info" size={13} />
      {t('value.lost', { v: fmtMoney(share - cost) })}
    {/if}
  </p>
{/snippet}

{#if compact}
  {#if value && plans && (summary.lines.length || summary.missing)}
    <!-- each provider's use against its plan on one scale: the white mark is the plan price, the bar how far use goes past it -->
    <section class="card value-strip" aria-label={t('value.title')}>
      <div class="vs-row" class:bare={!summary.lines.length}>
        <div class="vs-head">
          <span class="vs-title with-help">
            {t('value.title')}
            <Explain>
              <p>{t('value.notSavings')}</p>
              <p>{t('value.lowerBound')}</p>
            </Explain>
          </span>
          <span class="vs-lead">{t(!summary.lines.length ? 'value.compact.none' : period === 'cycle' ? 'value.compact.leadCycle' : period === 'rolling' ? 'value.compact.lead' : 'value.compact.leadMixed')}</span>
        </div>
        {#if summary.lines.length}
          <div class="vs-gauges">
            {#each summary.lines as item, i (item.provider)}
              <div class="vs-line">
                <span class="vs-name">
                  <BrandIcon provider={item.provider} size={13} color={markTint(item.provider)} />
                  <span class="vs-prov">{t(`provider.${item.provider}`)}</span>
                  {#if item.plan}<span class="vs-plan">{item.plan}</span>{/if}
                  {#if period === 'mixed'}<span class="vs-when">{t(item.cycle ? 'value.compact.thisCycle' : 'value.compact.last30')}</span>{/if}
                </span>
                <span class="vs-track" role="img" aria-label={t('value.compact.aria', { provider: t(`provider.${item.provider}`), x: fmtDec(item.ratio, item.ratio < 10 ? 1 : 0) })}>
                  <i class="vs-fill" style="width:{at(item.ratio)};background:{tint(item.provider) ?? providerColor[item.provider]}"></i>
                  <i class="vs-mark" style="left:{at(1)}"></i>
                  {#if i === 0}<span class="vs-mark-label" class:from-mark={1 / scale < 0.22} style="left:{at(1)}">{t('value.compact.planMark')}</span>{/if}
                </span>
                <b class="vs-val num">{multiple(item.ratio)}</b>
              </div>
            {/each}
          </div>
        {/if}
        <button type="button" class="vs-more" onclick={() => navigate(summary.missing && !summary.lines.length ? 'limits:plans' : 'limits:plans-value', { from: true })}>
          {t(summary.missing && !summary.lines.length ? 'value.pickPlan' : 'limits.details')}<Icon name="chevron" size={12} />
        </button>
      </div>
    </section>
  {/if}
{:else}
<section class="card value">
  <div class="card-head">
    <div class="with-help">
      <h2>{t('value.title')}</h2>
      <Explain>
        <p>{t('value.notSavings')}</p>
        <p>{t('value.lowerBound')}</p>
        {#if plans?.prices_verified_at}<p>{t('value.source', { d: fmtDate(plans.prices_verified_at) })}</p>{/if}
      </Explain>
    </div>
    <span class="tag">{t(cycles.some(Boolean) ? 'value.scope.cycle' : 'value.scope.rolling')}</span>
    <AccuracyBadge kind="estimated" compact />
    <span class="spacer"></span>
    <span class="subtle small">{t(lead)}</span>
  </div>

  {#if saveFailed}<p class="error small" role="alert">{t('common.error', { e: saveFailed })}</p>{/if}
  {#if failed && (!value || !plans)}
    <p class="muted small">{t('common.error', { e: failed })}</p>
  {:else if !value || !plans}
    <p class="muted small">{t('common.loading')}</p>
  {:else}
    {#if !used.length}<p class="muted small">{t('value.noUse')}</p>{/if}
    <div class="rows">
      {#each used as p (p)}
        {@const m = app.accounts.some((a) => a.provider === p) ? split(p) : null}
        {#if m && m.parts.length}
          {@const miss = m.missing}
          <div class="prow">
            <div class="who">
              <b class="brandname"><BrandIcon provider={p} color={markTint(p)} />{t(`provider.${p}`)}</b>
              {#each [...new Set(m.parts.map((x) => x.plan?.name).filter(Boolean))] as name (name)}<span class="tag">{name}</span>{/each}
            </div>
            {#if miss}
              {@render usage(p, m.pv)}
              {#key miss.id}
              <div class="pick">
                <span class="pick-text"><b>{accountName(miss.id, p)}</b><span>{miss.plan ? (miss.plan.price_note?.[i18n.lang] ?? t('value.enterPrice')) : t('value.pickAccount')}</span></span>
                {#if !miss.plan}
                  <Select
                    label={listText([accountName(miss.id, p), t('limits.plan')])}
                    placeholder={t('value.pickPlan')}
                    minWidth={170}
                    options={plans.providers[p]?.plans.map((pl) => ({ value: pl.id, label: pl.name, sub: pl.relative })) ?? []}
                    onchange={(v) => setAccountPlan(miss.id, v)}
                  />
                {:else}
                  {@const plan = miss.plan}
                  {#each plan.price_options ?? [] as o (o)}
                    <button class="btn small" onclick={() => setAccountPrice(priceKey(miss.id, plan.id), String(o))}>{fmtMoney(o)}</button>
                  {/each}
                  <input class="field price" inputmode="decimal" placeholder="USD" aria-label={listText([accountName(miss.id, p), t('value.price')])} onchange={(e) => { if (!setAccountPrice(priceKey(miss.id, plan.id), e.currentTarget.value)) e.currentTarget.value = '' }} />
                {/if}
              </div>
              {/key}
            {:else if m.share <= 0}
              <p class="muted small">{m.parts.every((x) => x.plan?.id === 'api') ? t('value.api') : t('value.free')}</p>
            {:else if m.events === 0}
              <p class="muted small">{t('value.noUse')}</p>
            {:else}
              {@render compare(p, m.cost, m.share, m.ratio, m.day, m.cumulative, `${t('value.perMonth', { price: fmtMoney(m.monthly) })} ${m.custom ? t('value.customPrice') : t('value.listPrice')}, ${t('value.accounts', { n: m.accounts })}`, m.cycle)}
              <ul class="parts small">
                {#each m.parts as x (x.id)}
                  <li>
                    <span class="pname">{accountName(x.id, p)}</span>
                    <span class="subtle">{x.plan?.name ?? ''}</span>
                    <span class="num">{fmtMoney(x.cost)}</span>
                    <span class="num subtle">{x.share ? multiple(x.cost / x.share) : '—'}</span>
                  </li>
                {/each}
                {#if m.unknown && m.unknown.events > 0}
                  <li>
                    <span class="pname muted">{accountName(null, p)}</span>
                    <span></span>
                    <span class="num">{fmtMoney(m.unknownCost)}</span>
                    <span class="num subtle">—</span>
                  </li>
                {/if}
              </ul>
              {#if m.unknown && m.unknown.events > 0}<p class="subtle small">{t(m.cycle ? 'value.unknownShareCycle' : 'value.unknownShare')}</p>{/if}
              {#if m.partly}<p class="subtle small">{t('value.cyclePartly')}</p>{/if}
              {#if m.unpriced > 0}<p class="subtle small">{t('value.unpriced', { n: fmtInt(m.unpriced) })}</p>{/if}
            {/if}
          </div>
        {:else}
        {@const r = row(p)}
        <div class="prow">
          <div class="who">
            <b class="brandname"><BrandIcon provider={p} color={markTint(p)} />{t(`provider.${p}`)}</b>
            {#if r.plan}<span class="tag">{r.plan.name}</span>{/if}
          </div>

          {#if !r.plan}
            {@render usage(p, r.pv)}
            <div class="pick">
              <span class="pick-text"><b>{t('limits.plan')}</b><span>{t('value.pickLead')}</span></span>
              <Select
                label={listText([t(`provider.${p}`), t('limits.plan')])}
                placeholder={t('value.pickPlan')}
                minWidth={170}
                options={plans.providers[p]?.plans.map((pl) => ({ value: pl.id, label: pl.name, sub: pl.relative })) ?? []}
                onchange={(v) => setPlan(p, v)}
              />
            </div>
          {:else if r.plan.id === 'api'}
            <p class="muted small">{t('value.api')}</p>
          {:else if r.price.usd === 0}
            <p class="muted small">{t('value.free')}</p>
          {:else if r.price.usd === null}
            {@render usage(p, r.pv)}
            <div class="pick">
              <span class="pick-text"><b>{t('value.price')}</b><span>{r.plan.price_note?.[i18n.lang] ?? t('value.enterPrice')}</span></span>
              {#each r.plan.price_options ?? [] as o (o)}
                <button class="btn small" onclick={() => setPrice(p, String(o))}>{fmtMoney(o)}</button>
              {/each}
              <input class="field price" inputmode="decimal" placeholder="USD" aria-label={listText([t(`provider.${p}`), t('value.price')])} onchange={(e) => { if (!setPrice(p, e.currentTarget.value)) e.currentTarget.value = '' }} />
            </div>
          {:else if !r.pv || r.pv.events === 0}
            <p class="muted small">{t('value.noUse')}</p>
          {:else}
            {@render compare(p, r.cost, r.share ?? 0, r.ratio, r.day, r.cumulative, `${t('value.perMonth', { price: fmtMoney(r.price.usd) })} ${r.price.custom ? t('value.customPrice') : t('value.listPrice')}`, r.cycle)}
            {#if r.pv.unpriced_events > 0}<p class="subtle small">{t('value.unpriced', { n: fmtInt(r.pv.unpriced_events) })}</p>{/if}
          {/if}
        </div>
        {/if}
      {/each}
    </div>
    {#if !anyRenewal && paid}
      <p class="subtle small hint">
        {t('value.cycleHint')}
        <button type="button" class="txt" onclick={() => navigate('limits:plans', { from: true })}>{t('value.cycleHintAction')}</button>
      </p>
    {/if}
  {/if}
</section>
{/if}

<style>
  /* the card is the container, so the row below follows the card's own width */
  .value-strip {
    container-type: inline-size;
    padding: 0;
    margin-bottom: 16px;
  }
  .vs-row {
    display: flex;
    align-items: stretch;
  }
  .vs-head {
    flex: 0 0 250px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 5px;
    min-width: 0;
    padding: 16px 20px;
  }
  .vs-title {
    font-size: 13px;
    font-weight: 600;
  }
  .vs-lead,
  .vs-plan,
  .vs-when {
    font-size: 12px;
    color: var(--ink-3);
  }
  /* no plan picked yet: the words take the room the gauges would, the link stays at the end */
  .vs-row.bare .vs-head {
    flex: 1 1 auto;
  }
  .vs-lead {
    line-height: 1.45;
  }
  .vs-gauges {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 12px;
    padding: 18px 22px 14px;
    border-left: 0.5px solid var(--hairline);
  }
  .vs-line {
    display: grid;
    grid-template-columns: minmax(0, 150px) minmax(0, 1fr) 56px;
    align-items: center;
    gap: 16px;
  }
  .vs-name {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .vs-prov {
    font-size: 13px;
    font-weight: 500;
  }
  .vs-plan,
  .vs-when {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .vs-track {
    position: relative;
    height: 6px;
    border-radius: 3px;
    background: var(--surface-hover);
  }
  .vs-track i {
    position: absolute;
    display: block;
  }
  .vs-fill {
    left: 0;
    top: 0;
    bottom: 0;
    border-radius: 3px;
  }
  .vs-mark {
    top: -4px;
    width: 2px;
    height: 14px;
    margin-left: -1px;
    border-radius: 1px;
    background: var(--ink);
  }
  .vs-mark-label {
    position: absolute;
    bottom: 12px;
    transform: translateX(-50%);
    font-size: 10.5px;
    color: var(--ink-3);
    white-space: nowrap;
  }
  /* a mark close to the start: the words run on from it instead of over the name */
  .vs-mark-label.from-mark {
    transform: translateX(-1px);
  }
  .vs-val {
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
    text-align: right;
  }
  .vs-more {
    flex: 0 0 auto;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0 20px;
    border: 0;
    border-left: 0.5px solid var(--hairline);
    border-radius: 0 var(--radius) var(--radius) 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    font-weight: 520;
    color: var(--ink-2);
    white-space: nowrap;
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease);
  }
  .vs-more:hover {
    background: var(--surface-hover);
    color: var(--ink);
  }
  /* narrow: the words on top, the gauges under them without the plan names, the link last */
  @container (max-width: 640px) {
    .vs-row {
      flex-wrap: wrap;
    }
    .vs-head {
      flex: 1 1 100%;
      padding-bottom: 6px;
    }
    /* no gauges under the words: the same room below them as above */
    .vs-row.bare .vs-head {
      padding-bottom: 16px;
    }
    .vs-gauges {
      flex: 1 1 100%;
      padding: 18px 18px 14px;
      border-left: 0;
    }
    .vs-line {
      grid-template-columns: 84px minmax(0, 1fr) 48px;
      gap: 12px;
    }
    .vs-plan {
      display: none;
    }
    /* which period a row counts still shows, under its name */
    .vs-name {
      flex-wrap: wrap;
      row-gap: 2px;
    }
    .vs-when {
      flex-basis: 100%;
    }
    .vs-val {
      font-size: 17px;
    }
    .vs-more {
      flex: 1 1 100%;
      justify-content: flex-end;
      padding: 10px 18px;
      border-left: 0;
      border-top: 0.5px solid var(--hairline);
      border-radius: 0 0 var(--radius) var(--radius);
    }
  }
  section {
    margin-bottom: 16px;
  }
  .error {
    margin: 0 0 10px;
    color: var(--bad-ink);
  }
  .card-head {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 12px;
    flex-wrap: wrap;
  }
  .rows {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(300px, 100%), 1fr));
    gap: 16px 28px;
  }
  .prow {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  /* the plan and the period in grey text, as the limit cards write the plan */
  .tag {
    font-size: 12px;
    color: var(--ink-3);
  }
  .figure {
    display: flex;
    align-items: center;
    gap: 20px;
  }
  .big {
    font-size: 34px;
    font-weight: 700;
    letter-spacing: -0.03em;
    line-height: 1;
    min-width: 84px;
  }
  dl {
    flex: 1;
    min-width: 0;
    margin: 0;
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 2px 12px;
    font-size: 13px;
  }
  dt {
    color: var(--ink-2);
  }
  dd {
    margin: 0;
    text-align: right;
    white-space: nowrap;
  }
  dd.note {
    grid-column: 1 / -1;
    white-space: normal;
    margin-top: -1px;
  }
  .spark {
    width: 100%;
    height: 64px;
    display: block;
  }
  .area {
    fill: color-mix(in srgb, var(--c) 14%, transparent);
  }
  .line {
    fill: none;
    stroke: var(--c);
    stroke-width: 2;
    vector-effect: non-scaling-stroke;
  }
  .plan {
    stroke: var(--ink-2);
    stroke-width: 1.5;
    stroke-dasharray: 5 4;
    vector-effect: non-scaling-stroke;
  }
  .legend {
    display: flex;
    gap: 14px;
    align-items: center;
  }
  .legend span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .sw {
    width: 10px;
    height: 3px;
    border-radius: 2px;
  }
  .sw.dash {
    background: repeating-linear-gradient(90deg, var(--ink-2) 0 4px, transparent 4px 7px);
  }
  .verdict {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
  }
  /* green only for a plan that paid off; a note that it has not yet stays neutral */
  .verdict :global(svg) {
    color: var(--ink-3);
  }
  .verdict.good :global(svg) {
    color: var(--good-ink);
  }
  .price {
    width: 110px;
    text-align: right;
  }
  /* what to enter and why on the left, the choices and the field on the right */
  .pick {
    display: flex;
    align-items: center;
    gap: 8px 12px;
    flex-wrap: wrap;
    padding: 12px 14px;
    border-radius: 10px;
    background: var(--surface-2);
  }
  .pick-text {
    flex: 1 1 200px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .pick-text b {
    font-size: 13px;
    font-weight: 600;
  }
  .pick-text span {
    font-size: 12px;
    color: var(--ink-3);
  }
  .parts {
    list-style: none;
    margin: 0;
    padding: 8px 0 0;
    border-top: 0.5px solid var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .parts li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto 72px 52px;
    gap: 10px;
    align-items: baseline;
  }
  .parts .num {
    text-align: right;
  }
  .pname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hint {
    margin: 10px 0 0;
  }
  .txt {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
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
  .spacer {
    flex: 1;
  }
</style>
