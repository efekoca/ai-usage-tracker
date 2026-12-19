<script lang="ts">
  import { onMount, tick, untrack } from 'svelte'
  import { accountKey, app, latest, navLabel, providerAccount, setFilter, setPeriod } from '../lib/store.svelte'
  import { clientLabel, localDate, t, toolLabel } from '../lib/i18n.svelte'
  import { api, type Period, type Tool } from '../lib/api'
  import { lastMonthRange, lastWeekRange, MORE_CHOICES, QUICK_CHOICES, type MoreChoice, type PeriodChoice } from '../lib/periods'
  import Select from './Select.svelte'
  import Icon from './Icon.svelte'

  let { controls = true }: { controls?: boolean } = $props()

  const twoWeeks = (today: string) => {
    const d = new Date(`${today}T00:00:00`)
    return { from: localDate(new Date(d.getFullYear(), d.getMonth(), d.getDate() - 13)), to: today }
  }
  const start = app.period.kind === 'custom' ? app.period : twoWeeks(app.today)
  let from = $state(start.from)
  let to = $state(start.to)
  // a range counts as "last week" or "last month" only when it was picked as one, not because its dates match
  const picked = (): PeriodChoice => (app.period.kind === 'custom' ? (app.periodPreset ?? 'custom') : app.period.kind)
  let customOpen = $state(picked() === 'custom')
  // a period set elsewhere (the empty page's "all time") closes the custom range
  $effect(() => {
    if (app.period.kind !== 'custom') customOpen = false
  })
  let moreHover = $state(false)
  let morePin = $state(false)
  const moreOpen = $derived(moreHover || morePin)
  let moreWrap: HTMLDivElement | undefined = $state()
  let moreBtn: HTMLButtonElement | undefined = $state()
  let filterBtn: HTMLButtonElement | undefined = $state()
  let fromInput: HTMLInputElement | undefined = $state()
  let moreOpenTimer: ReturnType<typeof setTimeout> | undefined
  let moreCloseTimer: ReturnType<typeof setTimeout> | undefined

  const clearMoreTimers = () => {
    clearTimeout(moreOpenTimer)
    clearTimeout(moreCloseTimer)
  }
  /** Closes the menu; a menu closed from the keyboard gives the focus back to its button. */
  function closeMore(refocus = true) {
    const inside = !!moreWrap?.contains(document.activeElement)
    clearMoreTimers()
    moreHover = false
    morePin = false
    if (inside && refocus) moreBtn?.focus()
  }
  function moreEnter() {
    clearTimeout(moreCloseTimer)
    if (moreOpen) return
    moreOpenTimer = setTimeout(() => (moreHover = true), 120)
  }
  function moreLeave() {
    clearTimeout(moreOpenTimer)
    if (!moreHover) return
    moreCloseTimer = setTimeout(() => (moreHover = false), 180)
  }
  function toggleMore(e: MouseEvent) {
    clearMoreTimers()
    if (morePin) {
      morePin = false
      moreHover = false
    } else {
      morePin = true
      // opened from the keyboard (Enter or Space), the focus goes to the chosen item, or the first
      if (e.detail === 0)
        tick().then(() => {
          const items = [...(moreWrap?.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]') ?? [])]
          ;(items.find((b) => b.getAttribute('aria-checked') === 'true') ?? items[0])?.focus()
        })
    }
  }
  // Tab out of the menu closes it, as a menu should
  function moreFocusOut(e: FocusEvent) {
    if (moreOpen && !moreWrap?.contains(e.relatedTarget as Node | null)) {
      clearMoreTimers()
      moreHover = false
      morePin = false
    }
  }

  // a range set from outside (last week moving on at midnight) is what Custom then starts from
  $effect(() => {
    const p = app.period
    if (p.kind !== 'custom' || untrack(() => customOpen)) return
    from = p.from
    to = p.to
  })
  // until a custom range is applied, the one offered moves on at midnight
  $effect(() => {
    const next = twoWeeks(app.today)
    if (untrack(() => app.period.kind) === 'custom') return
    from = next.from
    to = next.to
  })

  onMount(() => {
    // a click elsewhere keeps the focus where it lands
    const away = (e: PointerEvent) => {
      if (moreOpen && moreWrap && !moreWrap.contains(e.target as Node)) closeMore(false)
    }
    // a menu opened by the pointer alone closes on Escape too
    const escape = (e: KeyboardEvent) => {
      if (moreOpen && e.key === 'Escape' && !moreWrap?.contains(document.activeElement)) closeMore(false)
    }
    window.addEventListener('pointerdown', away)
    window.addEventListener('keydown', escape)
    return () => {
      clearMoreTimers()
      window.removeEventListener('pointerdown', away)
      window.removeEventListener('keydown', escape)
    }
  })

  let showFilters = $state(false)
  let models: string[] = $state([])
  let projects: { id: number; name: string; hidden: boolean }[] | null = $state(null)

  $effect(() => {
    const needProjects = showFilters || (app.filter.projects?.length ?? 0) > 0
    if (!showFilters && !needProjects) return
    void app.tick
    void app.settings?.hide_project_names
    const stop: (() => void)[] = []
    if (showFilters) stop.push(latest(() => api.models(), (m) => (models = m)))
    if (needProjects) stop.push(latest(() => api.projects(), (p) => (projects = p)))
    return () => stop.forEach((f) => f())
  })

  const choice = $derived<PeriodChoice>(customOpen ? 'custom' : picked())
  const moreActive = $derived((MORE_CHOICES as readonly string[]).includes(choice))
  const customError = $derived(!from || !to ? t('period.invalid.empty') : from > to ? t('period.invalid.order') : '')

  function pick(c: PeriodChoice) {
    closeMore()
    if (c === 'custom') {
      customOpen = true
      tick().then(() => fromInput?.focus())
      if (customError) {
        const r = app.period.kind === 'custom' ? app.period : twoWeeks(app.today)
        from = r.from
        to = r.to
      }
      applyCustom()
      return
    }
    customOpen = false
    if (c === 'lastWeek') {
      const r = lastWeekRange(app.today)
      from = r.from
      to = r.to
      setPeriod({ kind: 'custom', ...r }, 'lastWeek')
      return
    }
    if (c === 'lastMonth') {
      const r = lastMonthRange(app.today)
      from = r.from
      to = r.to
      setPeriod({ kind: 'custom', ...r }, 'lastMonth')
      return
    }
    setPeriod({ kind: c } as Period)
  }
  function applyCustom() {
    if (customError) return
    setPeriod({ kind: 'custom', from, to })
  }
  function onMenuKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault()
      closeMore()
      return
    }
    // Tab and Shift+Tab leave the menu for the control after or before it and close it
    if (e.key === 'Tab') {
      if (e.currentTarget === moreBtn) return
      e.preventDefault()
      closeMore(false)
      ;(e.shiftKey ? moreBtn : filterBtn)?.focus()
      return
    }
    const inMenu = e.currentTarget !== moreBtn
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && !(inMenu && (e.key === 'Home' || e.key === 'End'))) return
    e.preventDefault()
    const key = e.key
    // pinned, so a menu opened by hover does not close under the keyboard when the mouse leaves
    morePin = true
    tick().then(() => {
      const items = [...(moreWrap?.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]') ?? [])]
      if (!items.length) return
      if (key === 'Home' || key === 'End') return items[key === 'Home' ? 0 : items.length - 1].focus()
      const down = key === 'ArrowDown'
      const at = items.indexOf(document.activeElement as HTMLButtonElement)
      items[at < 0 ? (down ? 0 : items.length - 1) : (at + (down ? 1 : -1) + items.length) % items.length].focus()
    })
  }
  const customKey = (e: KeyboardEvent) => e.key === 'Enter' && !e.isComposing && applyCustom()

  const activeFilters = $derived(
    (app.filter.tools?.length ?? 0) +
      (app.filter.clients?.length ?? 0) +
      (app.filter.models?.length ?? 0) +
      (app.filter.projects?.length ?? 0) +
      (app.filter.accounts?.length ?? 0),
  )
  const pickedAccount = $derived(app.filter.accounts?.[0] ?? '')
  const tools: Tool[] = ['claude_code', 'codex', 'antigravity', 'opencode']

  type Chip = { id: string; kind: string; label: string; remove: () => void }
  const chips = $derived.by((): Chip[] => {
    const out: Chip[] = []
    for (const tl of app.filter.tools ?? []) {
      out.push({ id: `t:${tl}`, kind: t('common.tool'), label: toolLabel(tl), remove: () => setFilter({ ...app.filter, tools: (app.filter.tools ?? []).filter((x) => x !== tl) }) })
    }
    for (const c of app.filter.clients ?? []) {
      const key = app.filter.tools?.length === 1 ? `${app.filter.tools[0]}:${c}` : c
      out.push({ id: `c:${c}`, kind: t('common.client'), label: clientLabel(key, c), remove: () => setFilter({ ...app.filter, clients: (app.filter.clients ?? []).filter((x) => x !== c) }) })
    }
    for (const m of app.filter.models ?? []) {
      out.push({ id: `m:${m}`, kind: t('common.model'), label: m, remove: () => setFilter({ ...app.filter, models: (app.filter.models ?? []).filter((x) => x !== m) }) })
    }
    for (const id of app.filter.projects ?? []) {
      const p = projects?.find((x) => x.id === id)
      // until the list arrives a chip shows only the number, not "hidden"
      const label = !projects ? `#${id}` : !p || p.hidden || app.settings?.hide_project_names ? `${t('projects.hidden')} #${id}` : p.name
      out.push({ id: `p:${id}`, kind: t('common.project'), label, remove: () => setFilter({ ...app.filter, projects: (app.filter.projects ?? []).filter((x) => x !== id) }) })
    }
    for (const ak of app.filter.accounts ?? []) {
      const a = app.accounts.find((x) => accountKey(x.provider, x.id) === ak)
      const label = a ? providerAccount(a.provider, a.id) : ak
      out.push({ id: `a:${ak}`, kind: t('accounts.filter'), label, remove: () => setFilter({ ...app.filter, accounts: (app.filter.accounts ?? []).filter((x) => x !== ak) }) })
    }
    return out
  })
</script>

<header class="bar">
  <h1>{navLabel(app.view)}</h1>
  {#if controls}
    <!-- one group, so a narrow bar moves the period and the filters under the title together -->
    <div class="controls">
      <div class="periods" role="group" aria-label={t('period.label')}>
        {#each QUICK_CHOICES as q (q)}
          <button class="pbtn" class:active={choice === q} aria-pressed={choice === q} onclick={() => pick(q)}>{t(`period.${q}`)}</button>
        {/each}
        <div class="more-wrap" role="presentation" bind:this={moreWrap} onmouseenter={moreEnter} onmouseleave={moreLeave} onfocusout={moreFocusOut}>
          <button
            bind:this={moreBtn}
            class="pbtn more-btn"
            class:active={moreActive}
            aria-haspopup="menu"
            aria-expanded={moreOpen}
            onclick={toggleMore}
            onkeydown={onMenuKey}
          >
            <span>{moreActive ? t(`period.${choice}`) : t('period.more')}</span>
            <span class="chev" class:open={moreOpen}><Icon name="chevron" size={11} /></span>
          </button>
          {#if moreOpen}
            <div class="pmenu" role="menu" tabindex="-1" aria-label={t('period.more')} onkeydown={onMenuKey}>
              {#each MORE_CHOICES as m (m)}
                <button role="menuitemradio" tabindex="-1" aria-checked={choice === m} class:active={choice === m} onclick={() => pick(m as MoreChoice)}>
                  <span>{t(`period.${m}`)}</span>
                  {#if choice === m}<Icon name="check" size={13} />{/if}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      </div>
      <button class="btn filter-btn" bind:this={filterBtn} aria-expanded={showFilters} onclick={() => (showFilters = !showFilters)}>
        <Icon name="filter" size={15} />{t('common.filters')}{activeFilters ? ` (${activeFilters})` : ''}
      </button>
    </div>
  {/if}
</header>
{#if controls && customOpen}
  <div class="sub">
    <label>{t('period.from')} <input class="field" type="date" bind:this={fromInput} bind:value={from} max={to} aria-invalid={!!customError || undefined} aria-describedby={customError ? 'period-error' : undefined} onkeydown={customKey} /></label>
    <label>{t('period.to')} <input class="field" type="date" bind:value={to} min={from} aria-invalid={!!customError || undefined} aria-describedby={customError ? 'period-error' : undefined} onkeydown={customKey} /></label>
    <button class="btn primary" onclick={applyCustom} disabled={!!customError}>{t('period.apply')}</button>
    {#if customError}<span class="err" id="period-error" role="alert">{customError}</span>{/if}
  </div>
{/if}
{#if controls && !showFilters && chips.length}
  <div class="sub chips">
    {#each chips as c (c.id)}
      <button class="chip" aria-label={t('common.removeFilter', { name: c.label })} title={t('common.removeFilter', { name: c.label })} onclick={c.remove}>
        <span class="kind">{c.kind}</span>
        <span class="val">{c.label}</span>
        <Icon name="close" size={11} />
      </button>
    {/each}
    <button class="clear" onclick={() => setFilter({})}>{t('common.clearAll')}</button>
  </div>
{/if}
{#if controls && showFilters}
  <div class="sub filters">
    <label>
      {t('common.tool')}
      <Select label={t('common.tool')} value={app.filter.tools?.[0] ?? ''} minWidth={140} options={[{ value: '', label: t('common.all') }, ...tools.map((tl) => ({ value: tl, label: toolLabel(tl) }))]} onchange={(v) => setFilter({ ...app.filter, tools: v ? [v as Tool] : [] })} />
    </label>
    <label>
      {t('common.model')}
      <Select label={t('common.model')} value={app.filter.models?.[0] ?? ''} minWidth={180} searchable options={[{ value: '', label: t('common.all') }, ...models.map((m) => ({ value: m, label: m }))]} onchange={(v) => setFilter({ ...app.filter, models: v ? [v] : [] })} />
    </label>
    <label>
      {t('common.project')}
      <Select
        label={t('common.project')}
        value={String(app.filter.projects?.[0] ?? '')}
        minWidth={180}
        searchable
        options={[{ value: '', label: t('common.all') }, ...(projects ?? []).map((p) => ({ value: String(p.id), label: p.hidden || app.settings?.hide_project_names ? `${t('projects.hidden')} #${p.id}` : p.name }))]}
        onchange={(v) => setFilter({ ...app.filter, projects: v ? [Number(v)] : [] })}
      />
    </label>
    {#if app.accounts.length}
      <label>
        {t('accounts.filter')}
        <Select
          label={t('accounts.filter')}
          value={pickedAccount}
          minWidth={170}
          options={[{ value: '', label: t('common.all') }, ...app.accounts.map((a) => ({ value: accountKey(a.provider, a.id), label: providerAccount(a.provider, a.id) }))]}
          onchange={(v) => setFilter({ ...app.filter, accounts: v ? [v] : [] })}
        />
      </label>
    {/if}
    {#if activeFilters}
      <button class="btn ghost" onclick={() => setFilter({})}>{t('common.clearAll')}</button>
    {/if}
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 10px 12px;
    min-height: 34px;
    padding: 22px 28px 12px;
    flex-wrap: wrap;
  }
  .controls {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px 12px;
    margin-left: auto;
  }
  .filter-btn[aria-expanded='true'] {
    background: var(--surface-hover);
  }
  .periods {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 2px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
  }
  .pbtn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 28px;
    padding: 0 11px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--ink-2);
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    white-space: nowrap;
  }
  .pbtn:hover {
    color: var(--ink);
  }
  .pbtn.active {
    background: var(--surface);
    color: var(--ink);
    box-shadow: var(--shadow);
  }
  .more-wrap {
    position: relative;
  }
  .chev {
    display: inline-flex;
    transform: rotate(90deg);
    transition: transform var(--dur) var(--ease);
  }
  .chev.open {
    transform: rotate(-90deg);
  }
  .pmenu {
    position: absolute;
    right: 0;
    top: calc(100% + 6px);
    z-index: 20;
    min-width: 168px;
    padding: 4px;
    border-radius: 10px;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    box-shadow: var(--shadow-pop);
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .pmenu::before {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    top: -8px;
    height: 8px;
  }
  .pmenu button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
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
  .pmenu button:hover,
  .pmenu button:focus-visible {
    background: var(--surface-hover);
  }
  /* the ring sits inside the item, clear of its neighbours */
  .pmenu button:focus-visible {
    outline-offset: -2px;
  }
  .pmenu button.active {
    font-weight: 600;
    color: var(--accent-text);
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 10px 14px;
    padding: 0 28px 12px;
    flex-wrap: wrap;
    font-size: 13px;
    color: var(--ink-2);
  }
  .sub label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .chips {
    gap: 6px 8px;
  }
  /* shaped like the app's other controls: the kind in grey, then the value, then the remove mark */
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 280px;
    height: 28px;
    padding: 0 8px 0 10px;
    border-radius: 8px;
    border: 0.5px solid var(--hairline-strong);
    background: var(--surface);
    color: var(--ink);
    font: inherit;
    font-size: 12.5px;
    transition: background var(--dur) var(--ease);
  }
  .chip:hover {
    background: var(--surface-hover);
  }
  .chip .kind {
    color: var(--ink-3);
  }
  .chip .val {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .chip :global(svg) {
    flex: none;
    color: var(--ink-3);
    transition: color var(--dur) var(--ease);
  }
  .chip:hover :global(svg) {
    color: var(--ink);
  }
  .clear {
    height: 28px;
    margin-left: 4px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink-3);
    font: inherit;
    font-size: 12.5px;
    transition: color var(--dur) var(--ease);
  }
  .clear:hover {
    color: var(--ink);
  }
  .err {
    color: var(--bad-ink);
  }
  @container main (max-width: 1040px) {
    .bar {
      padding: 18px 20px 10px;
    }
    .sub {
      padding: 0 20px 12px;
    }
  }
</style>
