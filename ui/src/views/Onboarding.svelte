<script lang="ts">
  import { onMount } from 'svelte'
  import { app, navigate, refreshSoon, saveSettings } from '../lib/store.svelte'
  import { api, type SourceId, type SourceInfo } from '../lib/api'
  import { has, t } from '../lib/i18n.svelte'
  import Toggle from '../components/Toggle.svelte'
  import Select from '../components/Select.svelte'
  import Icon from '../components/Icon.svelte'
  import BrandIcon from '../components/BrandIcon.svelte'

  let sources: SourceInfo[] = $state([])
  let enabled: Record<string, boolean> = $state({})
  let showPrivacy = $state(false)
  let showOthers = $state(false)
  let busy = $state(false)
  let loaded = $state(false)
  let loadError = $state('')
  let saveError = $state('')
  let detecting = $state(false)
  /** Tools switched by hand, which a new look keeps as they were set. */
  const touched = new Set<string>()

  async function detect() {
    loadError = ''
    detecting = true
    try {
      const found = await api.detectSources()
      enabled = Object.fromEntries(found.map((s) => [s.id, s.supported && (touched.has(s.id) ? !!enabled[s.id] : s.found)]))
      sources = found
      loaded = true
    } catch (e) {
      loadError = String(e)
    } finally {
      detecting = false
    }
  }
  function pick(id: string, on: boolean) {
    touched.add(id)
    enabled[id] = on
  }
  onMount(detect)

  // a tool with nothing local to read (Cowork in the cloud, the ChatGPT app) is left out; its setting stays as found
  const listed = (s: SourceInfo) => s.supported && !s.cloud_only
  const foundList = $derived(sources.filter((s) => s.found && listed(s)))
  const otherList = $derived(sources.filter((s) => !s.found && listed(s)))
  const selectedIds = $derived(sources.filter((s) => s.supported && enabled[s.id]).map((s) => s.id) as SourceId[])
  const brand = (id: SourceId) => (id === 'codex' || id === 'chatgpt_desktop' ? 'openai' : id === 'antigravity' ? 'google' : id === 'opencode' ? 'opencode' : 'anthropic')
  const name = (id: SourceId) => (has(`onb.name.${id}`) ? t(`onb.name.${id}`) : t(`source.${id}`))
  const note = (id: SourceId) => (has(`onb.note.${id}`) ? t(`onb.note.${id}`) : '')

  // the switch is the control; a click anywhere else on the row flips it too
  function rowClick(e: MouseEvent, id: string) {
    if (!(e.target as Element).closest('button')) pick(id, !enabled[id])
  }

  async function finish(goTo?: string) {
    busy = true
    saveError = ''
    try {
      // when the tools could not be looked for, or none was found, the sources stay as they are: a folder added on
      // the Sources page, or a tool installed later, is then read without turning it on there
      await saveSettings(loaded && foundList.length ? { enabled_sources: selectedIds, onboarded: true } : { onboarded: true })
      app.justOnboarded = true
      if (goTo) navigate(goTo)
      refreshSoon()
    } catch (e) {
      saveError = String(e)
    } finally {
      busy = false
    }
  }
</script>

{#snippet row(s: SourceInfo, missing = false)}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <li class="row" onclick={(e) => rowClick(e, s.id)}>
    <BrandIcon provider={brand(s.id)} size={16} always />
    <span class="name" class:missing>{name(s.id)}</span>
    {#if missing}<span class="note">{t('onb.notFound')}</span>{:else if note(s.id)}<span class="note">{note(s.id)}</span>{/if}
    <Toggle small checked={!!enabled[s.id]} label={name(s.id)} onchange={(v) => pick(s.id, v)} />
  </li>
{/snippet}

<main class="onb">
  <div class="lang">
    <Select label={t('settings.language')} value={app.settings?.language ?? 'system'} minWidth={120} options={[{ value: 'system', label: t('settings.language.system') }, { value: 'tr', label: 'Türkçe' }, { value: 'en', label: 'English' }]} onchange={(v) => saveSettings({ language: v as 'system' | 'tr' | 'en' }).then(() => (saveError = ''), (e) => (saveError = String(e)))} />
  </div>

  <div class="scroll">
    <div class="col">
      <img src="/app-icon.png" alt="" width="40" height="40" />
      <h1>{t('onb.welcome')}</h1>
      {#if !loadError && (!loaded || foundList.length)}<p class="lead">{t('onb.lead')}</p>{/if}

      {#if app.wipeLeft.length}
        <div class="notice warn" role="status">
          <Icon name="warning" size={15} />
          <p>{t(app.wipeLeft.length > 1 ? 'onb.wipeLeft.many' : 'onb.wipeLeft', { dirs: app.wipeLeft.join(', ') })}</p>
          <button class="link" onclick={() => api.openDataFolder().catch(() => {})}>{t('onb.openFolder')}</button>
        </div>
      {/if}

      {#if loadError}
        <div class="notice error" role="alert">
          <Icon name="warning" size={15} />
          <div class="notice-body">
            <b>{t('onb.detectFailed')}</b>
            <span class="detail">{loadError}</span>
          </div>
          <button class="link" disabled={detecting} onclick={detect}>{t('common.retry')}</button>
        </div>
        <p class="hint">{t('onb.later')}</p>
      {:else if !loaded}
        <ul class="list" aria-busy="true" aria-label={t('onb.searching')}>
          {#each [110, 70, 130, 90] as w (w)}
            <li class="row"><span class="sk mark"></span><span class="sk" style:width="{w}px"></span><span class="grow"></span><span class="sk knob"></span></li>
          {/each}
        </ul>
      {:else if foundList.length === 0}
        <div class="list empty">
          <b>{t('onb.none.title')}</b>
          <p>{t('onb.none')}</p>
          <div class="empty-acts">
            <button class="btn" disabled={detecting} onclick={detect}><Icon name="refresh" size={14} />{detecting ? t('common.loading') : t('onb.rescan')}</button>
            <button class="btn ghost" disabled={busy} onclick={() => finish('sources:extra')}><Icon name="folder" size={14} />{t('onb.addFolder')}</button>
          </div>
        </div>
      {:else}
        <ul class="list">
          {#each foundList as s (s.id)}{@render row(s)}{/each}
        </ul>
      {/if}

      {#if loaded && !loadError && foundList.length && otherList.length}
        <button class="more" aria-expanded={showOthers} onclick={() => (showOthers = !showOthers)}>
          {t('onb.otherTools', { n: otherList.length })}
          <span class="chev" class:open={showOthers} aria-hidden="true"><Icon name="chevron" size={12} /></span>
        </button>
        {#if showOthers}
          <ul class="list quiet">
            {#each otherList as s (s.id)}{@render row(s, true)}{/each}
          </ul>
        {/if}
      {/if}

      <div class="start">
        {#if saveError}
          <p class="save-error" role="alert">{t('onb.saveFailed')} <span class="detail">{saveError}</span></p>
        {/if}
        <button class="btn primary big" onclick={() => finish(loaded ? undefined : 'sources')} disabled={busy || (!loaded && !loadError)}>{t('onb.start')}</button>
      </div>

      <div class="priv">
        <Icon name="lock" size={13} />
        <span>{t('onb.stays')}</span>
        <button class="link" aria-expanded={showPrivacy} onclick={() => (showPrivacy = !showPrivacy)}>{showPrivacy ? t('onb.privacy.hide') : t('onb.privacy')}</button>
      </div>
      {#if showPrivacy}
        <dl class="list facts">
          <div><dt>{t('onb.privacy.read.label')}</dt><dd>{t('onb.privacy.read')}</dd></div>
          <div><dt>{t('onb.privacy.kept.label')}</dt><dd>{t('onb.privacy.kept')}</dd></div>
          <div><dt>{t('onb.privacy.never.label')}</dt><dd>{t('onb.privacy.never')}</dd></div>
        </dl>
        <p class="hint">{t('onb.live')}</p>
      {/if}
    </div>
  </div>
</main>

<style>
  .onb {
    position: relative;
    height: 100%;
    overflow: hidden;
  }
  .lang {
    position: absolute;
    top: 14px;
    right: 18px;
    z-index: 2;
  }
  .lang :global(.trigger) {
    border-color: transparent;
    background: transparent;
    box-shadow: none;
    color: var(--ink-3);
  }
  .scroll {
    height: 100%;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    padding: 56px 24px 32px;
  }
  /* centred while it fits, scrolled from the top once it does not */
  .col {
    width: min(440px, 100%);
    margin: auto;
    display: flex;
    flex-direction: column;
  }
  .col > img {
    border-radius: 10px;
    box-shadow: var(--shadow);
  }
  h1 {
    margin: 20px 0 0;
    font-size: 24px;
    line-height: 1.2;
    font-weight: 600;
    letter-spacing: -0.015em;
  }
  .lead {
    margin: 6px 0 0;
    color: var(--ink-3);
    font-size: 14px;
  }
  .list {
    margin: 24px 0 0;
    padding: 0;
    list-style: none;
    border-radius: 12px;
    background: var(--surface);
    border: 0.5px solid var(--hairline);
    overflow: hidden;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 46px;
    padding: 0 14px;
    color: var(--ink-2);
    cursor: default;
    transition: background var(--dur) var(--ease);
  }
  .row + .row {
    border-top: 0.5px solid var(--hairline);
  }
  .list:not([aria-busy]) .row:hover {
    background: var(--surface-hover);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 14px;
    font-weight: 500;
    color: var(--ink);
  }
  .name.missing {
    color: var(--ink-2);
  }
  .note {
    flex: none;
    font-size: 12.5px;
    color: var(--ink-3);
    white-space: nowrap;
  }
  .grow {
    flex: 1;
  }
  .sk {
    display: block;
    height: 10px;
    border-radius: 6px;
    background: var(--surface-2);
  }
  .sk.mark {
    width: 16px;
    height: 16px;
    border-radius: 5px;
  }
  .sk.knob {
    width: 32px;
    height: 18px;
    border-radius: 999px;
  }
  .empty {
    padding: 24px;
    text-align: center;
  }
  .empty b {
    font-weight: 600;
  }
  .empty p {
    margin: 6px auto 0;
    max-width: 340px;
    font-size: 13px;
    color: var(--ink-3);
  }
  .empty-acts {
    display: flex;
    justify-content: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
  }
  .more {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-top: 12px;
    padding: 2px 0;
    border: 0;
    background: transparent;
    color: var(--ink-3);
    font: inherit;
    font-size: 13px;
  }
  .more:hover {
    color: var(--ink-2);
  }
  .chev {
    display: inline-flex;
    transition: transform var(--dur) var(--ease);
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .list.quiet {
    margin-top: 10px;
    background: transparent;
  }
  .notice {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin-top: 24px;
    padding: 12px 14px;
    border-radius: 12px;
    background: var(--surface);
    border: 0.5px solid var(--hairline);
    font-size: 13px;
  }
  .notice :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .notice.warn {
    border-color: color-mix(in srgb, var(--warning) 45%, var(--hairline));
    color: var(--ink-2);
  }
  .notice.warn :global(svg) {
    color: var(--warn-ink);
  }
  .notice.error {
    border-color: color-mix(in srgb, var(--critical) 40%, var(--hairline));
  }
  .notice.error :global(svg) {
    color: var(--bad-ink);
  }
  .notice p {
    flex: 1;
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
  }
  .notice-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .notice-body b {
    font-weight: 600;
  }
  .detail {
    color: var(--ink-3);
    overflow-wrap: anywhere;
  }
  .link {
    flex: none;
    padding: 0;
    border: 0;
    background: transparent;
    font: inherit;
    color: var(--ink-2);
    text-decoration: underline;
    text-decoration-color: var(--hairline-strong);
    text-underline-offset: 3px;
  }
  .link:hover {
    color: var(--ink);
  }
  .hint {
    margin: 12px 0 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-3);
  }
  /* the button stays in reach at the bottom of a short window */
  .start {
    position: sticky;
    bottom: 0;
    z-index: 1;
    margin-top: 24px;
    padding-top: 0;
    background: var(--window);
    box-shadow: 0 12px 0 var(--window);
  }
  .big {
    width: 100%;
    height: 40px;
    justify-content: center;
    border-radius: 10px;
    font-size: 14px;
    font-weight: 600;
  }
  .save-error {
    margin: 0 0 12px;
    font-size: 13px;
    color: var(--bad-ink);
  }
  .save-error .detail {
    color: var(--ink-3);
  }
  .priv {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 14px;
    font-size: 12.5px;
    color: var(--ink-3);
  }
  .priv span {
    flex: 1;
    min-width: 0;
  }
  .priv .link {
    font-size: 12.5px;
  }
  .facts {
    margin-top: 12px;
    font-size: 13px;
  }
  .facts div {
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr);
    gap: 12px;
    padding: 11px 14px;
  }
  .facts div + div {
    border-top: 0.5px solid var(--hairline);
  }
  .facts dt {
    color: var(--ink-3);
  }
  .facts dd {
    margin: 0;
    color: var(--ink);
  }
</style>
