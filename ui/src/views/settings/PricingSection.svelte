<script lang="ts" module>
  import type { PricingFile, PricingInfo } from '../../lib/api'

  // the draft and a running save outlive the tab: another settings tab and back keeps the edits and the lock
  const draft = $state({
    pricing: null as PricingFile | null,
    /** The file as it was loaded, so an edit undone by hand leaves nothing to save. */
    loaded: '',
    origin: 'bundled',
    base: [] as PricingInfo['base'],
    status: null as PricingInfo['status'] | null,
    canUpdate: false,
    saving: false,
    checking: false,
    /** Cells whose text is not a price, by `model:rate`: the text stays, across tabs too, so it can be fixed. */
    bad: {} as Record<string, string>,
    /** "Delete all data" since the draft was read: then it is read again. */
    restarts: -1,
  })
  // the same file whatever order its matches were added in
  const canon = (p: PricingFile) => JSON.stringify({ ...p, user_aliases: Object.fromEntries(Object.entries(p.user_aliases ?? {}).sort(([a], [b]) => (a < b ? -1 : 1))) })
</script>

<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte'
  import { ask } from '@tauri-apps/plugin-dialog'
  import { app, refresh, restartCount, saveSettings } from '../../lib/store.svelte'
  import { api, type ModelPrice } from '../../lib/api'
  import { fmtDate, fmtDuration, fmtInput, fmtInt, searchKey, t } from '../../lib/i18n.svelte'
  import { formatError } from '../../lib/errorFormat'
  import { editedModels, modelKeys, ownPrice, priceRate } from '../../lib/pricing'
  import Select from '../../components/Select.svelte'
  import Segmented from '../../components/Segmented.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import Icon from '../../components/Icon.svelte'
  import Explain from '../../components/Explain.svelte'
  import ErrorDetails from '../../components/ErrorDetails.svelte'

  let { guard }: { guard: (fn: () => Promise<void>) => Promise<string> } = $props()

  const s = $derived(app.settings!)
  const SOURCE_NAMES: Record<string, string> = { anthropic: 'Anthropic', openai: 'OpenAI', google: 'Google', vertex_ai: 'Vertex AI', deepseek: 'DeepSeek', moonshotai: 'Moonshot AI', zai: 'Z.ai', alibaba: 'Alibaba Cloud', xai: 'xAI', mistral: 'Mistral', minimax: 'MiniMax' }
  const RATE_KEYS = ['input', 'output', 'cache_read', 'cache_write_5m', 'cache_write_1h'] as const

  const pricing = $derived(draft.pricing)
  const pricingOrigin = $derived(draft.origin)
  const priceBase = $derived(draft.base)
  const priceStatus = $derived(draft.status)
  const canUpdatePrices = $derived(draft.canUpdate)
  const checkingPrices = $derived(draft.checking)
  /** The cell being typed in when its text is not its price yet, so Save works before the cell is left. */
  let typed = $state<string | null>(null)
  /**
   * The cell being typed in and its text, kept outside the reactive state: a component that is
   * going reads its own state as it was when it was set up, so leaving the tab could not see them.
   */
  let typedKey: string | null = null
  let typedText = ''
  const bad = $derived(draft.bad)
  /** A rate cell's text that is not a price; only the cache rates may be left empty. */
  const notPrice = (key: string, raw: string) => priceRate(raw) === null && (raw.trim() !== '' || /:(input|output)$/.test(key))
  // a cell typed back to a price counts at once, so Save works before the cell is left
  const badKeys = $derived(Object.keys(bad).filter((k) => notPrice(k, bad[k])))
  const hasBad = $derived(badKeys.length > 0)
  const pricingDirty = $derived(!!pricing && canon(pricing) !== draft.loaded)
  let priceCheck = $state('')
  let checkError = $state('')
  let loadFailed = $state('')
  let models: string[] = $state([])
  let cataloged: ModelPrice[] = $state([])
  let aliasFrom = $state('')
  let aliasTo = $state('')
  let allPrices = $state(false)
  let own = $state({ model: '', input: '', output: '', cache_read: '', cache_write_5m: '' })
  let ownError = $state('')
  let query = $state('')
  /** The missing-price row opened to type a price in or to pick a model whose price it takes. */
  let open = $state<{ id: string; mode: 'price' | 'alias' } | null>(null)

  /** `keepDraft`: a read that comes back after the user edited the list only updates the status. */
  async function loadPricing(keepDraft = false) {
    const p = await api.pricing()
    if (keepDraft && draft.restarts === restartCount() && (pricingDirty || typed !== null || Object.keys(bad).length > 0)) {
      draft.status = p.status
      return
    }
    draft.restarts = restartCount()
    draft.bad = {}
    draft.pricing = p.file
    draft.loaded = canon(p.file)
    draft.origin = p.origin
    draft.base = p.base
    draft.status = p.status
    draft.canUpdate = p.can_update
  }
  onMount(async () => {
    try {
      // edits left on another tab are still here; only the status is read again
      await loadPricing(true)
      models = await api.models()
    } catch (e) {
      loadFailed = String(e)
      return
    }
    cataloged = await api.catalogPrices(models).catch(() => [])
  })

  // matched the way the price book matches: lowercased, a date suffix dropped
  const keysOf = (p: ModelPrice) => [p.id, ...(p.aliases ?? [])].map((x) => x.toLowerCase())
  const listedAs = (m: string) => {
    const k = modelKeys(m)
    return pricing?.models.find((p) => keysOf(p).some((x) => k.includes(x)))
  }
  const aliasOf = (m: string) => {
    const k = modelKeys(m)
    return Object.entries(pricing?.user_aliases ?? {}).find(([a]) => k.includes(a.toLowerCase()))
  }
  const unpriced = $derived(pricing ? models.filter((m) => !listedAs(m) && !aliasOf(m)) : [])
  const used = (p: ModelPrice) => models.some((m) => listedAs(m) === p || aliasOf(m)?.[1].toLowerCase() === p.id.toLowerCase())
  const usedPrices = $derived.by(() => pricing?.models.filter(used) ?? [])
  const shownPrices = $derived.by(() => (allPrices || !usedPrices.length ? (pricing?.models ?? []) : usedPrices))
  const baseOf = (m: ModelPrice) => priceBase.find((b) => b.id.toLowerCase() === m.id.toLowerCase())
  const changed = (m: ModelPrice) => {
    const b = baseOf(m)
    return !!b && RATE_KEYS.some((k) => (m[k] ?? null) !== (b[k] ?? null))
  }
  // a search looks through the whole list, not only the models used
  const listed = $derived.by(() => {
    const q = searchKey(query.trim())
    return q ? (pricing?.models ?? []).filter((m) => [m.id, ...(m.aliases ?? [])].some((x) => searchKey(x).includes(q))) : shownPrices
  })
  const cellChanged = (m: ModelPrice, k: (typeof RATE_KEYS)[number]) => {
    const b = baseOf(m)
    return !!b && (m[k] ?? null) !== (b[k] ?? null)
  }
  const catalogFor = (id: string) => {
    const k = modelKeys(id)
    return cataloged.find((c) => k.includes(c.id.toLowerCase()))
  }
  /**
   * Models the list does not price: those the OpenCode catalog prices (counted, but unchecked), then those with no
   * price at all. Once each: dated versions of one model share a row under its undated name, which prices them all.
   */
  const offList = $derived.by(() => {
    if (!pricing) return []
    const rows: { id: string; catalog: ModelPrice | undefined }[] = []
    const seen = new Map<string, { id: string; catalog: ModelPrice | undefined }>()
    const add = (id: string, catalog: ModelPrice | undefined) => {
      const key = catalog ? catalog.id.toLowerCase() : modelKeys(id).at(-1)!
      const row = seen.get(key)
      if (row) {
        if (!catalog && row.id.toLowerCase() !== id.toLowerCase()) row.id = key
        return
      }
      const next = { id, catalog }
      seen.set(key, next)
      rows.push(next)
    }
    for (const id of unpriced) add(id, catalogFor(id))
    for (const c of cataloged) if (!listedAs(c.id) && !aliasOf(c.id)) add(c.id, c)
    return rows.sort((a, b) => Number(!a.catalog) - Number(!b.catalog))
  })
  const noPrice = $derived(offList.filter((r) => !r.catalog).length)
  let listHead: HTMLHeadingElement | undefined = $state()
  let offHead: HTMLHeadingElement | undefined = $state()
  // an action that takes its own button away leaves the focus on the heading of where the result went
  const focusOn = (el: HTMLElement | undefined) => tick().then(() => el?.focus())
  function openRow(id: string, mode: 'price' | 'alias') {
    if (open?.id === id && open.mode === mode) {
      open = null
      return
    }
    open = { id, mode }
    own = { model: id, input: '', output: '', cache_read: '', cache_write_5m: '' }
    ownError = ''
    aliasFrom = id
    aliasTo = ''
  }
  function useCatalog(c: ModelPrice) {
    if (!pricing) return
    pricing.models = [...pricing.models, { ...c, notes: null, verified_at: null }]
    open = null
    focusOn(listHead)
  }
  const priceLabel = $derived({
    input: t('metric.input'),
    output: t('metric.output'),
    cache_read: t('metric.cacheRead'),
    cache_write_5m: t('cache.write5m'),
    cache_write_1h: t('cache.write1h'),
  })
  const num = priceRate

  const forget = (id: string) => {
    for (const k of RATE_KEYS) delete draft.bad[`${id}:${k}`]
  }
  function revert(m: ModelPrice) {
    const b = baseOf(m)
    if (!b) return
    for (const k of RATE_KEYS) m[k] = b[k] as number
    forget(m.id)
    focusOn(listHead)
  }
  function removeOwn(id: string) {
    if (!pricing) return
    forget(id)
    pricing.models = pricing.models.filter((m) => m.id !== id)
    // a match to the removed price would point nowhere, which the save refuses; its model goes back to the missing ones
    const aliases = Object.entries(pricing.user_aliases ?? {}).filter(([, to]) => to.toLowerCase() !== id.toLowerCase())
    if (aliases.length !== Object.keys(pricing.user_aliases ?? {}).length) pricing.user_aliases = Object.fromEntries(aliases)
    focusOn(listHead)
  }
  function addOwn() {
    if (!pricing || !own.model) return
    const price = ownPrice(own)
    if ('error' in price) {
      ownError = t(price.error === 'need' ? 'settings.pricing.ownNeed' : price.error === 'range' ? 'settings.pricing.ownRange' : 'settings.pricing.ownCache')
      return
    }
    pricing.models = [...pricing.models, price]
    own = { model: '', input: '', output: '', cache_read: '', cache_write_5m: '' }
    ownError = ''
    open = null
    focusOn(listHead)
  }
  function addAlias() {
    if (!pricing || !aliasFrom || !aliasTo) return
    pricing.user_aliases = { ...(pricing.user_aliases ?? {}), [aliasFrom]: aliasTo }
    aliasFrom = ''
    open = null
    focusOn(offHead)
  }
  function removeAlias(k: string) {
    if (!pricing) return
    const next = { ...pricing.user_aliases }
    delete next[k]
    pricing.user_aliases = next
    focusOn(offHead)
  }
  /** A cell's typed text: a price goes into the list, anything else stays in the cell, marked, until it is fixed. */
  /** Text typed into a cell that never got its change event (a click that took no focus, a tab left at once) goes into the list as if it had. */
  function settle() {
    const into = (key: string, raw: string) => {
      const at = key.lastIndexOf(':')
      const m = draft.pricing?.models.find((x) => x.id === key.slice(0, at))
      if (m) commit(m, key.slice(at + 1) as (typeof RATE_KEYS)[number], raw)
    }
    if (typedKey !== null) into(typedKey, typedText)
    for (const key of Object.keys(draft.bad)) if (!notPrice(key, draft.bad[key])) into(key, draft.bad[key])
  }
  // leaving the tab keeps what was typed, as leaving the cell would
  onDestroy(settle)
  function commit(m: ModelPrice, k: (typeof RATE_KEYS)[number], raw: string) {
    typed = typedKey = null
    const v = num(raw)
    if (v === null && (raw.trim() !== '' || k === 'input' || k === 'output')) {
      draft.bad[`${m.id}:${k}`] = raw
      return
    }
    delete draft.bad[`${m.id}:${k}`]
    m[k] = v as number
  }
  const cellError = (key: string) => {
    const at = key.lastIndexOf(':')
    return t('settings.pricing.cellInvalid', { model: key.slice(0, at), field: priceLabel[key.slice(at + 1) as (typeof RATE_KEYS)[number]] })
  }
  const firstBad = $derived(hasBad ? cellError(badKeys[0]) : '')

  /** What the last save or reset did, by its buttons, since the page top may be out of view. */
  let result = $state<{ text: string; error: boolean; detail?: string | null } | null>(null)
  let resultTimer: ReturnType<typeof setTimeout> | undefined
  $effect(() => () => clearTimeout(resultTimer))
  function show(text: string, error: boolean, detail: string | null = null) {
    clearTimeout(resultTimer)
    result = { text, error, detail }
    if (!error) resultTimer = setTimeout(() => (result = null), 4000)
  }
  /** While a save or a reset runs the list takes no edits, so the file read back after it cannot drop one. */
  const saving = $derived(draft.saving)
  async function savePricing() {
    // the cell still being typed in goes into the list first: a click does not always take its focus
    const cell = document.activeElement
    if (cell instanceof HTMLInputElement && cell.classList.contains('cell')) cell.blur()
    settle()
    // a cell left with text that is not a price is fixed first; its line says so
    if (!pricing || draft.saving || hasBad) return
    draft.saving = true
    let rawErr: unknown = null
    const failed = await guard(async () => {
      try {
        const file = $state.snapshot(pricing) as PricingFile
        await api.savePricing({ ...file, models: editedModels(file.models, $state.snapshot(priceBase)) })
        await loadPricing()
        await refresh()
      } catch (e) {
        rawErr = e
        throw e
      }
    })
    draft.saving = false
    show(failed || t('settings.data.done'), !!failed, rawErr ? formatError(rawErr).detail : null)
  }
  // own prices, changed prices and matches all go, so it asks first; the lock is on before the question, so a second click asks nothing
  async function resetPricing() {
    if (draft.saving) return
    draft.saving = true
    let asked = false
    let rawErr: unknown = null
    const failed = await guard(async () => {
      try {
        if (!(await ask(t('settings.pricing.resetConfirm'), { title: t('settings.pricing.reset'), kind: 'warning' }))) return
        asked = true
        await api.resetPricing()
        await loadPricing()
        await refresh()
      } catch (e) {
        rawErr = e
        throw e
      }
    })
    draft.saving = false
    if (asked || failed) show(failed || t('settings.data.done'), !!failed, rawErr ? formatError(rawErr).detail : null)
  }
  async function checkPrices() {
    draft.checking = true
    priceCheck = ''
    checkError = ''
    try {
      const changedList = await api.checkPrices()
      priceCheck = t(changedList ? 'settings.pricing.checkUpdated' : 'settings.pricing.checkUpToDate')
      if (changedList) await refresh()
    } catch (e) {
      // the status line gives the reason the check kept; this one stands in when it kept none
      checkError = String(e)
    } finally {
      draft.checking = false
      await loadPricing(true).catch(() => {})
    }
  }
  const checkFailed = $derived(priceStatus?.last_error || checkError)
  const checkErr = $derived(checkFailed ? formatError(checkFailed) : null)
  const loadErr = $derived(loadFailed ? formatError(loadFailed) : null)
  /** The row to type a price in: Enter adds it, Escape closes it. */
  function ownKey(e: KeyboardEvent) {
    if (e.isComposing) return
    if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT') {
      e.preventDefault()
      addOwn()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      open = null
      focusOn(offHead)
    }
  }
  const dirty = $derived(pricingDirty || typed !== null)
</script>

{#if loadErr}
  <div class="banner failed error" role="alert">
    <Icon name="warning" size={16} />
    <div class="banner-body">
      <span>{t('common.error', { e: loadErr.summary })}</span>
      {#if loadErr.detail}<ErrorDetails detail={loadErr.detail} />{/if}
    </div>
  </div>
{:else if pricing}
  <section class="card group" id="settings-pricing" aria-busy={saving}>
    <div class="head">
      <h2>{t('settings.pricing')}</h2>
      <span class="spacer"></span>
      <span class="unit">{t('settings.pricing.unit')}</span>
      {#if Object.keys(pricing.sources ?? {}).length}
        <!-- the providers' price pages, one click away instead of a row of their own -->
        <Explain wide link={t('settings.pricing.sources')}>
          <span class="src-title">{t('settings.pricing.sourcesTitle')}</span>
          <span class="src-grid">
            {#each Object.entries(pricing.sources ?? {}) as [prov, url] (prov)}
              <button type="button" class="src" onclick={() => Promise.resolve(api.openUrl(url)).catch(() => {})}>{SOURCE_NAMES[prov] ?? prov}<Icon name="external" size={11} /></button>
            {/each}
          </span>
        </Explain>
      {/if}
    </div>
    <p class="lead">{t('settings.pricing.lead')}</p>

    {#if canUpdatePrices}
      <div class="sync">
        <div class="sync-copy">
          <span class="with-help"><span class="sync-title">{t('settings.pricing.follow')}</span><Explain wide text={t('settings.pricing.follow.help')} /></span>
          <div class="sync-meta" aria-live="polite">
            {t('settings.pricing.listDate', { d: fmtDate(pricing.updated_at) })}
            <span class:ok={!!priceCheck} class:bad={!!checkErr && !priceCheck}>
              {#if priceCheck}{priceCheck}{:else if checkErr}{t('settings.pricing.checkFailed', { e: checkErr.summary })}{:else if priceStatus?.last_check_ms}{t('settings.pricing.lastCheck', { t: fmtDuration(Date.now() - priceStatus.last_check_ms) })}{:else}{t('settings.pricing.notChecked')}{/if}
            </span>
          </div>
          {#if checkErr?.detail && !priceCheck}
            <ErrorDetails detail={checkErr.detail} />
          {/if}
        </div>
        <span class="sync-acts">
          <button type="button" class="txt" onclick={checkPrices} disabled={checkingPrices}>{checkingPrices ? t('settings.pricing.checking') : t('settings.pricing.checkNow')}</button>
          <Toggle checked={s.price_updates} label={t('settings.pricing.follow')} onchange={(v) => guard(() => saveSettings({ price_updates: v }))} />
        </span>
      </div>
    {:else}
      <p class="lead">{t('settings.pricing.listDate', { d: fmtDate(pricing.updated_at) })}</p>
    {/if}

    <div class="part-head">
      <h3 bind:this={listHead} tabindex="-1">{t('settings.pricing.list')}</h3>
      <span class="spacer"></span>
      {#if usedPrices.length && usedPrices.length < pricing.models.length}
        <Segmented
          label={t('settings.pricing.list')}
          value={allPrices ? 'all' : 'used'}
          options={[
            { value: 'used', label: t('settings.pricing.usedN', { n: usedPrices.length }) },
            { value: 'all', label: t('settings.pricing.allN', { n: pricing.models.length }) },
          ]}
          onchange={(v) => (allPrices = v === 'all')}
        />
      {/if}
      <input class="field search" type="search" placeholder={t('settings.pricing.search')} aria-label={t('settings.pricing.search')} bind:value={query} />
    </div>
    <div class="box table-wrap" inert={saving}>
      <table class="prices">
        <thead>
          <!-- the three cache prices sit under one heading, so each column's own heading fits on one line -->
          <tr>
            <th scope="col" rowspan="2">{t('common.model')}</th>
            <th scope="col" rowspan="2" class="num">{t('metric.input')}</th>
            <th scope="col" rowspan="2" class="num">{t('metric.output')}</th>
            <th scope="colgroup" colspan="3" class="group">{t('settings.pricing.cache')}</th>
          </tr>
          <tr>
            <th scope="col" class="num" title={t('metric.cacheRead')}>{t('settings.pricing.cacheRead')}</th>
            <th scope="col" class="num" title={t('cache.write5m')}>{t('settings.pricing.write5m')}</th>
            <th scope="col" class="num" title={t('cache.write1h')}>{t('settings.pricing.write1h')}</th>
          </tr>
        </thead>
        <tbody>
          {#each listed as m, i (m.id)}
            {@const base = baseOf(m)}
            <tr>
              <td class="name" title={m.notes ?? ''}>
                <span class="model">
                  <code>{m.id}</code>
                  {#if m.long_context}<span class="tag">{t('settings.pricing.longContext', { n: fmtInt(m.long_context.threshold / 1000) })}</span>{/if}
                  {#if !base}
                    <span class="own">
                      <span class="tag">{t('settings.pricing.mine')}</span>
                      <button type="button" class="txt" aria-label="{t('common.remove')}: {m.id}" onclick={() => removeOwn(m.id)}>{t('common.remove')}</button>
                    </span>
                  {:else if changed(m)}
                    <span class="own">
                      <span class="tag edited">{t('settings.pricing.changed')}</span>
                      <button type="button" class="txt" aria-label="{t('settings.pricing.undo')}: {m.id}" title={t('settings.pricing.revert')} onclick={() => revert(m)}>{t('settings.pricing.undo')}</button>
                    </span>
                  {/if}
                </span>
              </td>
              {#each RATE_KEYS as k (k)}
                {@const key = `${m.id}:${k}`}
                <td class="num">
                  <input
                    class="cell"
                    class:edited={cellChanged(m, k)}
                    inputmode="decimal"
                    aria-label="{m.id}: {priceLabel[k]}"
                    aria-invalid={badKeys.includes(key) || undefined}
                    aria-describedby={badKeys.includes(key) ? `price-cell-error-${i}-${k}` : undefined}
                    value={bad[key] ?? fmtInput(m[k])}
                    oninput={(e) => {
                      const raw = e.currentTarget.value
                      // a marked cell keeps its text in the draft, so fixing it is seen before the cell is left
                      if (key in bad) draft.bad[key] = raw
                      typed = key in bad || raw !== fmtInput(m[k]) ? key : null
                      ;[typedKey, typedText] = [typed, raw]
                    }}
                    onchange={(e) => commit(m, k, e.currentTarget.value)}
                  />
                  {#if badKeys.includes(key)}<span class="sr-only" id="price-cell-error-{i}-{k}">{cellError(key)}</span>{/if}
                </td>
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
      {#if !listed.length}<p class="empty">{t('settings.pricing.noMatch')}</p>{/if}
    </div>
    <p class="note">{t('settings.pricing.editHint')}</p>

    {#if offList.length || Object.keys(pricing.user_aliases ?? {}).length}
      <div class="part-head">
        <h3 bind:this={offHead} tabindex="-1">{t('settings.pricing.offList')}</h3>
        {#if noPrice}<span class="count bad">{t('settings.pricing.noPriceN', { n: fmtInt(noPrice) })}</span>{/if}
      </div>
      <div class="box" inert={saving}>
        {#each offList as { id, catalog } (id)}
          {@const here = open?.id === id}
          <div class="miss" class:open={here}>
            <div class="miss-top">
              <div class="miss-copy">
                <code>{id}</code>
                {#if catalog}
                  <span class="miss-note">{catalog.cache_read == null ? t('settings.pricing.fromCatalog', { i: fmtInput(catalog.input), o: fmtInput(catalog.output) }) : t('settings.pricing.fromCatalogCache', { i: fmtInput(catalog.input), o: fmtInput(catalog.output), r: fmtInput(catalog.cache_read) })}</span>
                {:else}
                  <span class="miss-note bad">{t('settings.pricing.noPrice')}</span>
                {/if}
              </div>
              <span class="miss-acts">
                {#if catalog}
                  <button type="button" class="btn small" aria-label="{t('settings.pricing.addToList')}: {id}" onclick={() => useCatalog(catalog)}>{t('settings.pricing.addToList')}</button>
                {:else}
                  <button type="button" class="txt" aria-label="{t('settings.pricing.enter')}: {id}" aria-expanded={here && open?.mode === 'price'} onclick={() => openRow(id, 'price')}>{t('settings.pricing.enter')}</button>
                  <button type="button" class="txt" aria-label="{t('settings.pricing.useOther')}: {id}" aria-expanded={here && open?.mode === 'alias'} onclick={() => openRow(id, 'alias')}>{t('settings.pricing.useOther')}</button>
                {/if}
              </span>
            </div>
            {#if here && open?.mode === 'price'}
              <div class="own" role="presentation" onkeydown={ownKey}>
                {#each [['input', t('metric.input')], ['output', t('metric.output')], ['cache_read', t('settings.pricing.fieldRead')], ['cache_write_5m', t('settings.pricing.fieldWrite')]] as const as [k, label] (k)}
                  <label class="own-field">
                    <span>{label}</span>
                    <input class="field" inputmode="decimal" aria-invalid={!!ownError} placeholder={k === 'input' || k === 'output' ? '$' : t('settings.pricing.sameAsInput')} bind:value={own[k]} oninput={() => (ownError = '')} />
                  </label>
                {/each}
                <div class="own-acts">
                  <button type="button" class="btn" onclick={() => ((open = null), focusOn(offHead))}>{t('common.cancel')}</button>
                  <button type="button" class="btn primary" onclick={addOwn}>{t('settings.pricing.ownAdd')}</button>
                </div>
              </div>
              <p class="note" class:bad={!!ownError} role={ownError ? 'alert' : undefined}>{ownError || t('settings.pricing.ownHint')}</p>
            {:else if here}
              <!-- Escape closes it as the price row does, unless an open list took the key first -->
              <div class="pick" role="presentation" onkeydown={(e) => e.key === 'Escape' && !e.defaultPrevented && ((open = null), focusOn(offHead))}>
                <span>{t('settings.pricing.aliasAs')}</span>
                <Select label={t('settings.pricing.aliasTo')} bind:value={aliasTo} minWidth={200} searchable placeholder="—" options={pricing.models.map((x) => ({ value: x.id, label: x.id }))} />
                <span class="spacer"></span>
                <button type="button" class="btn" onclick={() => ((open = null), focusOn(offHead))}>{t('common.cancel')}</button>
                <button type="button" class="btn primary" onclick={addAlias} disabled={!aliasTo}>{t('settings.pricing.aliasDo')}</button>
              </div>
            {/if}
          </div>
        {/each}
        {#each Object.entries(pricing.user_aliases ?? {}) as [from, to] (from)}
          <div class="miss">
            <div class="miss-top">
              <div class="miss-copy">
                <code>{from}</code>
                <span class="miss-note">{t('settings.pricing.aliasedTo', { to })}</span>
              </div>
              <button type="button" class="txt" aria-label="{t('settings.pricing.aliasRemove')}: {from}" onclick={() => removeAlias(from)}>{t('settings.pricing.aliasRemove')}</button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
    {#if s.dismissed_unpriced?.length}
      <p class="note dismissed">
        <span>{t('settings.pricing.dismissed', { models: s.dismissed_unpriced.join(', ') })}</span>
        <button type="button" class="txt" onclick={() => guard(() => saveSettings({ dismissed_unpriced: [] }))}>{t('settings.pricing.dismissedShow')}</button>
      </p>
    {/if}

    <!-- with edits to save the bar stays in view at the window's bottom, so Save and a cell's error are never out of sight -->
    <div class="bar" class:float={dirty || hasBad}>
      {#if hasBad}<span class="bar-note bad" id="price-cell-error" role="alert">{firstBad}</span>
      {:else if result}
        <div class="bar-note" class:bad={result.error} role={result.error ? undefined : 'status'}>
          <span>{result.text}</span>
          {#if result.detail}<ErrorDetails detail={result.detail} />{/if}
        </div>
      {:else if dirty}<span class="bar-note">{t('settings.pricing.unsaved')}</span>{/if}
      <span class="spacer"></span>
      <button type="button" class="txt" onclick={resetPricing} disabled={saving || (pricingOrigin !== 'user' && !dirty && !hasBad)}>{t('settings.pricing.reset')}</button>
      <button type="button" class="btn primary" onclick={savePricing} disabled={saving || hasBad || !dirty}>{t('settings.pricing.save')}</button>
    </div>
  </section>
{:else}
  <p class="muted small">{t('common.loading')}</p>
{/if}

<style>
  .spacer {
    flex: 1;
  }
  #settings-pricing {
    padding-bottom: 0;
    overflow: hidden;
    /* clips the corners like hidden, but lets the bar stick to the page's scroll */
    overflow: clip;
  }
  .head {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px 14px;
  }
  #settings-pricing .head h2 {
    margin: 0;
  }
  .unit {
    font-size: 12px;
    color: var(--ink-3);
  }
  .lead {
    margin: 6px 0 0;
    max-width: 640px;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-3);
  }
  .sync {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px 16px;
    margin-top: 14px;
    padding: 14px 0;
    border-top: 0.5px solid var(--hairline);
  }
  .sync-copy {
    flex: 1 1 300px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .sync-acts {
    display: flex;
    align-items: center;
    gap: 16px;
    margin-left: auto;
  }
  .sync-title {
    font-size: 13px;
  }
  .sync-meta {
    font-size: 12px;
    color: var(--ink-3);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .banner-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    overflow-wrap: anywhere;
  }
  .sync-meta .ok {
    color: var(--good-ink);
  }
  .sync-meta .bad {
    color: var(--bad-ink);
  }
  .txt,
  .src {
    padding: 2px 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    white-space: nowrap;
    text-decoration: underline;
    text-decoration-color: transparent;
    text-underline-offset: 3px;
    transition:
      color var(--dur) var(--ease),
      text-decoration-color var(--dur) var(--ease);
  }
  .txt,
  .src {
    font-weight: 520;
    color: var(--ink-2);
  }
  .txt:hover:not(:disabled),
  .src:hover {
    color: var(--ink);
    text-decoration-color: var(--hairline-strong);
  }
  .txt:disabled {
    opacity: 0.45;
  }
  .part-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 12px;
    padding: 14px 0 10px;
    border-top: 0.5px solid var(--hairline);
  }
  .part-head h3 {
    margin: 0;
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
  }
  .note + .part-head {
    margin-top: 8px;
    border-top: 0;
  }
  .count {
    font-size: 12px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }
  .count.bad,
  .miss-note.bad {
    color: var(--warn-ink);
  }
  .part-head h3:focus {
    outline: none;
  }
  .part-head h3:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    border-radius: 4px;
  }
  .search {
    width: 170px;
    height: 30px;
  }
  .box {
    border-radius: 12px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    overflow: hidden;
  }
  .table-wrap {
    overflow-x: auto;
  }
  .prices {
    width: 100%;
    min-width: 600px;
    border-collapse: collapse;
    font-size: 12.5px;
  }
  .prices th,
  .prices td {
    padding: 4px 6px;
    border-bottom: 0.5px solid var(--hairline);
    text-align: left;
    white-space: nowrap;
  }
  .prices thead tr:first-child > th:first-child,
  .prices tbody > tr > :first-child {
    padding-left: 14px;
  }
  /* a set share, so the columns stay put when a row's Undo or Remove appears beside its name */
  .prices thead tr:first-child > th:first-child {
    width: 30%;
  }
  .prices thead tr:first-child > th:last-child,
  .prices tbody > tr > :last-child {
    padding-right: 14px;
  }
  .prices tbody tr:last-child > * {
    border-bottom: 0;
  }
  .prices thead th {
    padding-top: 8px;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--ink-3);
    line-height: 1.25;
    vertical-align: bottom;
  }
  /* the figures sit inside inputs, so the headings step in by the input's own padding to line up with them */
  .prices thead th.num {
    padding-right: 12px;
  }
  .prices thead tr:last-child > th.num:last-child {
    padding-right: 20px;
  }
  .prices thead th.group {
    text-align: center;
    padding-bottom: 4px;
  }
  /* a long id breaks at its hyphens and its notes go below it, so the table fits beside the section list */
  .prices tbody .name {
    font-weight: 450;
    white-space: normal;
  }
  .num {
    text-align: right !important;
  }
  .model {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 8px;
  }
  code {
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 12px;
  }
  .tag {
    font-size: 11.5px;
    color: var(--ink-3);
    white-space: nowrap;
  }
  .tag.edited {
    color: var(--accent-text);
  }
  /* a row's state and its Undo or Remove wrap below the name together */
  .model .own {
    display: inline-flex;
    align-items: baseline;
    gap: 8px;
    white-space: nowrap;
  }
  .cell {
    width: 62px;
    text-align: right;
    border: 0.5px solid transparent;
    background: transparent;
    border-radius: 6px;
    padding: 4px 5px;
    color: var(--ink);
    font: inherit;
    font-variant-numeric: tabular-nums;
  }
  /* narrower than the smallest window, as in a side panel: tighter cells and headings over two lines, so every price stays editable */
  @container main (max-width: 720px) {
    .prices {
      min-width: 0;
    }
    .prices th,
    .prices td {
      padding-left: 3px;
      padding-right: 3px;
    }
    .prices thead tr:first-child > th:first-child,
    .prices tbody > tr > :first-child {
      padding-left: 14px;
    }
    .prices thead tr:first-child > th:last-child,
    .prices tbody > tr > :last-child {
      padding-right: 14px;
    }
    .prices thead th {
      white-space: normal;
    }
    .prices thead th.num {
      padding-right: 8px;
    }
    .prices thead tr:last-child > th.num:last-child {
      padding-right: 19px;
    }
    .cell {
      width: 52px;
      padding: 4px;
    }
  }
  .cell:hover,
  .cell:focus {
    border-color: var(--control-edge);
    background: var(--surface);
  }
  .cell.edited {
    color: var(--accent-text);
    font-weight: 650;
  }
  .cell[aria-invalid='true'] {
    border-color: var(--bad-ink);
    color: var(--bad-ink);
  }
  .empty {
    margin: 0;
    padding: 16px 14px;
    font-size: 12.5px;
    color: var(--ink-3);
  }
  .note {
    margin: 8px 2px 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--ink-3);
  }
  .note.bad {
    color: var(--bad-ink);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .dismissed {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 10px;
  }
  .dismissed .txt {
    font-size: 12px;
  }
  .miss {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
  }
  .miss + .miss {
    border-top: 0.5px solid var(--hairline);
  }
  .miss.open {
    background: var(--surface);
  }
  .miss-top {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 16px;
  }
  .miss-copy {
    flex: 1 1 280px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  /* the actions move under the name together, never one by one; beside it the name's width keeps them at the right,
     under it they start where the name starts */
  .miss-acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 16px;
  }
  .miss-note {
    font-size: 12px;
    color: var(--ink-3);
  }
  .miss .own {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: flex-end;
  }
  .own-field {
    flex: 1 1 118px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .own-field span {
    font-size: 11.5px;
    color: var(--ink-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .own-field .field {
    width: 100%;
    min-width: 0;
  }
  .own-acts,
  .pick {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 10px;
  }
  .pick > span:first-child {
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .own-acts {
    margin-left: auto;
  }
  .src-title {
    display: block;
    margin-bottom: 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
  }
  .src-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 2px 18px;
  }
  .src {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 0;
    font-size: 12.5px;
    text-align: left;
  }
  .src :global(svg) {
    flex: none;
    color: var(--ink-3);
  }
  .bar {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: 10px 14px;
    margin: 22px -20px 0;
    padding: 12px 20px;
    border-top: 0.5px solid var(--hairline);
    background: var(--surface-2);
  }
  .bar.float {
    position: sticky;
    /* flush with the window's bottom: the page's own room below would leave rows showing under it */
    bottom: calc(-1 * var(--page-end, 0px));
    z-index: 2;
  }
  .bar-note {
    margin-right: auto;
    font-size: 12.5px;
    color: var(--ink-2);
    min-width: 0;
    overflow-wrap: anywhere;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .bar-note.bad {
    color: var(--bad-ink);
  }
</style>
