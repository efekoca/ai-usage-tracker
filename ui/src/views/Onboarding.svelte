<script lang="ts">
  import { onMount } from 'svelte'
  import { app, navigate, refreshSoon, saveSettings } from '../lib/store.svelte'
  import { api, type SourceId, type SourceInfo } from '../lib/api'
  import { has, t } from '../lib/i18n.svelte'
  import Toggle from '../components/Toggle.svelte'
  import Select from '../components/Select.svelte'
  import Icon from '../components/Icon.svelte'

  let sources: SourceInfo[] = $state([])
  let enabled: Record<string, boolean> = $state({})
  let showPrivacy = $state(false)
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

  const foundList = $derived(sources.filter((s) => s.found && s.supported))
  const otherList = $derived(sources.filter((s) => !(s.found && s.supported)))
  const selectedIds = $derived(sources.filter((s) => s.supported && enabled[s.id]).map((s) => s.id) as SourceId[])
  const shortDesc = (s: SourceInfo) => {
    const key = s.cloud_only ? `onb.short.${s.id}.cloud` : `onb.short.${s.id}`
    return has(key) ? t(key) : t(s.cloud_only ? `source.desc.${s.id}.cloud` : `source.desc.${s.id}`)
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

<main class="onb">
  <div class="scroll">
    <div class="panel">
      <header class="top">
        <div class="brand">
          <img src="/app-icon.png" alt="" width="36" height="36" />
          <div>
            <h1>{t('onb.welcome')}</h1>
            <p class="muted small">{t('onb.lead')}</p>
          </div>
        </div>
        <Select label={t('settings.language')} value={app.settings?.language ?? 'system'} minWidth={145} options={[{ value: 'system', label: t('settings.language.system') }, { value: 'tr', label: 'Türkçe' }, { value: 'en', label: 'English' }]} onchange={(v) => saveSettings({ language: v as 'system' | 'tr' | 'en' }).then(() => (saveError = ''), (e) => (saveError = String(e)))} />
      </header>

      {#if app.wipeLeft.length}
        <div class="banner warn" role="status">
          <span class="icon-text"><Icon name="warning" size={16} /><span>{t('onb.wipeLeft', { dirs: app.wipeLeft.join(', ') })}</span></span>
          <button class="btn ghost" onclick={() => api.openDataFolder().catch(() => {})}>{t('settings.data.openFolder')}</button>
        </div>
      {/if}

      <section class="card">
        {#if loadError}
          <div class="banner center error" role="alert">
            <span class="icon-text"><Icon name="warning" size={16} /><span>{t('common.error', { e: loadError })}</span></span>
            <button class="btn" onclick={detect}>{t('common.retry')}</button>
          </div>
        {:else if !loaded}
          <p class="muted">{t('common.loading')}</p>
        {:else if foundList.length === 0}
          <div class="none">
            <p class="muted small">{t('onb.none')}</p>
            <div class="none-acts">
              <button class="btn" disabled={detecting} onclick={detect}><Icon name="refresh" size={14} />{detecting ? t('common.loading') : t('onb.rescan')}</button>
              <button class="btn ghost" disabled={busy} onclick={() => finish('sources:extra')}><Icon name="folder" size={14} />{t('onb.addFolder')}</button>
            </div>
          </div>
        {:else}
          {#each foundList as s (s.id)}
            <div class="list-row">
              <div class="state found" aria-hidden="true"><Icon name={s.cloud_only ? 'info' : 'check'} size={14} /></div>
              <div class="body">
                <b>{t(`source.${s.id}`)}</b><span class="subtle small">: {shortDesc(s)}</span>
              </div>
              <Toggle checked={!!enabled[s.id]} label={t(`source.${s.id}`)} onchange={(v) => pick(s.id, v)} />
            </div>
          {/each}
        {/if}

        {#if loaded && !loadError && otherList.length}
          <details class="others">
            <summary class="fold">
              <span class="fold-title">{t('onb.otherTools', { n: otherList.length })}</span>
              <span class="fold-chev" aria-hidden="true"><Icon name="chevron" size={12} /></span>
            </summary>
            {#each otherList as s (s.id)}
              <div class="list-row">
                <div class="state" aria-hidden="true"><Icon name={s.cloud_only ? 'info' : 'close'} size={14} /></div>
                <div class="body">
                  <b>{t(`source.${s.id}`)}</b><span class="subtle small">: {shortDesc(s)}</span>
                </div>
                {#if s.supported}
                  <Toggle checked={!!enabled[s.id]} label={t(`source.${s.id}`)} onchange={(v) => pick(s.id, v)} />
                {/if}
              </div>
            {/each}
          </details>
        {/if}
      </section>

      <p class="subtle small live"><Icon name="info" size={13} />{t('onb.live')}</p>

      <section class="privacy">
        <button class="btn ghost small" aria-expanded={showPrivacy} onclick={() => (showPrivacy = !showPrivacy)}><Icon name="lock" size={14} />{t('onb.privacy')}</button>
        {#if showPrivacy}<p class="subtle small">{t('settings.privacy.text', { dir: app.info?.data_dir ?? '' })}</p>{/if}
      </section>
    </div>
  </div>

  <!-- pinned footer keeps the start button visible on compact screens (860x560) -->
  <footer class="footer">
    <div class="footer-inner">
      {#if saveError}<span class="small err" role="alert">{t('common.error', { e: saveError })}</span>{/if}
      <span class="spacer"></span>
      <button class="btn primary big" onclick={() => finish(loaded ? undefined : 'sources')} disabled={busy || (!loaded && !loadError)}>
        {selectedIds.length ? t('onb.startCount', { n: selectedIds.length }) : t('onb.start')}
      </button>
    </div>
  </footer>
</main>

<style>
  .onb {
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    display: flex;
    justify-content: center;
    padding: 28px 24px 20px;
  }
  .panel {
    width: min(640px, 100%);
    height: max-content;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .brand img {
    border-radius: 9px;
    box-shadow: var(--shadow);
    flex: none;
  }
  h1 {
    margin: 0 0 2px;
    font-size: 20px;
  }
  .brand p {
    margin: 0;
  }
  .state {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--surface-hover);
    color: var(--ink-3);
    flex: none;
  }
  .state.found {
    color: var(--good-ink);
  }
  .body {
    flex: 1;
    min-width: 0;
    font-size: 13.5px;
  }
  .none {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 4px 0;
  }
  .none p {
    margin: 0;
  }
  .none-acts {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .others {
    margin-top: 8px;
    padding-top: 8px;
    border-top: 0.5px solid var(--hairline);
  }
  /* a secondary list: the fold reads lighter than the tools above it */
  .others .fold-title {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ink-2);
  }
  .live {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin: 0 4px;
    line-height: 1.5;
  }
  .live :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .privacy p {
    margin-top: 6px;
    padding: 0 8px;
    line-height: 1.5;
  }
  .footer {
    flex: none;
    display: flex;
    justify-content: center;
    padding: 12px 24px;
    border-top: 0.5px solid var(--hairline);
    background: var(--window);
  }
  .footer-inner {
    width: min(640px, 100%);
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .spacer {
    flex: 1;
  }
  .err {
    color: var(--bad-ink);
  }
  .big {
    height: 36px;
    padding: 0 22px;
    font-size: 13.5px;
    border-radius: 9px;
  }
</style>
