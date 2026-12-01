<script lang="ts">
  import { onMount } from 'svelte'
  import { accountName, accountOf, app, latest, navigate, saveSettings, markTint, type SettingsPatch } from '../lib/store.svelte'
  import { api, providersOf, type CaptureStatus, type LimitHistoryView, type LimitView, type PlanDef, type PlansFile, type Provider, type Route, type Threshold } from '../lib/api'
  import { accountPlan, autoPlan, choosePlan, onSubscription, priceKey } from '../lib/plans'
  import { groupLimits, kindAt, sortGroups, type LimitGroup } from '../lib/limitRows'
  import { fmtCompact, fmtDate, fmtDuration, fmtInput, fmtMoney, fmtPct, fmtSpan, fmtWhen, i18n, limitName, limitWindow, listText, parseNumber, t, windowLabel } from '../lib/i18n.svelte'
  import LimitCard from '../components/LimitCard.svelte'
  import Icon from '../components/Icon.svelte'
  import BrandIcon from '../components/BrandIcon.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Select from '../components/Select.svelte'
  import Explain from '../components/Explain.svelte'
  import LimitHistory from '../components/LimitHistory.svelte'
  import LimitNotices from '../components/LimitNotices.svelte'
  import EarlyRestartNotice from '../components/EarlyRestartNotice.svelte'
  import PlanValue from '../components/PlanValue.svelte'
  import PlanAdvice from '../components/PlanAdvice.svelte'

  let plans: PlansFile | null = $state(null)
  let plansFailed = $state('')
  let covered = $state<Provider[]>([])
  let capture = $state<CaptureStatus | null>(null)
  onMount(async () => {
    try {
      plans = await api.plans()
    } catch (e) {
      plansFailed = String(e)
    }
  })

  const providers = $derived(providersOf(app.settings?.enabled_sources ?? []))

  // a provider with limits shows a card even before its first reading, unless a notice speaks for it, which is known once the capture status is in
  const cards = $derived.by(() => {
    const groups = groupLimits(app.limits)
    const waiting: LimitGroup[] = !capture
      ? []
      : providers
          .filter((p) => !groups.some((g) => g.provider === p) && !covered.includes(p) && onSubscription(app.settings, app.accounts, p))
          .map((p) => ({ key: `${p}:none`, provider: p, account: null, limit_id: '', active: true, plan: null, rows: [] }))
    return sortGroups([...groups, ...waiting])
  })
  // the glance counts only the accounts in use: another account's limits are not the ones running out
  let now = $state(Date.now())
  $effect(() => {
    const id = setInterval(() => (now = Date.now()), 30_000)
    return () => clearInterval(id)
  })
  const left = $derived(app.settings?.limit_display === 'remaining')
  const inUse = $derived(cards.filter((g) => g.active))
  const shown = $derived(inUse.flatMap((g) => g.rows))
  // a full window first, then the ones this pace fills, soonest first; a full window stays full until its reset, as the cards show it
  const current = $derived(shown.filter((l) => kindAt(l, now) === 'current'))
  const full = $derived(current.filter((l) => (l.used_pct ?? 0) >= 99.5))
  const filling = $derived(
    current.filter((l) => (l.used_pct ?? 0) < 99.5 && l.forecast?.kind === 'fills' && l.forecast.fills_at_ms !== null).sort((a, b) => (a.forecast?.fills_at_ms ?? 0) - (b.forecast?.fills_at_ms ?? 0)),
  )
  const short = $derived(full.length + filling.length)
  // an old reading still knows when its window resets; a window a full week holds back frees nothing when it resets
  const nextReset = $derived(
    shown.filter((l) => ['current', 'outdated'].includes(kindAt(l, now)) && l.resets_at !== null && l.resets_at * 1000 > now).sort((a, b) => (a.resets_at ?? 0) - (b.resets_at ?? 0))[0] ?? null,
  )
  const unknown = $derived(shown.filter((l) => ['outdated', 'waiting'].includes(kindAt(l, now))).length + inUse.filter((g) => !g.rows.length).length)
  // "they all last" only when every window in use is current and its forecast says so
  const allLast = $derived(current.length > 0 && unknown === 0 && current.every((l) => l.forecast?.kind === 'safe' || l.forecast?.kind === 'idle'))
  const rowName = (l: LimitView) => limitWindow(limitName(l.provider, l.limit_id, accountOf(l)), l.window)

  function refresh() {
    api.limits().then((l) => (app.limits = l)).catch(() => {})
    api.captureStatus().then((s) => (capture = s)).catch(() => {})
  }

  // "Claude Max 5x", "ChatGPT Plus", "Google AI Pro": Google's plan names already carry the brand. A provider with several accounts has each one's plan.
  const BRAND: Partial<Record<Provider, string>> = { anthropic: 'Claude', openai: 'ChatGPT' }
  const chosen = $derived(
    plans
      ? providers.flatMap((p) => {
          const own = app.accounts.filter((a) => a.provider === p && a.id !== null)
          const list = own.length ? own.map((a) => accountPlan(plans, app.settings, a)) : [plans?.providers[p]?.plans.find((x) => x.id === app.settings?.plans[p])]
          return [...new Set(list.filter((pl): pl is PlanDef => !!pl).map((pl) => (BRAND[p] ? `${BRAND[p]} ${pl.name}` : pl.name)))]
        })
      : [],
  )

  // as ADVICE_DAYS in tracker-core's history.rs
  const ADVICE_DAYS = 28
  let history = $state<LimitHistoryView | null>(null)
  $effect(() => {
    if (app.limitsTab !== 'plans') return
    void app.tick
    return latest(
      () => api.limitHistory(),
      (h) => (history = h),
      () => (history = null),
    )
  })

  let saveFailed = $state('')
  /** Saves a change; one that fails says so at the top of the page rather than passing unnoticed. */
  function save(patch: SettingsPatch): Promise<boolean> {
    return saveSettings(patch).then(
      () => {
        saveFailed = ''
        return true
      },
      (e) => {
        saveFailed = String(e)
        return false
      },
    )
  }

  const fx = $derived(app.settings && app.settings.currency !== 'USD' ? app.settings.fx_rate : 1)
  const budgetText = () => ((app.settings?.monthly_budget_usd ?? 0) > 0 ? fmtInput(Math.round((app.settings?.monthly_budget_usd ?? 0) * fx * 100) / 100) : '')
  function setBudget(el: HTMLInputElement) {
    const raw = el.value.trim()
    const n = raw ? parseNumber(raw) : 0
    if (n === null || n < 0) {
      el.value = budgetText()
      return
    }
    // a budget of 0 is off, and the field then shows "Off" as for an empty one
    if (n === 0) el.value = ''
    save({ monthly_budget_usd: n / fx })
  }

  let routes = $state<Route[]>([])
  $effect(() => {
    void app.tick
    void app.limits
    if (!app.settings?.account_router || !app.settings.router_page) {
      routes = []
      return
    }
    return latest(
      () => api.accountRoutes(),
      (r) => (routes = r),
      () => (routes = []),
    )
  })
  function routeText(r: Route): string {
    const to = accountName(r.to, r.provider)
    // an account used since its reading may hold less room, so its figures are told as read then
    const go = r.renewed
      ? t('route.renewed', { to })
      : r.five_hour === null
        ? t(r.behind ? 'route.goWeekBehind' : 'route.goWeek', { to, week: fmtPct(r.seven_day) })
        : t(r.behind ? 'route.goBehind' : 'route.go', { to, week: fmtPct(r.seven_day), five: fmtPct(r.five_hour) })
    // the suggestion stands on the other account's last reading, so its age is part of it
    const seen = !r.renewed && r.observed_ms !== null ? ` ${t('route.seen', { t: fmtDuration(now - r.observed_ms) })}` : ''
    if (r.from === null) return go + seen
    const from = accountName(r.from, r.provider)
    return `${go}${seen} ${r.from_room <= 0 ? t('route.fromFull', { from }) : t('route.fromLeft', { from, left: fmtPct(r.from_room) })}`
  }

  function setPlan(p: Provider, id: string) {
    save((c) => choosePlan(c, p, id))
  }

  let draft: Threshold = $state({ provider: 'anthropic', window: 'five_hour', tokens: null, cost_usd: null })
  let draftKind: 'cost' | 'tokens' = $state('cost')
  let draftValue = $state('')
  const draftProvider = $derived<Provider | undefined>(providers.includes(draft.provider) ? draft.provider : providers[0])

  function reloadLimits(saved: boolean) {
    if (saved) api.limits().then((l) => (app.limits = l)).catch(() => {})
  }
  function addThreshold() {
    const v = parseNumber(draftValue) ?? 0
    if (!(v > 0) || !draftProvider) return
    const th: Threshold = { provider: draftProvider, window: draft.window, tokens: draftKind === 'tokens' ? Math.round(v) : null, cost_usd: draftKind === 'cost' ? v : null }
    save((c) => ({ thresholds: [...c.thresholds.filter((x) => !(x.provider === th.provider && x.window === th.window)), th] })).then(reloadLimits)
    draftValue = ''
  }
  function removeThreshold(th: Threshold) {
    save((c) => ({ thresholds: c.thresholds.filter((x) => !(x.provider === th.provider && x.window === th.window)) })).then(reloadLimits)
  }
  function rename(id: string, name: string) {
    save((c) => {
      const next = { ...c.account_names }
      if (name.trim()) next[id] = name.trim()
      else delete next[id]
      return { account_names: next }
    })
  }
  function setAccountPlan(id: string, plan: string) {
    save((c) => {
      const next = { ...c.account_plans }
      if (plan) next[id] = plan
      else delete next[id]
      return { account_plans: next }
    })
  }
  function setAccountPrice(key: string, raw: string): boolean {
    const v = parseNumber(raw)
    if (raw.trim() !== '' && !(v !== null && v > 0)) return false
    save((c) => {
      const next = { ...c.account_prices }
      if (v !== null && v > 0) next[key] = v
      else delete next[key]
      return { account_prices: next }
    })
    return true
  }
  /** What an account's price field falls back to when it is left empty. */
  function fallbackPrice(p: Provider, plan: PlanDef): string {
    const shared = app.settings?.plan_prices?.[p]
    if (plan.id === app.settings?.plans[p] && typeof shared === 'number' && shared > 0) return fmtInput(shared)
    return typeof plan.monthly_usd === 'number' ? `${fmtInput(plan.monthly_usd)} (${t('value.listPrice')})` : '—'
  }
  /** A day of the month, 1 to 31; an empty field removes it and anything else changes nothing. */
  function setRenewal(key: string, raw: string): boolean {
    const v = raw.trim() === '' ? null : Number(raw.trim())
    if (v !== null && !(Number.isInteger(v) && v >= 1 && v <= 31)) return false
    save((c) => {
      const next = { ...c.renewal_days }
      if (v !== null) next[key] = v
      else delete next[key]
      return { renewal_days: next }
    })
    return true
  }
  const planNote = (p: Provider) => plans?.providers[p]?.plans.find((x) => x.id === app.settings?.plans[p])
  function setPrice(p: Provider, raw: string): boolean {
    // an empty field removes the custom price; text that is not a price changes nothing
    const v = parseNumber(raw)
    if (raw.trim() !== '' && !(v !== null && v > 0)) return false
    save((c) => {
      const next = { ...c.plan_prices }
      if (v !== null && v > 0) next[p] = v
      else delete next[p]
      return { plan_prices: next }
    })
    return true
  }
  // counted the way the Automations page shows them: Claude's limit automations need a Claude plan
  const autoActive = $derived.by(() => {
    const s = app.settings
    if (!s) return 0
    // the Automations page shows every automation that is on, so each one that is on counts
    return [s.limit_resume, s.limit_handoff || s.codex_handoff, s.window_opener?.enabled, s.account_router].filter(Boolean).length
  })
</script>

<header class="bar">
  <h1>{t('limits.title')}</h1>
</header>
<!-- the tabs sit under the title, as on the pages with a period bar -->
<div class="tabs">
  <Segmented
    tabs
    id="limits"
    label={t('limits.title')}
    bind:value={app.limitsTab}
    options={[
      { value: 'current', label: t('limits.tab.current') },
      { value: 'history', label: t('limits.tab.history') },
      { value: 'plans', label: t('limits.tab.plans') },
    ]}
  />
</div>

{#if saveFailed}
  <div class="banner failed error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: saveFailed })}</div>
{/if}

<div role="tabpanel" id="limits-panel" aria-labelledby="limits-tab-{app.limitsTab}">
{#if app.limitsTab === 'history'}
  <LimitHistory />
{:else if app.limitsTab === 'plans'}
  {#if plansFailed}
    <div class="banner failed error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: plansFailed })}</div>
  {/if}

  <div class="value" id="limits-plans-value"><PlanValue /></div>

  {#if history?.advice.length}
    <h2 class="section">{t('advice.title')}{' '}<span class="subtle small basis">{t('limits.advice.basis', { n: ADVICE_DAYS })}</span></h2>
    <div class="advice">
      {#each history.advice as a (a.provider + (a.account ?? ''))}
        <PlanAdvice advice={a} {plans} />
      {/each}
    </div>
  {/if}

  {#if plans}
    {@const planDisclaimer = `${plans.notes[i18n.lang]} ${providers.map((p) => plans?.providers[p]?.shared_pool_note?.[i18n.lang] ?? '').filter(Boolean).join(' ')}`.trim()}
    <section class="card plans" id="limits-plans">
      <div class="plans-head">
        <h2>{t('limits.plan')} {#if planDisclaimer}<Explain wide text={planDisclaimer} />{/if}</h2>
      </div>
      {#each providers as p (p)}
        <div class="plan-row">
          <label for="plan-{p}"><b class="brandname"><BrandIcon provider={p} color={markTint(p)} />{plans.providers[p].label}</b></label>
          <Select
            id="plan-{p}"
            label={listText([plans.providers[p].label, t('limits.plan')])}
            value={app.settings?.plans[p] ?? ''}
            minWidth={200}
            options={[{ value: '', label: t('onb.plan.none') }, ...plans.providers[p].plans.map((pl) => ({ value: pl.id, label: pl.name, sub: pl.relative }))]}
            onchange={(v) => setPlan(p, v)}
          />
          {#if planNote(p)}
            {@const pl = planNote(p)!}
            <div class="extra">
            {#if pl.id !== 'api' && pl.monthly_usd !== 0}
              {@const own = app.settings?.plan_prices?.[p]}
              <label class="price">
                <span class="subtle small">{t('value.price')}</span>
                <input class="field" inputmode="decimal" value={fmtInput(own)} placeholder={typeof pl.monthly_usd === 'number' ? `${fmtInput(pl.monthly_usd)} (${t('value.listPrice')})` : '—'} aria-label={listText([plans.providers[p].label, t('value.price')])} onchange={(e) => { if (!setPrice(p, e.currentTarget.value)) e.currentTarget.value = fmtInput(own) }} title={pl.price_note?.[i18n.lang] ?? ''} />
              </label>
              {@const day = app.settings?.renewal_days?.[p]}
              <label class="price" title={t('value.renewal.help')}>
                <span class="subtle small">{t('value.renewal')}</span>
                <input class="field day" inputmode="numeric" maxlength="2" value={day ?? ''} placeholder="—" aria-label={listText([plans.providers[p].label, t('value.renewal')])} onchange={(e) => { if (!setRenewal(p, e.currentTarget.value)) e.currentTarget.value = String(day ?? '') }} />
              </label>
            {/if}
            {#if pl.note}<span class="subtle small">{pl.note[i18n.lang]}</span>{/if}
            <button class="btn ghost small" onclick={() => api.openUrl(pl.source)}><Icon name="external" size={13} />{t('settings.pricing.sources')}</button>
            </div>
          {/if}
        </div>
      {/each}
    </section>
  {/if}

  {#each (['anthropic', 'openai'] as const).filter((p) => app.accounts.some((a) => a.provider === p)) as p (p)}
    <section class="card accounts">
      <h2>
        <BrandIcon provider={p} color={markTint(p)} />{t(`accounts.title.${p}`)}
        <Explain>
          <p>{t(`accounts.help.${p}`)}</p>
          <p>{t('accounts.plans.help', { provider: t(`provider.${p}`) })}</p>
        </Explain>
      </h2>
      {#each app.accounts.filter((a) => a.provider === p) as a (a.id ?? '')}
        <div class="acct-row">
          {#if a.id !== null}
            {@const id = a.id}
            <input
              class="field"
              maxlength="32"
              value={app.settings?.account_names?.[id] ?? ''}
              placeholder={accountName(id, p)}
              aria-label="{t('accounts.name')}: {accountName(id, p)}"
              onchange={(e) => rename(id, e.currentTarget.value)}
            />
          {:else}
            <span class="unknown" title={t('accounts.unknown.help')}>{accountName(null, p)}</span>
          {/if}
          <span>{#if a.active}<span class="in-use">{t('accounts.inUse')}</span>{/if}</span>
          {#if a.id !== null && plans}
            {@const id = a.id}
            {@const plan = accountPlan(plans, app.settings, a)}
            {@const auto = autoPlan(plans, app.settings, a)}
            <Select
              label={listText([accountName(id, p), t('limits.plan')])}
              value={app.settings?.account_plans?.[id] ?? ''}
              options={[{ value: '', label: auto ? t('accounts.plan.auto', { plan: auto.name }) : t('value.pickPlan') }, ...plans.providers[p].plans.map((pl) => ({ value: pl.id, label: pl.name, sub: pl.relative }))]}
              onchange={(v) => setAccountPlan(id, v)}
            />
            <span class="extra">
              {#if plan && plan.id !== 'api' && plan.monthly_usd !== 0}
                {@const key = priceKey(id, plan.id)}
                {@const own = app.settings?.account_prices?.[key]}
                <label class="price">
                  <span class="subtle small">{t('value.price')}</span>
                  <input class="field" inputmode="decimal" value={fmtInput(own)} placeholder={fallbackPrice(p, plan)} aria-label={listText([accountName(id, p), t('value.price')])} onchange={(e) => { if (!setAccountPrice(key, e.currentTarget.value)) e.currentTarget.value = fmtInput(own) }} title={plan.price_note?.[i18n.lang] ?? ''} />
                </label>
                {@const day = app.settings?.renewal_days?.[id]}
                <label class="price" title={t('value.renewal.help')}>
                  <span class="subtle small">{t('value.renewal')}</span>
                  <input class="field day" inputmode="numeric" maxlength="2" value={day ?? ''} placeholder={String(app.settings?.renewal_days?.[p] ?? '—')} aria-label={listText([accountName(id, p), t('value.renewal')])} onchange={(e) => { if (!setRenewal(id, e.currentTarget.value)) e.currentTarget.value = String(day ?? '') }} />
                </label>
              {:else if !plan && a.read_plan}
                <span class="subtle small">{t('accounts.plan.which')}</span>
              {/if}
            </span>
          {:else}
            <span class="pad"></span><span class="pad"></span>
          {/if}
          <span class="subtle small seen">{t('accounts.seen', { from: fmtDate(a.first_ms, 'short'), to: fmtDate(a.last_ms, 'short') })}</span>
          <span class="num small reqs">{fmtCompact(a.requests)} {t(a.requests === 1 ? 'accounts.request' : 'accounts.requests')}</span>
        </div>
      {/each}
    </section>
  {/each}

  <section class="card" id="limits-plans-budget">
    <h2>{t('settings.budget')}</h2>
    <p class="subtle small help">{t('settings.budget.help')}</p>
    <label class="budget small muted">
      <input class="field" inputmode="decimal" aria-label={t('settings.budget')} placeholder={t('settings.budget.off')} value={budgetText()} onchange={(e) => setBudget(e.currentTarget)} />
      {app.settings?.currency ?? 'USD'}
    </label>
  </section>

  <section class="card" id="limits-plans-estimates">
    <h2>{t('limits.thresholds')}</h2>
    <p class="subtle small help">{t('limits.thresholds.help')}</p>
    {#each app.settings?.thresholds ?? [] as th (th.provider + th.window)}
      {@const name = limitWindow(t(`provider.${th.provider}`), th.window)}
      <div class="list-row">
        <span>{name}</span>
        <span class="spacer"></span>
        <span class="num">{th.cost_usd ? fmtMoney(th.cost_usd) : `${fmtCompact(th.tokens ?? 0)} ${t('metric.tokens')}`}</span>
        <button class="btn ghost" aria-label="{t('common.remove')}: {name}" onclick={() => removeThreshold(th)}><Icon name="trash" size={15} /></button>
      </div>
    {/each}
    <div class="add">
      <Select label={t('history.filter.provider')} value={draftProvider ?? ''} disabled={!draftProvider} options={providers.map((p) => ({ value: p, label: t(`provider.${p}`) }))} onchange={(v) => (draft.provider = v as Provider)} />
      <Select label={t('history.filter.window')} value={draft.window} options={[{ value: 'five_hour', label: windowLabel('five_hour') }, { value: 'seven_day', label: windowLabel('seven_day') }]} onchange={(v) => (draft.window = v)} />
      <Select label={t('limits.thresholdKind')} value={draftKind} options={[{ value: 'cost', label: `${t('metric.cost')} (USD)` }, { value: 'tokens', label: t('metric.tokens') }]} onchange={(v) => (draftKind = v as 'cost' | 'tokens')} />
      <input class="field" inputmode="decimal" bind:value={draftValue} placeholder={draftKind === 'cost' ? '50' : '5000000'} aria-label={draftKind === 'cost' ? t('limits.thresholdCost') : t('limits.thresholdTokens')} />
      <button class="btn" onclick={addThreshold} disabled={!draftProvider}><Icon name="plus" size={14} />{t('limits.addThreshold')}</button>
    </div>
  </section>
{:else}
  {#if plans}
    <div class="summary">
      <span class="small">{chosen.length ? t('limits.plans.summary', { list: new Intl.ListFormat(i18n.lang, { type: 'conjunction' }).format(chosen) }) : t('limits.plans.none')}</span>
      <button type="button" class="txt" onclick={() => navigate('limits:plans', { from: true })}>{chosen.length ? t('limits.plans.edit') : t('limits.plans.choose')}</button>
    </div>
  {/if}

  {#if cards.length}
    <section class="glance card" aria-label={t('limits.pace.title')}>
      <div class="tiles">
        <div class="tile">
          <span class="tile-label">{t('limits.sum.fills')}</span>
          <b class="tile-val" class:bad={short > 0}>{short ? t('limits.sum.count', { n: short }) : t('limits.sum.none')}</b>
          <span class="tile-sub">{full.length ? t('limits.sum.full', { name: rowName(full[0]) }) : filling.length ? t('limits.sum.fillsAt', { name: rowName(filling[0]), t: fmtWhen(filling[0].forecast?.fills_at_ms ?? 0) }) : allLast ? t('limits.sum.fillsNone') : t('limits.sum.fillsUnknown')}</span>
        </div>
        <div class="tile">
          <span class="tile-label">{t('limits.sum.next')}</span>
          <b class="tile-val num">{nextReset ? fmtSpan((nextReset.resets_at ?? 0) * 1000 - now) : t('limits.sum.none')}</b>
          <span class="tile-sub">{nextReset ? rowName(nextReset) : t('limits.sum.nextNone')}</span>
        </div>
        <div class="tile">
          <span class="tile-label">{t('limits.sum.unknown')}</span>
          <b class="tile-val">{unknown ? t('limits.sum.count', { n: unknown }) : t('limits.sum.none')}</b>
          <span class="tile-sub">{unknown ? t('limits.sum.unknownSub') : t('limits.sum.unknownNone')}</span>
        </div>
      </div>
    </section>
  {/if}

  {#each routes as r (r.provider)}
    <div class="route" role="status">
      <span class="route-text"><b>{t('route.title')}</b> {routeText(r)}</span>
      <button type="button" class="txt" onclick={() => save({ router_page: false })}>{t('route.off')}</button>
    </div>
  {/each}

  <LimitNotices bind:covered bind:st={capture} />
  {#if providers.includes('anthropic') && onSubscription(app.settings, app.accounts, 'anthropic')}<EarlyRestartNotice />{/if}

  {#if cards.length === 0 && covered.length === 0}
    <div class="banner"><Icon name="info" size={16} />{t('limits.none')}</div>
  {/if}

  {#if cards.length}
    <div class="legend">
      <h2>{t('limits.pace.title')}</h2>
      <span class="keys">
        <span class="key"><span class="swatch"></span>{t(left ? 'limits.pace.keyLeft' : 'limits.pace.keyUsed')}</span>
        <span class="key"><span class="swatch ahead"></span>{t('limits.pace.keyAhead')}</span>
        <span class="key"><span class="tick"></span>{t(left ? 'limits.pace.keyNowLeft' : 'limits.pace.keyNow')}</span>
      </span>
    </div>
  {/if}

  <div class="cards">
    {#each cards as g (g.key)}
      <LimitCard group={g} {capture} onchanged={refresh} />
    {/each}
  </div>

  {#if cards.some((g) => g.rows.some((l) => l.forecast !== null))}
    <p class="foot">{t('limits.pace.note')}</p>
  {/if}

  {#if app.settings?.enabled_sources.includes('opencode') && app.limits.some((l) => l.provider === 'anthropic' || l.provider === 'openai')}
    <p class="foot">{t('limits.opencode')}</p>
  {/if}

  {#if app.settings?.enabled_sources.includes('claude_code') || app.settings?.enabled_sources.includes('codex')}
    <div class="card auto-link">
      <span class="small">{autoActive ? t('limits.auto.active', { n: autoActive }) : t('limits.auto.off')}</span>
      <span class="spacer"></span>
      <button type="button" class="txt" onclick={() => navigate('automations', { from: true })}>{t('limits.auto.open')}</button>
    </div>
  {/if}
{/if}
</div>

<style>
  .auto-link {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 10px 16px;
    padding: 12px 16px;
    margin-bottom: 16px;
    color: var(--ink-2);
  }
  .route {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 8px 16px;
    padding: 12px 16px;
    margin-bottom: 14px;
    border-radius: 12px;
    background: var(--surface);
    border: 0.5px solid var(--hairline);
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .route-text {
    flex: 1 1 420px;
    min-width: 0;
  }
  .route b {
    font-weight: 620;
    color: var(--ink);
  }
  .txt {
    padding: 2px 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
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
  /* three side by side, or three compact rows when they would not fit: never two over one */
  /* one card split by thin lines, as the figures on Usage and Conversations */
  .glance {
    container-type: inline-size;
    padding: 0;
    margin-bottom: 16px;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .tile {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 16px 18px;
    min-width: 0;
  }
  .tile + .tile {
    border-left: 0.5px solid var(--hairline);
  }
  .tile-label,
  .tile-sub {
    font-size: 12px;
    color: var(--ink-3);
  }
  .tile-sub {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
  .tile-val {
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.02em;
    white-space: nowrap;
  }
  @container (max-width: 540px) {
    .tiles {
      grid-template-columns: minmax(0, 1fr);
    }
    .tile + .tile {
      border-left: 0;
      border-top: 0.5px solid var(--hairline);
    }
    .tile {
      display: grid;
      grid-template-columns: minmax(0, 1fr) auto;
      grid-template-areas:
        'label value'
        'sub value';
      align-items: center;
      gap: 2px 16px;
      padding: 11px 14px;
    }
    .tile-label {
      grid-area: label;
    }
    .tile-sub {
      grid-area: sub;
    }
    .tile-val {
      grid-area: value;
      font-size: 18px;
    }
  }
  .tile-val.bad {
    color: var(--warn-ink);
  }
  /* the keys move under the title as one group when they do not fit beside it */
  .legend {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px 24px;
    margin: 6px 2px 12px;
    font-size: 12px;
    color: var(--ink-3);
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 16px;
  }
  .legend h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 650;
    color: var(--ink);
  }
  .key {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    white-space: nowrap;
  }
  .swatch {
    width: 18px;
    height: 6px;
    border-radius: 3px;
    background: var(--accent);
  }
  .swatch.ahead {
    background: repeating-linear-gradient(135deg, var(--accent) 0 3px, transparent 3px 6px);
    opacity: 0.75;
  }
  .tick {
    width: 2px;
    height: 14px;
    border-radius: 1px;
    background: var(--ink);
  }
  .foot {
    margin: 0 2px 12px;
    font-size: 12px;
    line-height: 1.5;
    color: var(--ink-3);
  }
  .price {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .price .field {
    width: 128px;
  }
  .price .field.day {
    width: 52px;
    text-align: center;
  }
  /* the tabs sit at the right, as on Share and Widget */
  header.bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px 12px;
    padding: 12px 0 16px;
  }
  section,
  .failed {
    margin-bottom: 16px;
  }
  .plans {
    display: flex;
    flex-direction: column;
    gap: 0;
    container: plans / inline-size;
  }
  .plans-head {
    margin-bottom: 10px;
  }
  .plans-head h2 {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  /* name, plan list, then price and links; on a narrow window the extras move under the list */
  .plan-row {
    display: grid;
    grid-template-columns: 164px 230px minmax(0, 1fr);
    align-items: center;
    gap: 8px 12px;
    padding: 10px 0;
    border-top: 0.5px solid var(--hairline);
  }
  .plan-row:first-of-type {
    border-top: 0;
    padding-top: 2px;
  }
  .plan-row:last-of-type {
    padding-bottom: 2px;
  }
  .extra {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 12px;
    min-width: 0;
  }
  @container plans (max-width: 820px) {
    .plan-row {
      grid-template-columns: 196px minmax(0, 240px) minmax(0, 1fr);
    }
    .extra {
      grid-column: 2 / -1;
    }
  }
  @container plans (max-width: 520px) {
    .plan-row {
      grid-template-columns: minmax(0, 1fr);
    }
    .extra {
      grid-column: 1;
    }
  }
  .cards {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin-bottom: 14px;
  }
  /* written the way the limit cards write it, without a pill */
  .in-use {
    font-size: 12px;
    font-weight: 560;
    color: var(--accent-text);
  }
  .accounts h2 {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .accounts {
    container: accounts / inline-size;
  }
  /* name, in-use mark, plan, price, then when it was seen */
  .acct-row {
    display: grid;
    grid-template-columns: 168px 84px 176px auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px 12px;
    padding: 6px 0;
    border-top: 0.5px solid var(--hairline);
  }
  .acct-row > .field {
    min-width: 0;
  }
  .acct-row .extra {
    min-width: 0;
  }
  .acct-row .price {
    white-space: nowrap;
  }
  .acct-row .price .field {
    width: 128px;
  }
  .acct-row .price .field.day {
    width: 52px;
  }
  .seen {
    min-width: 0;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .reqs {
    text-align: right;
    white-space: nowrap;
  }
  @container accounts (max-width: 1080px) {
    .acct-row {
      grid-template-columns: minmax(0, 340px) minmax(0, 1fr);
    }
    .seen {
      text-align: left;
    }
    .acct-row .pad {
      display: none;
    }
  }
  /* too narrow for the price and renewal fields beside the name: one under another */
  @container accounts (max-width: 600px) {
    .acct-row {
      grid-template-columns: minmax(0, 1fr);
    }
    .acct-row > span:empty {
      display: none;
    }
    .reqs {
      text-align: left;
    }
  }
  .unknown {
    font-weight: 600;
    color: var(--ink-2);
  }
  .help {
    margin: 4px 0 8px;
    max-width: 720px;
  }
  .add {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    margin-top: 12px;
  }
  .add input {
    width: 120px;
  }
  .spacer {
    flex: 1;
  }
  .summary {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px 12px;
    margin: 0 0 14px;
    color: var(--ink-3);
  }
  /* rounded as the card in it, so the ring a link draws around it follows its corners */
  .value {
    margin-bottom: 16px;
    border-radius: var(--radius);
  }
  h2.section {
    display: flex;
    align-items: baseline;
    gap: 10px;
    margin: 8px 0 12px;
  }
  .basis {
    font-weight: 400;
  }
  .advice {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(420px, 100%), 1fr));
    gap: 16px;
    margin-bottom: 16px;
  }
  .budget {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .budget .field {
    width: 140px;
  }
  .tabs {
    margin-bottom: 16px;
  }
</style>
