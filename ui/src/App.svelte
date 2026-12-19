<script lang="ts">
  import { onMount } from 'svelte'
  import { app, back, goBack, init, navLabel, navigate, refresh, type Trip, type View } from './lib/store.svelte'
  import { refresh as consent } from './lib/refresh.svelte'
  import { fmtInt, t } from './lib/i18n.svelte'
  import { formatError, type FormattedError } from './lib/errorFormat'
  import Icon from './components/Icon.svelte'
  import ErrorDetails from './components/ErrorDetails.svelte'
  import Toolbar from './components/Toolbar.svelte'
  import Onboarding from './views/Onboarding.svelte'
  import Overview from './views/Overview.svelte'
  import Usage from './views/Usage.svelte'
  import Limits from './views/Limits.svelte'
  import Sources from './views/Sources.svelte'
  import Automations from './views/Automations.svelte'
  import SettingsView from './views/Settings.svelte'
  import Efficiency from './views/Efficiency.svelte'
  import WidgetBar from './views/WidgetBar.svelte'
  import Sessions from './views/Sessions.svelte'
  import Share from './views/Share.svelte'
  import CommandPalette from './components/CommandPalette.svelte'
  import RefreshConsent from './components/RefreshConsent.svelte'
  import { NAV } from './lib/nav'
  import { ask } from '@tauri-apps/plugin-dialog'
  import { api } from './lib/api'

  let failed = $state('')
  let palette = $state(false)
  const paletteKeys = $derived(app.info?.platform === 'macos' ? '⌘K' : 'Ctrl K')
  function globalKey(e: KeyboardEvent) {
    // Ctrl+K on a Mac stays the text fields' "delete to the end of the line"
    const mod = app.info?.platform === 'macos' ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey
    // not over the cache refresh consent, which keeps the keyboard to itself
    if (mod && !e.altKey && !e.shiftKey && !e.isComposing && e.key.toLowerCase() === 'k' && app.settings?.onboarded && !consent.asking) {
      e.preventDefault()
      palette = !palette
    }
  }

  // short incremental scans run every few seconds while a tool writes; only a long one is worth showing
  const scanning = $derived(!!(app.scan?.running && app.scan.total > 0))
  let showScan = $state(false)
  $effect(() => {
    if (!scanning) {
      showScan = false
      return
    }
    const timer = setTimeout(() => (showScan = true), 1000)
    return () => clearTimeout(timer)
  })
  let page: HTMLDivElement | undefined = $state()
  // a page opened on one of its parts is already scrolled there when the page first appears
  let shown = ''
  $effect(() => {
    const view = app.view
    if (!page || view === shown) return
    if (shown) page.scrollTo({ top: 0 })
    shown = view
  })
  onMount(() => {
    init().catch((e) => (failed = String(e)))
  })

  const nav = NAV
  const withToolbar: View[] = ['overview', 'usage', 'efficiency', 'sessions']
  const showToolbar = $derived(withToolbar.includes(app.view))
  // only a page that reads the period and filter shows the figures of the ones left behind
  const staleShown = $derived(showToolbar && app.stale)
  // Before and after compares its own date ranges, so the shared period and filter controls hide while keeping the header aligned
  const toolbarControls = $derived(!(app.view === 'efficiency' && app.efficiencyTab === 'experiments'))

  // dismissed for this run only (not persisted)
  let updateDismissed = $state('')
  const update = $derived(app.update?.available && app.update.available.version !== updateDismissed ? app.update.available : null)
  const appErr = $derived(app.error ? formatError(app.error) : null)
  const initErr = $derived(failed ? formatError(failed) : null)
  // a message of its own: a data reload clears the shared error, and this one stays until it is read
  let updateFailed = $state<FormattedError | null>(null)
  // one question at a time; a dialog that fails says so like an install that fails
  let askingUpdate = $state(false)
  async function installUpdate(v: string) {
    if (askingUpdate) return
    askingUpdate = true
    updateFailed = null
    try {
      if (await ask(t('settings.updates.confirm', { v }), { title: t('settings.updates'), kind: 'info' })) await api.installUpdate()
    } catch (e) {
      const err = formatError(e)
      updateFailed = String(e) === 'update_install_manual' ? err : { summary: t('common.error', { e: err.summary }), detail: err.detail }
    } finally {
      askingUpdate = false
    }
  }

  const SETTINGS_TABS: Record<string, string> = { general: 'settings.general', appearance: 'settings.appearance', notify: 'settings.notify.title', pricing: 'settings.pricing', data: 'settings.data', about: 'settings.about' }
  function tabLabel(view: View, tab: string): string {
    if (view === 'settings') return t(SETTINGS_TABS[tab] ?? 'nav.settings')
    if (view === 'widget') return t(tab === 'menubar' ? (app.info?.platform === 'macos' ? 'nav.menubar' : 'nav.taskbar') : 'nav.widget')
    return t(`${view}.tab.${tab}`)
  }
  // a way back to another tab of the page that is open names the tab
  const backTo = (trip: Trip) => (trip.view === app.view && trip.tab ? t('nav.backTab', { tab: tabLabel(trip.view, trip.tab) }) : t('nav.back', { page: navLabel(trip.view) }))
  const lastTrip = $derived(back.trail.at(-1))

  // the page that is open stays on its tab when its sidebar item is pressed again
  function openPage(view: View) {
    if (view !== app.view) return navigate(view)
    back.trail = []
    page?.scrollTo({ top: 0 })
  }

  function navKey(e: KeyboardEvent) {
    const flat = nav.flatMap((s) => s.items.map((i) => i.id))
    const i = flat.indexOf(app.view)
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      navigate(flat[(i + 1) % flat.length])
      document.getElementById(`nav-${app.view}`)?.focus()
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      navigate(flat[(i - 1 + flat.length) % flat.length])
      document.getElementById(`nav-${app.view}`)?.focus()
    }
  }
</script>

<svelte:window onkeydown={globalKey} />

{#if initErr}
  <main class="center">
    <div class="init-err">
      <ErrorDetails summary={t('common.error', { e: initErr.summary })} detail={initErr.detail} variant="callout" role="alert" />
    </div>
  </main>
{:else if !app.ready || !app.settings}
  <main class="center" aria-busy="true"><p class="muted">{t('common.loading')}</p></main>
{:else if !app.settings.onboarded}
  <Onboarding />
{:else}
  <div class="shell">
    <nav class="sidebar" aria-label={t('nav.label')}>
      <div class="brand">
        <img src="/app-icon.png" alt="" width="22" height="22" />
        <span class="label">{t('app.name')}</span>
      </div>
      <button class="find" title="{t('palette.label')} ({paletteKeys})" aria-label={t('palette.label')} aria-keyshortcuts={app.info?.platform === 'macos' ? 'Meta+K' : 'Control+K'} onclick={() => (palette = true)}>
        <Icon name="search" size={15} />
        <span class="label">{t('palette.open')}</span>
        <kbd class="label">{paletteKeys}</kbd>
      </button>
      {#each nav as group (group.section)}
        <div class="section"><span class="label">{t(group.section)}</span></div>
        <ul role="list">
          {#each group.items as item (item.id)}
            <li>
              <button
                id="nav-{item.id}"
                class:active={app.view === item.id}
                aria-current={app.view === item.id ? 'page' : undefined}
                tabindex={app.view === item.id ? 0 : -1}
                title={navLabel(item.id)}
                onclick={() => openPage(item.id)}
                onkeydown={navKey}
              >
                <Icon name={item.icon} size={17} />
                <span class="label">{navLabel(item.id)}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/each}
      <div class="spacer"></div>
      {#if showScan && app.scan}
        <div class="scan" role="status">
          <div class="small muted">{t('sources.scanning', { done: app.scan.done, total: app.scan.total })}</div>
          <div class="progress"><span style="width:{(app.scan.done / Math.max(1, app.scan.total)) * 100}%"></span></div>
        </div>
      {/if}
      <!-- stays until the update is installed, unlike the banner, and on every page -->
      {#if app.update?.available}
        {@const v = app.update.available.version}
        <button class="update-pill" disabled={app.update.installing || askingUpdate} title={t('update.sidebar.title', { v })} onclick={() => installUpdate(v)}>
          <span class="mark"><Icon name="download" size={16} /><i class="dot" aria-hidden="true"></i></span>
          <span class="label">
            <b>{app.update.installing ? t('update.sidebar.installing') : t('update.sidebar')}</b>
            <span class="ver">v{v}</span>
          </span>
        </button>
      {/if}
    </nav>
    <main class="content">
      {#if lastTrip}
        <div class="back">
          <button onclick={goBack}><Icon name="chevron" size={12} />{backTo(lastTrip)}</button>
          <!-- beside the link, so the title below keeps its place -->
          {#if staleShown}<p class="stale-note" role="status">{t('common.staleScope')}</p>{/if}
        </div>
      {:else if staleShown}
        <!-- over the bar's top edge, not in the page: it neither moves nor covers the cards, nor dims with them -->
        <div class="stale-at">
          <p class="stale-note" role="status">{t('common.staleScope')}</p>
        </div>
      {/if}
      {#if showToolbar}
        <Toolbar controls={toolbarControls} />
      {/if}
      <div class="page" class:titled={!showToolbar} class:stale={staleShown} bind:this={page} aria-busy={app.loading}>
        {#if appErr}
          <div class="banner error" role="alert">
            <div class="icon-text">
              <Icon name="warning" size={16} />
              <div class="banner-body">
                <span class="banner-text">{t('common.error', { e: appErr.summary })}</span>
                {#if appErr.detail}<ErrorDetails detail={appErr.detail} />{/if}
              </div>
            </div>
            <div class="banner-actions">
              <button type="button" class="btn ghost small" disabled={app.loading} onclick={() => refresh()}>{t('common.retry')}</button>
              <button type="button" class="btn ghost small" aria-label={t('common.close')} onclick={() => (app.error = '')}><Icon name="close" size={14} /></button>
            </div>
          </div>
        {/if}
        {#if updateFailed}
          <div class="banner update error" role="alert">
            <div class="icon-text">
              <Icon name="warning" size={16} />
              <div class="banner-body">
                <span class="banner-text">{updateFailed.summary}</span>
                {#if updateFailed.detail}<ErrorDetails detail={updateFailed.detail} />{/if}
              </div>
            </div>
            <button type="button" class="btn ghost small" aria-label={t('common.close')} onclick={() => (updateFailed = null)}><Icon name="close" size={14} /></button>
          </div>
        {/if}
        {#if update && app.view !== 'settings'}
          <div class="banner update" role="status">
            <span class="icon-text"><Icon name="download" size={16} /><span>{t('update.banner', { v: update.version })}</span></span>
            <button class="btn ghost small" onclick={() => navigate('settings:updates', { from: true })}>{t('update.banner.details')}</button>
            <button class="btn primary small" disabled={app.update?.installing || askingUpdate} onclick={() => installUpdate(update.version)}>{t('update.banner.install')}</button>
            <button class="btn ghost small" aria-label={t('common.close')} onclick={() => (updateDismissed = update.version)}><Icon name="close" size={14} /></button>
          </div>
        {/if}
        {#if app.justOnboarded}
          {@const reading = !!app.scan?.running}
          {@const total = app.scan?.total ?? 0}
          <div class="banner welcome" role="status">
            {#if reading}
              <span class="spin" aria-hidden="true"><Icon name="refresh" size={15} /></span>
              <p><b>{t('onb.reading')}</b>{#if total > 0}{' '}<span class="subtle num">{t('onb.reading.files', { done: fmtInt(app.scan?.done ?? 0), total: fmtInt(total) })}</span>{/if}</p>
            {:else}
              <span class="ready" aria-hidden="true"><Icon name="check" size={15} /></span>
              <p><b>{t('onb.ready')}</b>{' '}{t(`onb.ready.${app.info?.platform === 'macos' ? 'mac' : 'bar'}${app.settings?.widget.visible ? '.widget' : ''}`)}</p>
            {/if}
            <button class="btn ghost small" aria-label={t('common.close')} onclick={() => (app.justOnboarded = false)}><Icon name="close" size={14} /></button>
            {#if reading && total > 0}
              <span class="welcome-bar" aria-hidden="true"><i style:width="{Math.min(100, ((app.scan?.done ?? 0) / total) * 100)}%"></i></span>
            {/if}
          </div>
        {/if}
        {#if app.view === 'overview'}<Overview />
        {:else if app.view === 'usage'}<Usage />
        {:else if app.view === 'efficiency'}<Efficiency />
        {:else if app.view === 'limits'}<Limits />
        {:else if app.view === 'automations'}<Automations />
        {:else if app.view === 'sources'}<Sources />
        {:else if app.view === 'settings'}<SettingsView />
        {:else if app.view === 'sessions'}<Sessions />
        {:else if app.view === 'widget'}<WidgetBar />
        {:else if app.view === 'share'}<Share />
        {/if}
      </div>
    </main>
  </div>
  <CommandPalette bind:open={palette} />
  <RefreshConsent />
{/if}

<style>
  .center {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 20px;
  }
  .init-err {
    width: min(520px, 100%);
    min-width: 0;
  }
  .shell {
    display: grid;
    grid-template-columns: 228px minmax(0, 1fr);
    height: 100%;
  }
  .sidebar {
    display: flex;
    flex-direction: column;
    padding: 14px 10px;
    background: var(--sidebar);
    border-right: 0.5px solid var(--hairline);
    overflow-y: auto;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 4px 10px 14px;
    font-weight: 650;
    font-size: 14px;
    letter-spacing: -0.01em;
  }
  .brand img {
    border-radius: 6px;
  }
  .find {
    display: flex;
    flex: none;
    align-items: center;
    gap: 10px;
    height: 32px;
    margin-bottom: 4px;
    padding: 0 10px;
    border: 0.5px solid var(--hairline);
    border-radius: 8px;
    background: var(--surface);
    color: var(--ink-2);
    font-size: 13px;
    text-align: left;
    transition: background var(--dur) var(--ease);
  }
  .find:hover {
    background: var(--surface-hover);
  }
  .find kbd {
    margin-left: auto;
    font: inherit;
    font-size: 11px;
    color: var(--ink-3);
  }
  .section {
    font-size: 11px;
    font-weight: 600;
    color: var(--ink-3);
    padding: 12px 10px 4px;
  }
  /* a little air between items, so a hovered one never merges into the selected one */
  ul {
    display: flex;
    flex-direction: column;
    gap: 2px;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    height: 32px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--ink);
    font-size: 13.5px;
    text-align: left;
    transition: background var(--dur) var(--ease);
  }
  li button :global(svg) {
    color: var(--ink-2);
  }
  li button:hover {
    background: var(--surface-hover);
  }
  li button.active {
    background: var(--surface-press);
    font-weight: 600;
  }
  li button.active :global(svg) {
    color: var(--accent-text);
  }
  .spacer {
    flex: 1;
  }
  .scan {
    padding: 8px 10px;
  }
  .progress {
    height: 4px;
    border-radius: 2px;
    background: var(--surface-hover);
    margin-top: 6px;
    overflow: hidden;
  }
  .progress span {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width 200ms linear;
  }
  .update-pill {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 6px;
    padding: 8px 10px;
    border: 0.5px solid color-mix(in srgb, var(--accent) 35%, transparent);
    border-radius: 10px;
    background: color-mix(in srgb, var(--accent) 10%, transparent);
    color: var(--ink);
    font-size: 13px;
    text-align: left;
    transition: background var(--dur) var(--ease);
  }
  .update-pill:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 17%, transparent);
  }
  .update-pill :global(svg) {
    color: var(--accent-text);
  }
  .update-pill .label {
    display: flex;
    flex-direction: column;
    line-height: 1.25;
  }
  .ver {
    font-size: 11.5px;
    color: var(--ink-2);
  }
  .mark {
    position: relative;
    display: inline-flex;
  }
  .dot {
    position: absolute;
    top: -2px;
    right: -3px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
  }
  .content {
    container: main / inline-size;
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow: hidden;
  }
  .page {
    flex: 1;
    overflow-y: auto;
    /* the scrollbar's room is kept, so opening a row that makes the page scroll doesn't narrow everything by its width */
    scrollbar-gutter: stable;
    /* the room below the last card, which a bar sticking to the bottom reaches into */
    --page-end: 32px;
    padding: 6px 28px var(--page-end);
    transition: opacity 150ms ease;
  }
  /* the figures of the period or filter left behind, for the moment until the new ones come: dimmed from the first frame and named above */
  .page.stale {
    opacity: 0.45;
    transition-duration: 90ms;
  }
  .stale-at {
    position: relative;
    height: 0;
    z-index: 5;
  }
  /* hung from the top edge in the bar's margin, above its title and buttons, so it covers no title, time or button */
  .stale-note {
    position: absolute;
    top: 0;
    left: 50%;
    transform: translateX(-50%);
    width: max-content;
    max-width: calc(100% - 32px);
    box-sizing: border-box;
    margin: 0;
    padding: 1px 12px 2px;
    border: 0.5px solid var(--hairline-strong);
    border-top: 0;
    border-radius: 0 0 9px 9px;
    background: var(--surface);
    box-shadow: var(--shadow-pop);
    font-size: 11.5px;
    line-height: 14px;
    color: var(--ink-2);
    text-align: center;
  }
  /* too narrow for one line: it takes its own room above the bar instead of covering the title */
  @container main (max-width: 359px) {
    .stale-at {
      display: flex;
      justify-content: center;
      height: auto;
    }
    .stale-at .stale-note {
      position: static;
      transform: none;
    }
  }
  /* icon-only sidebar; names remain as tooltips and, visually hidden, for screen readers */
  @media (max-width: 1100px) {
    .shell {
      grid-template-columns: 60px minmax(0, 1fr);
    }
    /* room for a scrollbar that takes space (Windows), so the icons never run past it */
    .sidebar {
      padding: 14px 3px;
      overflow-x: hidden;
    }
    .sidebar .label {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip: rect(0 0 0 0);
      white-space: nowrap;
    }
    .brand {
      justify-content: center;
      padding: 4px 0 10px;
    }
    .find {
      justify-content: center;
      width: 38px;
      height: 38px;
      margin: 0 auto 4px;
      padding: 0;
      border-radius: 10px;
    }
    .section {
      height: 0;
      padding: 0;
      margin: 10px 11px;
      border-top: 0.5px solid var(--hairline);
    }
    ul {
      gap: 4px;
    }
    li button {
      justify-content: center;
      width: 38px;
      height: 38px;
      margin: 0 auto;
      padding: 0;
      border-radius: 10px;
    }
    .scan .small {
      display: none;
    }
    .scan {
      padding: 8px 9px;
    }
    /* on the same 38px column as the buttons above it */
    .update-pill {
      flex: none;
      justify-content: center;
      width: 38px;
      height: 38px;
      margin-inline: auto;
      padding: 0;
    }
  }
  .banner {
    margin-bottom: 16px;
  }
  .banner-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    overflow-wrap: anywhere;
  }
  .banner-text {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .banner-actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  /* a quiet link above the title, with no box, so nothing sticks out past the page's left edge */
  .back {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 4px 12px;
    padding: 14px 28px 0;
  }
  .back .stale-note {
    position: static;
    transform: none;
    border-top: 0.5px solid var(--hairline-strong);
    border-radius: 999px;
    padding: 1.5px 10px;
  }
  .back button {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 22px;
    padding: 0;
    margin-left: -3px;
    border: 0;
    background: none;
    color: var(--ink-3);
    font: inherit;
    font-size: 12.5px;
    font-weight: 500;
    transition: color var(--dur) var(--ease);
  }
  .back button:hover {
    color: var(--ink);
  }
  .back :global(svg) {
    transform: rotate(180deg);
  }
  /* the title comes up under the link, on pages with the shared toolbar and on pages with their own title */
  .back + :global(header.bar) {
    padding-top: 6px;
  }
  .back + .page.titled {
    padding-top: 0;
  }
  .back + .page.titled > :global(header:first-of-type) {
    padding-top: 6px;
  }
  .back + .page.titled > .banner:first-child {
    margin-top: 6px;
  }
  /* the same width as the toolbar's, so its title, the back link and the page keep one left edge */
  @container main (max-width: 1040px) {
    .page {
      --page-end: 28px;
      padding: 6px 20px var(--page-end);
    }
    .back {
      padding: 12px 20px 0;
    }
  }
  /* a page with its own title starts it 16px down; a banner above it starts there too */
  .titled > .banner:first-child {
    margin-top: 16px;
  }
  .banner.update {
    align-items: center;
  }
  .banner.update.error {
    align-items: flex-start;
  }
  .banner.welcome {
    position: relative;
    align-items: center;
    overflow: hidden;
    padding: 8px 8px 8px 16px;
    background: var(--surface);
    font-size: 13.5px;
  }
  .banner.welcome p {
    flex: 1;
    min-width: 0;
    margin: 0;
  }
  .banner.welcome b {
    font-weight: 600;
    color: var(--ink);
  }
  .banner.welcome .num {
    white-space: nowrap;
  }
  .banner.welcome .ready {
    display: inline-flex;
    color: var(--good-ink);
  }
  .banner.welcome .spin {
    display: inline-flex;
    color: var(--accent-text);
    animation: welcome-spin 1s linear infinite;
  }
  @keyframes welcome-spin {
    to {
      transform: rotate(360deg);
    }
  }
  .welcome-bar {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 2px;
    background: var(--hairline);
  }
  .welcome-bar i {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width var(--dur) var(--ease);
  }
</style>
