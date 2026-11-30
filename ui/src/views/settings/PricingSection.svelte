<script lang="ts">
  import { onMount } from 'svelte'
  import { app, refresh, saveSettings } from '../../lib/store.svelte'
  import { api, type ModelPrice, type PricingFile, type PricingInfo } from '../../lib/api'
  import { fmtDate, fmtDuration, fmtInput, fmtInt, parseNumber, t } from '../../lib/i18n.svelte'
  import { editedModels, ownPrice } from '../../lib/pricing'
  import Select from '../../components/Select.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import Icon from '../../components/Icon.svelte'
  import Explain from '../../components/Explain.svelte'

  let { flash, guard }: { flash: (msg: string) => void; guard: (fn: () => Promise<void>) => Promise<void> } = $props()

  const s = $derived(app.settings!)
  const SOURCE_NAMES: Record<string, string> = { anthropic: 'Anthropic', openai: 'OpenAI', google: 'Google', vertex_ai: 'Vertex AI', deepseek: 'DeepSeek', moonshotai: 'Moonshot AI', zai: 'Z.ai', alibaba: 'Alibaba Cloud', xai: 'xAI', mistral: 'Mistral', minimax: 'MiniMax' }
  const RATE_KEYS = ['input', 'output', 'cache_read', 'cache_write_5m', 'cache_write_1h'] as const

  let pricing: PricingFile | null = $state(null)
  let pricingOrigin = $state('bundled')
  let pricingDirty = $state(false)
  let priceBase: PricingInfo['base'] = $state([])
  let priceStatus: PricingInfo['status'] | null = $state(null)
  let canUpdatePrices = $state(false)
  let checkingPrices = $state(false)
  let priceCheck = $state('')
  let loadFailed = $state('')
  let models: string[] = $state([])
  let cataloged: ModelPrice[] = $state([])
  let aliasFrom = $state('')
  let aliasTo = $state('')
  let allPrices = $state(false)
  let own = $state({ model: '', input: '', output: '', cache_read: '', cache_write_5m: '' })
  let ownError = $state('')

  async function loadPricing() {
    const p = await api.pricing()
    pricing = p.file
    pricingOrigin = p.origin
    priceBase = p.base
    priceStatus = p.status
    canUpdatePrices = p.can_update
    pricingDirty = false
  }
  onMount(async () => {
    try {
      await loadPricing()
      models = await api.models()
    } catch (e) {
      loadFailed = String(e)
      return
    }
    cataloged = await api.catalogPrices(models).catch(() => [])
  })

  const unpriced = $derived(models.filter((m) => pricing && !pricing.models.some((x) => x.id === m || x.aliases?.includes(m)) && !(m in (pricing.user_aliases ?? {}))))
  const used = (p: ModelPrice) => models.some((m) => m === p.id || p.aliases?.includes(m) || pricing?.user_aliases?.[m] === p.id)
  const usedPrices = $derived.by(() => pricing?.models.filter(used) ?? [])
  const shownPrices = $derived.by(() => (allPrices || !usedPrices.length ? (pricing?.models ?? []) : usedPrices))
  const baseOf = (m: ModelPrice) => priceBase.find((b) => b.id.toLowerCase() === m.id.toLowerCase())
  const changed = (m: ModelPrice) => {
    const b = baseOf(m)
    return !!b && RATE_KEYS.some((k) => (m[k] ?? null) !== (b[k] ?? null))
  }
  const priceLabel = $derived({
    input: t('metric.input'),
    output: t('metric.output'),
    cache_read: t('metric.cacheRead'),
    cache_write_5m: t('cache.write5m'),
    cache_write_1h: t('cache.write1h'),
  })
  const num = (v: string) => {
    const n = parseNumber(v)
    return n !== null && n >= 0 ? n : null
  }

  function revert(m: ModelPrice) {
    const b = baseOf(m)
    if (!b) return
    for (const k of RATE_KEYS) m[k] = b[k] as number
    pricingDirty = true
  }
  function removeOwn(id: string) {
    if (!pricing) return
    pricing.models = pricing.models.filter((m) => m.id !== id)
    pricingDirty = true
  }
  function addOwn() {
    if (!pricing || !own.model) return
    const price = ownPrice(own)
    if ('error' in price) {
      ownError = t(price.error === 'need' ? 'settings.pricing.ownNeed' : 'settings.pricing.ownCache')
      return
    }
    pricing.models = [...pricing.models, price]
    pricingDirty = true
    own = { model: '', input: '', output: '', cache_read: '', cache_write_5m: '' }
    ownError = ''
  }
  function addAlias() {
    if (!pricing || !aliasFrom || !aliasTo) return
    pricing.user_aliases = { ...(pricing.user_aliases ?? {}), [aliasFrom]: aliasTo }
    pricingDirty = true
    aliasFrom = ''
  }
  function removeAlias(k: string) {
    if (!pricing) return
    const next = { ...pricing.user_aliases }
    delete next[k]
    pricing.user_aliases = next
    pricingDirty = true
  }
  async function savePricing() {
    if (!pricing) return
    await guard(async () => {
      const file = $state.snapshot(pricing) as PricingFile
      await api.savePricing({ ...file, models: editedModels(file.models, $state.snapshot(priceBase)) })
      await loadPricing()
      await refresh()
      flash(t('settings.data.done'))
    })
  }
  async function resetPricing() {
    await guard(async () => {
      await api.resetPricing()
      await loadPricing()
      await refresh()
    })
  }
  async function checkPrices() {
    checkingPrices = true
    priceCheck = ''
    try {
      const changedList = await api.checkPrices()
      priceCheck = t(changedList ? 'settings.pricing.checkUpdated' : 'settings.pricing.checkUpToDate')
      if (changedList) await refresh()
    } catch {
      // the status line below gives the reason
    } finally {
      checkingPrices = false
      if (!pricingDirty) await loadPricing()
      else priceStatus = (await api.pricing()).status
    }
  }
</script>

{#if loadFailed}
  <div class="banner failed error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: loadFailed })}</div>
{:else if pricing}
  <section class="card group" id="settings-pricing">
    <div class="row head-row">
      <h2>{t('settings.pricing')}</h2>
      <span class="spacer"></span>
      <span class="updated-pill">{t('settings.pricing.updated', { d: fmtDate(pricing.updated_at) })}</span>
    </div>
    <p class="subtle small prose">{t('settings.pricing.help')}</p>
    {#if canUpdatePrices}
      <div class="sync-row">
        <div class="sync-copy">
          <span class="sync-title">
            <b>{t('settings.pricing.follow')}</b>
            <Explain wide text={t('settings.pricing.follow.help')} />
          </span>
          <span
            class="sync-meta small"
            class:ok={!!priceCheck}
            class:bad={!!priceStatus?.last_error && !priceCheck}
            aria-live="polite"
          >
            {#if priceCheck}{priceCheck}{:else if priceStatus?.last_error}{t('settings.pricing.checkFailed', { e: priceStatus.last_error })}{:else if priceStatus?.last_check_ms}{t('settings.pricing.checked', { t: fmtDuration(Date.now() - priceStatus.last_check_ms) })}{:else}{t('settings.pricing.never')}{/if}
          </span>
        </div>
        <div class="sync-actions">
          <button class="btn ghost small" onclick={checkPrices} disabled={checkingPrices}>
            <span class="ico" class:spinning={checkingPrices}><Icon name="refresh" size={13} /></span>
            {checkingPrices ? t('settings.pricing.checking') : t('settings.pricing.checkNow')}
          </button>
          <Toggle checked={s.price_updates} label={t('settings.pricing.follow')} onchange={(v) => saveSettings({ price_updates: v })} />
        </div>
      </div>
    {/if}
    <div class="table-wrap">
      <table class="prices">
        <thead>
          <tr>
            <th scope="col">{t('common.model')}</th>
            <th scope="col" class="num">{t('metric.input')}</th>
            <th scope="col" class="num">{t('metric.output')}</th>
            <th scope="col" class="num">{t('metric.cacheRead')}</th>
            <th scope="col" class="num">{t('cache.write5m')}</th>
            <th scope="col" class="num">{t('cache.write1h')}</th>
            <th scope="col"><span class="sr-only">{t('settings.pricing.rowActions')}</span></th>
          </tr>
        </thead>
        <tbody>
          {#each shownPrices as m (m.id)}
            <tr>
              <th scope="row" title={m.notes ?? ''}>
                {m.id}{#if m.long_context}{' '}<span class="subtle small trail">&gt;{fmtInt(m.long_context.threshold / 1000)}K</span>{/if}
                {#if !baseOf(m)}<span class="mark mine">{t('settings.pricing.mine')}</span>{:else if changed(m)}<span class="mark">{t('settings.pricing.changed')}</span>{/if}
              </th>
              {#each RATE_KEYS as k (k)}
                <td class="num">
                  <input
                    class="cell"
                    inputmode="decimal"
                    aria-label="{m.id}: {priceLabel[k]}"
                    value={fmtInput(m[k])}
                    onchange={(e) => {
                      const raw = e.currentTarget.value
                      const v = num(raw)
                      if (v === null && (raw.trim() !== '' || k === 'input' || k === 'output')) {
                        e.currentTarget.value = fmtInput(m[k])
                        return
                      }
                      m[k] = v as number
                      pricingDirty = true
                    }}
                  />
                </td>
              {/each}
              <td class="act">
                {#if !baseOf(m)}
                  <button class="btn ghost icon" aria-label="{t('common.remove')}: {m.id}" title={t('common.remove')} onclick={() => removeOwn(m.id)}><Icon name="trash" size={14} /></button>
                {:else if changed(m)}
                  <button class="btn ghost icon" aria-label="{t('settings.pricing.revert')}: {m.id}" title={t('settings.pricing.revert')} onclick={() => revert(m)}><Icon name="refresh" size={14} /></button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    {#if cataloged.some((c) => !pricing?.models.some((m) => m.id === c.id))}
      <h3 class="sub">{t('settings.pricing.catalog')}</h3>
      <p class="subtle small prose">{t('settings.pricing.catalogHelp')}</p>
      <div class="list">
        {#each cataloged.filter((c) => !pricing?.models.some((m) => m.id === c.id)) as c (c.id)}
          <div class="list-row">
            <code>{c.id}</code>
            <span class="badge-unverified">{t('settings.pricing.unverified')}</span>
            <span class="muted small num">{t('settings.pricing.catalogRates', { i: fmtInput(c.input), o: fmtInput(c.output), r: c.cache_read == null ? '—' : fmtInput(c.cache_read) })}</span>
            <span class="spacer"></span>
            <button
              class="btn small"
              onclick={() => {
                if (!pricing) return
                pricing.models = [...pricing.models, { ...c, notes: null, verified_at: null }]
                pricingDirty = true
              }}>{t('settings.pricing.catalogAdd')}</button
            >
          </div>
        {/each}
      </div>
    {/if}
    {#if usedPrices.length && usedPrices.length < pricing.models.length}
      <div class="row">
        <span class="subtle small">{allPrices ? t('settings.pricing.allShown', { n: pricing.models.length }) : t('settings.pricing.usedShown', { n: usedPrices.length })}</span>
        <span class="spacer"></span>
        <button class="btn ghost small" aria-expanded={allPrices} onclick={() => (allPrices = !allPrices)}>
          {allPrices ? t('settings.pricing.showUsed') : t('settings.pricing.showAll', { n: pricing.models.length })}
        </button>
      </div>
    {/if}

    {#if unpriced.length}
      <h3 class="sub">{t('settings.pricing.own')}</h3>
      <div class="row wrap own">
        <Select label={t('common.model')} bind:value={own.model} minWidth={140} searchable placeholder="—" options={unpriced.map((m) => ({ value: m, label: m }))} />
        {#each [['input', t('metric.input')], ['output', t('metric.output')], ['cache_read', t('metric.cacheRead')], ['cache_write_5m', t('cache.write5m')]] as const as [k, label] (k)}
          <label class="own-field">
            <span class="subtle small">{label}</span>
            <input class="field" inputmode="decimal" placeholder={k === 'input' || k === 'output' ? '$' : '—'} bind:value={own[k]} oninput={() => (ownError = '')} />
          </label>
        {/each}
        <button class="btn" onclick={addOwn} disabled={!own.model}><Icon name="plus" size={14} />{t('settings.pricing.ownAdd')}</button>
      </div>
      <p class="subtle small prose">{ownError || t('settings.pricing.ownHelp')}</p>
    {/if}

    <h3 class="sub">{t('settings.pricing.alias')}</h3>
    {#each Object.entries(pricing.user_aliases ?? {}) as [from, to] (from)}
      <div class="list-row">
        <code>{from}</code><span class="muted small">{t('settings.pricing.aliasAs')}</span><code>{to}</code>
        <span class="spacer"></span>
        <button class="btn ghost" aria-label="{t('common.remove')}: {from}" onclick={() => removeAlias(from)}><Icon name="trash" size={15} /></button>
      </div>
    {/each}
    <div class="row wrap">
      <Select label={t('settings.pricing.aliasFrom')} bind:value={aliasFrom} minWidth={190} searchable placeholder="—" options={unpriced.map((m) => ({ value: m, label: m }))} />
      <span class="muted small">{t('settings.pricing.aliasAs')}</span>
      <Select label={t('settings.pricing.aliasTo')} bind:value={aliasTo} minWidth={190} searchable placeholder="—" options={pricing.models.map((m) => ({ value: m.id, label: m.id }))} />
      <button class="btn" aria-label={t('settings.pricing.aliasAdd')} title={t('settings.pricing.aliasAdd')} onclick={addAlias} disabled={!aliasFrom || !aliasTo}><Icon name="plus" size={14} /></button>
    </div>
    {#if s.dismissed_unpriced?.length}
      <div class="list-row">
        <span class="muted small">{t('settings.pricing.dismissed', { models: s.dismissed_unpriced.join(', ') })}</span>
        <span class="spacer"></span>
        <button class="btn ghost small" onclick={() => saveSettings({ dismissed_unpriced: [] })}>{t('settings.pricing.dismissedShow')}</button>
      </div>
    {/if}

    <div class="row wrap sources">
      <span class="muted small">{t('settings.pricing.sources')}</span>
      {#each Object.entries(pricing.sources ?? {}) as [prov, url] (prov)}
        <button class="btn ghost small" onclick={() => api.openUrl(url)}><Icon name="external" size={13} />{SOURCE_NAMES[prov] ?? prov}</button>
      {/each}
    </div>
    <div class="row wrap actions">
      <span class="spacer"></span>
      <button class="btn" onclick={resetPricing} disabled={pricingOrigin !== 'user' && !pricingDirty}>{t('settings.pricing.reset')}</button>
      <button class="btn primary" onclick={savePricing} disabled={!pricingDirty}>{t('settings.pricing.save')}</button>
    </div>
  </section>
{:else}
  <p class="muted small">{t('common.loading')}</p>
{/if}

<style>
  .head-row {
    margin-bottom: 8px;
  }
  .updated-pill {
    padding: 3px 9px;
    border-radius: 6px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink-2);
    font-size: 12px;
    white-space: nowrap;
  }
  .sync-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    margin: 12px 0 14px;
    padding: 12px 0;
    border-top: 0.5px solid var(--hairline);
    border-bottom: 0.5px solid var(--hairline);
    flex-wrap: wrap;
  }
  .sync-copy {
    flex: 1 1 220px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .sync-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .sync-title b {
    font-size: 13.5px;
    font-weight: 500;
    color: var(--ink);
  }
  .sync-meta {
    color: var(--ink-3);
  }
  .sync-meta.ok {
    color: var(--good-ink);
  }
  .sync-meta.bad {
    color: var(--bad-ink);
  }
  .sync-actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .ico {
    display: inline-flex;
  }
  .spinning {
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .table-wrap {
    position: relative;
    overflow-x: auto;
    margin: 8px 0;
  }
  .prices {
    width: 100%;
    border-collapse: collapse;
    font-size: 12.5px;
  }
  .prices th,
  .prices td {
    padding: 5px 6px;
    border-bottom: 0.5px solid var(--hairline);
    text-align: left;
    white-space: nowrap;
  }
  .prices thead th {
    color: var(--ink-2);
    font-weight: 500;
    white-space: normal;
    line-height: 1.25;
    vertical-align: bottom;
  }
  .prices tbody th {
    font-weight: 500;
  }
  .num {
    text-align: right !important;
  }
  .cell {
    width: 62px;
    text-align: right;
    border: 0.5px solid transparent;
    background: transparent;
    border-radius: 6px;
    padding: 3px 5px;
    font-variant-numeric: tabular-nums;
  }
  .cell:hover,
  .cell:focus {
    border-color: var(--hairline-strong);
    background: var(--surface-2);
  }
  .sub {
    margin: 22px 0 10px;
  }
  code {
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 12px;
  }
  .actions {
    margin-top: 14px;
  }
  .sources {
    gap: 2px 4px;
    margin-top: 14px;
  }
  .mark {
    margin-left: 6px;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--surface-press);
    color: var(--ink-2);
    font-size: 10.5px;
    font-weight: 500;
  }
  .mark.mine {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
  }
  .act {
    width: 30px;
    padding: 0 !important;
  }
  .icon {
    width: 26px;
    height: 26px;
    padding: 0;
    justify-content: center;
  }
  .own {
    display: grid;
    grid-template-columns: minmax(140px, 1.4fr) repeat(4, minmax(0, 1fr)) auto;
    align-items: end;
    gap: 10px 8px;
  }
  .own > :global(*) {
    min-width: 0;
  }
  .own :global(.trigger) {
    width: 100%;
    min-width: 0 !important;
  }
  .own-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .own-field span {
    line-height: 1.25;
  }
  .own-field .field {
    width: 100%;
    min-width: 0;
  }
  @container main (max-width: 760px) {
    .own {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
    }
    .own-field {
      flex: 1 1 92px;
    }
  }
  .badge-unverified {
    padding: 1px 7px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--warning) 18%, transparent);
    color: var(--ink-2);
    font-size: 11px;
    font-weight: 600;
  }
</style>
