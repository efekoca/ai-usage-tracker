<script lang="ts">
  import { onMount } from 'svelte'
  import { app, latest, navigate, refresh, saveSettings, setFilter, toolColor } from '../lib/store.svelte'
  import { api, type Group, type ProjectDetail, type ProjectDetails, type ProjectRow } from '../lib/api'
  import { fmtCompact, fmtDate, fmtDateTime, fmtInput, fmtInt, fmtMoney, fmtPct, parseNumber, searchKey, t, toolLabel } from '../lib/i18n.svelte'
  import Icon from '../components/Icon.svelte'
  import Branches from '../components/Branches.svelte'
  import BarList from '../components/charts/BarList.svelte'

  type SortKey = 'name' | 'requests' | 'cacheHit' | 'activeDays' | 'tokens' | 'cost'

  let rows: ProjectRow[] = $state([])
  let detailsState = $state<{ scope: string; data: ProjectDetails } | null>(null)
  let loaded = $state(false)
  let loadFailed = $state('')
  let saveFailed = $state('')
  let menu = $state<number | null>(null)
  let expanded = $state<string | null>(null)
  let query = $state('')
  let sortKey = $state<SortKey>('cost')
  let desc = $state(true)
  let budgetInput = $state('')
  let budgetErr = $state('')
  let savingBudget = $state(false)
  const triggers: Record<number, HTMLButtonElement | null> = {}

  const scopeKey = $derived(JSON.stringify([app.period, app.filter]))
  const details = $derived(detailsState?.scope === scopeKey ? detailsState.data : null)

  $effect(() => {
    void app.tick
    return latest(
      () => api.projectsForSettings(),
      (r) => {
        rows = r
        loaded = true
        loadFailed = ''
      },
      (e) => (loadFailed = String(e)),
    )
  })
  $effect(() => {
    void app.tick
    const period = $state.snapshot(app.period)
    const filter = $state.snapshot(app.filter)
    const scope = JSON.stringify([period, filter])
    if (typeof api.projectDetails !== 'function') return
    return latest(
      () => api.projectDetails(period, filter),
      (d) => (detailsState = { scope, data: d }),
      () => (detailsState = null),
    )
  })
  onMount(() => {
    const away = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest?.('.menu-wrap')) menu = null
    }
    window.addEventListener('pointerdown', away)
    return () => window.removeEventListener('pointerdown', away)
  })

  const byId = $derived(new Map((app.report?.by_project ?? []).map((g) => [g.key, g])))
  const detailByKey = $derived(new Map((details?.rows ?? []).map((d) => [d.key, d])))
  // Derive Share denominator from the same source as the row totals so lagged periods never explode percentages
  const totalCost = $derived(
    details
      ? details.rows.reduce((sum, row) => sum + (row.totals.events > 0 ? row.totals.cost_usd : 0), 0)
      : (app.report?.totals.cost_usd ?? 0),
  )
  const hideAll = $derived(!!app.settings?.hide_project_names)
  const budgets = $derived(app.settings?.project_budgets ?? {})
  const fx = $derived(app.settings && app.settings.currency !== 'USD' && app.settings.fx_rate > 0 ? app.settings.fx_rate : 1)

  const name = (p: ProjectRow) => (hideAll || p.hidden ? `${t('projects.hidden')} #${p.id}` : p.name)
  const totalsOf = (key: string): Group['totals'] | null => detailByKey.get(key)?.totals ?? byId.get(key)?.totals ?? null
  const isActive = (tot: Group['totals'] | null): tot is Group['totals'] => !!tot && tot.events > 0
  const cacheHitOf = (tot: Group['totals'] | null): number | null => {
    if (!tot?.tokens || tot.events <= 0) return null
    const prompt = (tot.tokens.input ?? 0) + (tot.tokens.cache_read ?? 0) + (tot.tokens.cache_write ?? 0)
    return prompt > 0 ? ((tot.tokens.cache_read ?? 0) / prompt) * 100 : null
  }
  const costPerReqOf = (tot: Group['totals'] | null): number | null => {
    if (!tot || tot.events <= 0) return null
    const priced = tot.events - (tot.unpriced_events ?? 0)
    if (priced <= 0) return null
    return tot.cost_usd / priced
  }
  const barUsesCost = (list: Group[]) => list.length > 0 && list.every((x) => (x.totals.unpriced_events ?? 0) === 0) && list.some((x) => x.totals.cost_usd > 0)

  const filtered = $derived.by(() => {
    const q = searchKey(query.trim())
    const list = rows.filter((p) => {
      if (!q) return true
      if (searchKey(name(p)).includes(q)) return true
      if (!hideAll && !p.hidden && searchKey(p.path).includes(q)) return true
      return false
    })
    // Return `null` when a project has no metric for the chosen sort column so idle/missing rows always sink to the bottom
    const metricOf = (p: ProjectRow): number | null => {
      const key = String(p.id)
      const tot = totalsOf(key)
      if (!isActive(tot)) return null
      const det = detailByKey.get(key)
      switch (sortKey) {
        case 'requests':
          return tot.events
        case 'cacheHit':
          return cacheHitOf(tot)
        case 'activeDays':
          return det ? det.active_days : null
        case 'tokens':
          return tot.total_tokens
        case 'cost':
        default:
          return tot.unpriced_events === tot.events ? null : tot.cost_usd
      }
    }
    return [...list].sort((a, b) => {
      if (sortKey === 'name') {
        const cmp = name(a).localeCompare(name(b))
        return desc ? -cmp : cmp
      }
      const va = metricOf(a)
      const vb = metricOf(b)
      if (va === null && vb === null) {
        // Keep active-but-unpriced projects ahead of completely idle ones
        const aa = isActive(totalsOf(String(a.id))) ? 1 : 0
        const ab = isActive(totalsOf(String(b.id))) ? 1 : 0
        if (aa !== ab) return ab - aa
        return name(a).localeCompare(name(b))
      }
      if (va === null) return 1
      if (vb === null) return -1
      const d = vb - va
      if (d !== 0) return desc ? d : -d
      return name(a).localeCompare(name(b))
    })
  })
  const noProject = $derived(!query.trim() ? byId.get('none') : undefined)

  function sortBy(k: SortKey) {
    if (sortKey === k) desc = !desc
    else {
      sortKey = k
      desc = k !== 'name'
    }
  }
  const sortArrow = (k: SortKey) => (sortKey === k ? (desc ? ' ↓' : ' ↑') : '')

  function openDetail(key: string) {
    if (expanded === key) {
      expanded = null
      return
    }
    expanded = key
    const existing = budgets[key]
    budgetInput = existing && existing > 0 ? fmtInput(Math.round(existing * fx * 100) / 100) : ''
    budgetErr = ''
  }

  async function saveBudget(projectId: number, raw: string) {
    const trimmed = raw.trim()
    const key = String(projectId)
    let nextUsd: number | null = null
    if (trimmed) {
      const parsed = parseNumber(trimmed)
      if (parsed === null || !Number.isFinite(parsed) || parsed <= 0) {
        budgetErr = t('projects.budget.invalid')
        return
      }
      nextUsd = parsed / fx
    }
    savingBudget = true
    budgetErr = ''
    try {
      await saveSettings((s) => {
        const next = { ...(s.project_budgets ?? {}) }
        if (nextUsd === null) delete next[key]
        else next[key] = nextUsd
        return { project_budgets: next }
      })
      saveFailed = ''
      if (expanded === key) {
        budgetInput = nextUsd === null ? '' : fmtInput(Math.round(nextUsd * fx * 100) / 100)
      }
    } catch (e) {
      saveFailed = String(e)
    } finally {
      savingBudget = false
    }
  }

  async function toggle(p: ProjectRow, hidden: boolean) {
    menu = null
    // the menu item goes away with the menu, whatever the save does
    triggers[p.id]?.focus()
    try {
      await api.setProjectHidden(p.id, hidden)
    } catch (e) {
      saveFailed = String(e)
      return
    }
    saveFailed = ''
    p.hidden = hidden
    refresh()
  }
  function focus(id: number) {
    menu = null
    setFilter({ ...app.filter, projects: [id] })
    navigate('overview', { from: true })
  }
  function focusFirst(node: HTMLElement) {
    node.querySelector<HTMLElement>('[role="menuitem"]')?.focus()
  }
  function menuKeys(e: KeyboardEvent, id: number) {
    if (e.key === 'Escape') {
      menu = null
      triggers[id]?.focus()
    } else if (e.key === 'Tab') {
      menu = null
    }
  }

  function budgetMeter(key: string, det: ProjectDetail | undefined) {
    const limit = budgets[key] ?? 0
    if (limit <= 0) return null
    const spent = det?.month_spent_usd ?? 0
    const used = (spent / limit) * 100
    const pace = det?.month_projected_usd != null ? (det.month_projected_usd / limit) * 100 : null
    const level = used >= 100 ? 'high' : used >= 80 || (pace ?? 0) > 100 ? 'warn' : 'ok'
    return { limit, spent, used, pace, projected: det?.month_projected_usd ?? null, level }
  }
</script>

{#if hideAll}
  <div class="privacy-note subtle small">
    <span class="icon-text"><Icon name="lock" size={13} />{t('projects.allHidden')}</span>
    <button class="btn ghost small" onclick={() => navigate('settings:privacy', { from: true })}>{t('settings.change')}</button>
  </div>
{/if}
{#if saveFailed || loadFailed}
  <div class="banner failed error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: saveFailed || loadFailed })}</div>
{/if}

{#if rows.length || noProject || !loadFailed}
<section class="card list-card">
  {#if rows.length > 5}
    <div class="search-bar">
      <Icon name="search" size={14} />
      <input type="search" placeholder={t('projects.search')} aria-label={t('projects.search')} bind:value={query} />
    </div>
  {/if}
  {#if filtered.length || noProject}
    <div class="list-row head">
      <button type="button" class="sort-btn left" onclick={() => sortBy('name')}>{t('branches.col.project')}{sortArrow('name')}</button>
      <button type="button" class="sort-btn num col-req" onclick={() => sortBy('requests')}>{t('projects.col.requests')}{sortArrow('requests')}</button>
      <button type="button" class="sort-btn num col-hit" onclick={() => sortBy('cacheHit')}>{t('projects.col.cacheHit')}{sortArrow('cacheHit')}</button>
      <button type="button" class="sort-btn num col-days" onclick={() => sortBy('activeDays')}>{t('projects.col.activeDays')}{sortArrow('activeDays')}</button>
      <button type="button" class="sort-btn num" onclick={() => sortBy('tokens')}>{t('metric.tokens')}{sortArrow('tokens')}</button>
      <button type="button" class="sort-btn num" onclick={() => sortBy('cost')}>{t('metric.cost')}{sortArrow('cost')}</button>
      <span class="num share">{t('breakdown.share')}</span>
      <span class="more-col"></span>
    </div>
  {:else if loaded}
    <p class="muted">{query.trim() && rows.length > 0 ? t('palette.empty') : t('common.empty')}</p>
  {:else if !loadFailed}
    <p class="muted">{t('common.loading')}</p>
  {/if}
  {#each filtered as p (p.id)}
    {@const key = String(p.id)}
    {@const g = byId.get(key)}
    {@const det = detailByKey.get(key)}
    {@const tot = det?.totals ?? g?.totals ?? null}
    {@const active = isActive(tot)}
    {@const hit = cacheHitOf(tot)}
    {@const cpr = costPerReqOf(tot)}
    {@const meter = budgetMeter(key, det)}
    {@const isOpen = expanded === key}
    <div class="proj-block" class:open={isOpen}>
      <div class="list-row">
        <button type="button" class="name" aria-expanded={isOpen} onclick={() => openDetail(key)} title={t('projects.details')}>
          <span class="chev" class:open={isOpen}><Icon name="chevron" size={13} /></span>
          <Icon name="folder" size={16} />
          <span class="name-stack">
            <span class="name-line">
              <span class="txt">{name(p)}</span>
              {#if !hideAll && !p.hidden}<span class="path subtle small">{p.path}</span>{/if}
            </span>
            {#if meter}
              <span class="mini-budget">
                <span class="mini-track" aria-hidden="true"><span class="mini-fill {meter.level}" style="width:{Math.min(100, meter.used)}%"></span></span>
                <span class="mini-txt num {meter.level}">{fmtMoney(meter.spent)} / {fmtMoney(meter.limit)} ({fmtPct(meter.used, 0)})</span>
              </span>
            {/if}
          </span>
        </button>
        {#if active}
          <span class="num col-req">{fmtInt(tot.events)}</span>
          <span class="num col-hit">{hit === null ? '—' : fmtPct(hit, 1)}</span>
          <span class="num col-days">{det ? fmtInt(det.active_days) : '—'}</span>
          <span class="num">{fmtCompact(tot.total_tokens)}</span>
          {#if tot.unpriced_events === tot.events}
            <span class="num money subtle" title={t('settings.pricing.noPrice')}>—</span>
            <span class="num subtle share">—</span>
          {:else}
            <span class="num money">
              <span>{tot.unpriced_events > 0 ? '≥ ' : ''}{fmtMoney(tot.cost_usd)}</span>
              {#if cpr !== null}<span class="sub-metric subtle">{fmtMoney(cpr)}</span>{/if}
            </span>
            <span class="num subtle share">{totalCost > 0 ? fmtPct((tot.cost_usd / totalCost) * 100, 1) : '—'}</span>
          {/if}
        {:else}
          <span class="subtle small idle">—</span>
        {/if}
        <!-- while every name is hidden, one project's own setting changes nothing in view -->
        {#if hideAll}
          <span class="more-col"></span>
        {:else}
          <div class="menu-wrap">
            <button
              class="btn ghost square"
              class:active={menu === p.id}
              bind:this={() => triggers[p.id], (el) => (triggers[p.id] = el)}
              aria-label="{t('projects.actions')}: {name(p)}"
              aria-haspopup="menu"
              aria-expanded={menu === p.id}
              onclick={() => (menu = menu === p.id ? null : p.id)}
            >
              <Icon name="more" size={15} />
            </button>
            {#if menu === p.id}
              <div class="menu" role="menu" tabindex="-1" use:focusFirst onkeydown={(e) => menuKeys(e, p.id)}>
                <button role="menuitem" onclick={() => toggle(p, !p.hidden)}>
                  <Icon name={p.hidden ? 'eye' : 'eyeOff'} size={14} />
                  <span>{t(p.hidden ? 'projects.showName' : 'projects.hideName')}</span>
                </button>
                {#if active}
                  <button role="menuitem" onclick={() => focus(p.id)}>
                    <Icon name="filter" size={14} />
                    <span>{t('projects.filter')}</span>
                  </button>
                {/if}
                <button role="menuitem" onclick={() => { menu = null; if (!isOpen) openDetail(key) }}>
                  <Icon name="chart" size={14} />
                  <span>{t('projects.budget.set')}</span>
                </button>
              </div>
            {/if}
          </div>
        {/if}
      </div>

      {#if isOpen}
        <div class="detail-pane">
          <div class="detail-top">
            <div class="detail-facts">
              {#if active}
                {#if det}
                  <div><span class="subtle small">{t('projects.sessions')}</span><b class="num">{fmtInt(det.sessions)}</b></div>
                  <div><span class="subtle small">{t('projects.col.activeDays')}</span><b class="num">{fmtInt(det.active_days)}</b></div>
                {/if}
                <div><span class="subtle small">{t('projects.col.requests')}</span><b class="num">{fmtInt(tot.events)}</b></div>
                <div><span class="subtle small">{t('projects.col.costPerReq')}</span><b class="num">{cpr === null ? '—' : fmtMoney(cpr)}</b></div>
                <div><span class="subtle small">{t('projects.col.cacheHit')}</span><b class="num">{hit === null ? '—' : fmtPct(hit, 1)}</b></div>
                {#if tot.cache_savings_usd > 0}
                  <div><span class="subtle small">{t('projects.cacheSaved')}</span><b class="num">{fmtMoney(tot.cache_savings_usd)}</b></div>
                {/if}
              {/if}
              {#if det?.last_seen_ms}
                <div><span class="subtle small">{t('projects.lastSeen')}</span><b>{fmtDateTime(det.last_seen_ms)}</b></div>
              {/if}
            </div>
            {#if active}
              <button type="button" class="btn ghost small" onclick={() => focus(p.id)}>
                <Icon name="filter" size={13} />{t('projects.filter')}
              </button>
            {/if}
          </div>

          {#if det && (det.by_tool.length > 0 || det.top_models.length > 0)}
            {@const toolsUseCost = barUsesCost(det.by_tool)}
            {@const modelsUseCost = barUsesCost(det.top_models)}
            <div class="detail-lists">
              {#if det.by_tool.length > 0}
                <div>
                  <h3>{t('projects.tools')}</h3>
                  <BarList
                    ariaLabel={t('projects.tools')}
                    items={det.by_tool.map((x) => ({
                      key: x.key,
                      label: toolLabel(x.key),
                      value: toolsUseCost ? x.totals.cost_usd : x.totals.total_tokens,
                      color: toolColor[x.key],
                    }))}
                    format={toolsUseCost ? (v) => fmtMoney(v) : fmtCompact}
                    max={4}
                  />
                </div>
              {/if}
              {#if det.top_models.length > 0}
                <div>
                  <h3>{t('projects.models')}</h3>
                  <BarList
                    ariaLabel={t('projects.models')}
                    items={det.top_models.map((x) => ({
                      key: x.key,
                      label: x.label,
                      value: modelsUseCost ? x.totals.cost_usd : x.totals.total_tokens,
                    }))}
                    format={modelsUseCost ? (v) => fmtMoney(v) : fmtCompact}
                    max={5}
                  />
                </div>
              {/if}
            </div>
          {/if}

          <div class="budget-box">
            <div class="budget-head">
              <div>
                <h3>{t('projects.budget.title')}</h3>
                <p class="subtle small">
                  {t('projects.budget.help', { month: details ? fmtDate(details.month, 'monthLong') : fmtDate(app.today, 'monthLong') })}
                </p>
              </div>
              <form
                class="budget-form"
                onsubmit={(e) => {
                  e.preventDefault()
                  saveBudget(p.id, budgetInput)
                }}
              >
                <span class="curr subtle small">{app.settings?.currency ?? 'USD'}</span>
                <input
                  type="text"
                  inputmode="decimal"
                  aria-label={t('projects.budget.title')}
                  placeholder={t('projects.budget.placeholder')}
                  bind:value={budgetInput}
                  disabled={savingBudget}
                />
                <button type="submit" class="btn small" disabled={savingBudget}>{t('projects.budget.save')}</button>
                {#if (budgets[key] ?? 0) > 0}
                  <button type="button" class="btn ghost small" disabled={savingBudget} onclick={() => saveBudget(p.id, '')}>{t('projects.budget.clear')}</button>
                {/if}
              </form>
            </div>
            {#if budgetErr}<p class="err small" role="alert">{budgetErr}</p>{/if}
            {#if meter}
              <div class="b-meter">
                <div class="b-nums">
                  <b class="num">{fmtMoney(meter.spent)}</b>
                  <span class="subtle">/ {fmtMoney(meter.limit)}</span>
                  <span class="spacer"></span>
                  <b class="num {meter.level}">{fmtPct(meter.used)}</b>
                </div>
                <div class="b-track" role="meter" aria-label={t('projects.budget.title')} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.min(100, Math.round(meter.used))} aria-valuetext={fmtPct(meter.used)}>
                  {#if meter.pace !== null && meter.pace > meter.used}<span class="b-pace {meter.level}" style="width:{Math.min(100, meter.pace)}%"></span>{/if}
                  <span class="b-fill {meter.level}" style="width:{Math.min(100, meter.used)}%"></span>
                </div>
                {#if meter.used >= 100}
                  <p class="small high">{t('projects.budget.over', { v: fmtMoney(meter.spent - meter.limit) })}</p>
                {:else if meter.projected !== null}
                  <p class="small" class:warn={(meter.pace ?? 0) > 100} class:subtle={(meter.pace ?? 0) <= 100}>
                    {t('projects.budget.pace', { v: fmtMoney(meter.projected) })}
                  </p>
                {/if}
              </div>
            {/if}
          </div>
        </div>
      {/if}
    </div>
  {/each}
  {#if noProject}
    {@const det = detailByKey.get('none')}
    {@const tot = det?.totals ?? noProject.totals}
    {@const hit = cacheHitOf(tot)}
    {@const cpr = costPerReqOf(tot)}
    <div class="list-row">
      <span class="name static"><Icon name="folder" size={16} /><span class="txt muted">{t('projects.noProject')}</span></span>
      <span class="num col-req">{fmtInt(tot.events)}</span>
      <span class="num col-hit">{hit === null ? '—' : fmtPct(hit, 1)}</span>
      <span class="num col-days">{det ? fmtInt(det.active_days) : '—'}</span>
      <span class="num">{fmtCompact(tot.total_tokens)}</span>
      {#if tot.unpriced_events === tot.events}
        <span class="num money subtle" title={t('settings.pricing.noPrice')}>—</span>
        <span class="num subtle share">—</span>
      {:else}
        <span class="num money">
          <span>{tot.unpriced_events > 0 ? '≥ ' : ''}{fmtMoney(tot.cost_usd)}</span>
          {#if cpr !== null}<span class="sub-metric subtle">{fmtMoney(cpr)}</span>{/if}
        </span>
        <span class="num subtle share">{totalCost > 0 ? fmtPct((tot.cost_usd / totalCost) * 100, 1) : '—'}</span>
      {/if}
      <span class="more-col"></span>
    </div>
  {/if}
</section>
{/if}

<Branches />

<style>
  .privacy-note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 12px;
  }
  .failed {
    margin-bottom: 12px;
  }
  .list-card {
    padding: 8px 20px;
  }
  .search-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    margin: 4px 0 8px;
    border-radius: 8px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink-3);
  }
  .search-bar input {
    flex: 1;
    border: 0;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    outline: none;
  }
  .proj-block {
    border-bottom: 0.5px solid var(--hairline);
  }
  .proj-block:last-of-type {
    border-bottom: 0;
  }
  .proj-block > .list-row {
    border-bottom: 0;
  }
  .list-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 74px 76px 66px 82px 96px 56px 32px;
    gap: 10px;
    align-items: center;
    min-height: 44px;
  }
  .head {
    min-height: 0;
    padding: 8px 0 6px;
    border-bottom: 0.5px solid var(--hairline);
    font-size: 12px;
    font-weight: 500;
    color: var(--ink-2);
  }
  .sort-btn {
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    padding: 0;
    cursor: pointer;
    white-space: nowrap;
  }
  .sort-btn.left {
    text-align: left;
  }
  .sort-btn:hover {
    color: var(--ink);
  }
  .head .num {
    white-space: nowrap;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    border: 0;
    background: transparent;
    padding: 6px 8px;
    margin-left: -8px;
    border-radius: 8px;
    text-align: left;
    cursor: pointer;
  }
  .name.static {
    cursor: default;
  }
  button.name:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .name :global(svg) {
    color: var(--ink-3);
    flex: none;
  }
  .chev {
    display: inline-flex;
    transition: transform var(--dur) var(--ease);
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .name-stack {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    flex: 1;
  }
  .name-line {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }
  .txt {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-weight: 500;
    white-space: nowrap;
  }
  /* the path gives way before the name */
  .path {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mini-budget {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
  }
  .mini-track {
    width: 56px;
    height: 4px;
    border-radius: 2px;
    background: var(--surface-hover);
    overflow: hidden;
    flex: none;
  }
  .mini-fill {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--accent);
  }
  .mini-fill.warn,
  .b-fill.warn,
  .b-pace.warn {
    background: var(--serious);
  }
  .mini-fill.high,
  .b-fill.high,
  .b-pace.high {
    background: var(--critical);
  }
  .mini-txt {
    color: var(--ink-3);
  }
  .mini-txt.warn,
  .warn {
    color: var(--warn-ink);
  }
  .mini-txt.high,
  .high,
  .err {
    color: var(--bad-ink);
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .money {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    line-height: 1.2;
  }
  .sub-metric {
    font-size: 11px;
  }
  .idle {
    grid-column: span 6;
    text-align: right;
  }
  .detail-pane {
    padding: 12px 14px 16px;
    margin: 4px 0 12px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .detail-top {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .detail-facts {
    display: flex;
    flex-wrap: wrap;
    gap: 10px 20px;
  }
  .detail-facts > div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .detail-facts b {
    font-size: 13.5px;
    font-weight: 600;
  }
  .detail-lists {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 16px;
  }
  .detail-pane h3 {
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
    margin: 0 0 8px;
  }
  .budget-box {
    padding-top: 12px;
    border-top: 0.5px solid var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .budget-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .budget-head p {
    margin: 0;
  }
  .budget-form {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .budget-form input {
    width: 96px;
    height: 28px;
    padding: 0 8px;
    border-radius: 7px;
    border: 0.5px solid var(--hairline-strong);
    background: var(--surface);
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .b-meter {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .b-nums {
    display: flex;
    align-items: baseline;
    gap: 5px;
    font-size: 13px;
  }
  .spacer {
    flex: 1;
  }
  .b-track {
    position: relative;
    height: 7px;
    border-radius: 4px;
    background: var(--surface-hover);
    overflow: hidden;
  }
  .b-fill,
  .b-pace {
    position: absolute;
    inset: 0 auto 0 0;
    border-radius: 4px;
    background: var(--accent);
  }
  .b-pace {
    opacity: 0.3;
  }
  .b-meter p {
    margin: 0;
  }
  .menu-wrap {
    position: relative;
    display: flex;
    justify-content: flex-end;
  }
  .square {
    width: 30px;
    padding: 0;
    justify-content: center;
    color: var(--ink-3);
  }
  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 20;
    min-width: 170px;
    padding: 4px;
    border-radius: 10px;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    box-shadow: var(--shadow-pop);
  }
  .menu button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    text-align: left;
    white-space: nowrap;
  }
  .menu button:hover,
  .menu button:focus-visible {
    background: var(--surface-hover);
    outline: none;
  }
  /* the keyboard's place in the menu shows as a ring too, not only a faint tint */
  .menu button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  @container main (max-width: 920px) {
    .list-row {
      grid-template-columns: minmax(0, 1fr) 74px 76px 82px 96px 32px;
    }
    .col-days,
    .share {
      display: none;
    }
    .idle {
      grid-column: span 4;
    }
  }
  @container main (max-width: 680px) {
    .list-row {
      grid-template-columns: minmax(0, 1fr) auto auto 32px;
      gap: 12px;
    }
    .col-req,
    .col-hit,
    .col-days,
    .share {
      display: none;
    }
    .idle {
      grid-column: span 2;
    }
  }
</style>
