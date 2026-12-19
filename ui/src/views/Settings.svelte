<script lang="ts">
  import { app, type SettingsTab } from '../lib/store.svelte'
  import { has, t } from '../lib/i18n.svelte'
  import { formatError } from '../lib/errorFormat'
  import Icon from '../components/Icon.svelte'
  import ErrorDetails from '../components/ErrorDetails.svelte'
  import GeneralSection from './settings/GeneralSection.svelte'
  import AppearanceSection from './settings/AppearanceSection.svelte'
  import NotifySection from './settings/NotifySection.svelte'
  import PricingSection from './settings/PricingSection.svelte'
  import DataSection from './settings/DataSection.svelte'
  import AboutSection from './settings/AboutSection.svelte'

  const SECTIONS: { id: SettingsTab; label: string; icon: string }[] = [
    { id: 'general', label: 'settings.general', icon: 'settings' },
    { id: 'appearance', label: 'settings.appearance', icon: 'eye' },
    { id: 'notify', label: 'settings.notify.title', icon: 'bell' },
    { id: 'pricing', label: 'settings.pricing', icon: 'breakdown' },
    { id: 'data', label: 'settings.data', icon: 'lock' },
    { id: 'about', label: 'settings.about', icon: 'info' },
  ]

  let notice = $state<{ text: string; error: boolean; detail: string | null } | null>(null)
  let noticeTimer: ReturnType<typeof setTimeout> | undefined
  $effect(() => () => clearTimeout(noticeTimer))
  // success notices clear on their own; errors stay readable until dismissed or replaced
  function flash(msg: string, error = false, detail: string | null = null) {
    clearTimeout(noticeTimer)
    notice = { text: msg, error, detail }
    if (!error) noticeTimer = setTimeout(() => (notice = null), 4000)
  }
  /** Runs a section's action; what went wrong is shown at the top and handed back, '' when nothing did. */
  async function guard(fn: () => Promise<void>): Promise<string> {
    try {
      await fn()
      return ''
    } catch (e) {
      const raw = String(e)
      const key = `settings.data.err.${raw}`
      if (has(key)) {
        const msg = t(key)
        flash(msg, true)
        return msg
      }
      const formatted = formatError(e)
      const msg = formatted.detail === null && formatted.summary !== raw ? formatted.summary : t('common.error', { e: formatted.summary })
      flash(msg, true, formatted.detail)
      return msg
    }
  }
  // the list runs down, and across where the window is narrow, so both arrow pairs move through it
  function onTabKey(e: KeyboardEvent, i: number) {
    const step = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0
    const to = e.key === 'Home' ? 0 : e.key === 'End' ? SECTIONS.length - 1 : step ? (i + step + SECTIONS.length) % SECTIONS.length : -1
    if (to < 0) return
    e.preventDefault()
    const next = SECTIONS[to]
    app.settingsTab = next.id
    ;(e.currentTarget as HTMLElement).parentElement?.querySelector<HTMLButtonElement>(`[data-tab="${next.id}"]`)?.focus()
  }
</script>

<header class="bar">
  <h1>{t('settings.title')}</h1>
  {#if notice}
    <div class="notice" class:error={notice.error} role={notice.error ? 'alert' : 'status'}>
      <Icon name={notice.error ? 'warning' : 'check'} size={14} />
      <div class="notice-body">
        <span class="notice-text">{notice.text}</span>
        {#if notice.detail}<ErrorDetails detail={notice.detail} />{/if}
      </div>
      {#if notice.error}
        <button type="button" class="btn ghost small notice-close" aria-label={t('common.close')} onclick={() => (notice = null)}><Icon name="close" size={13} /></button>
      {/if}
    </div>
  {/if}
</header>

<div class="layout">
  <div class="sec-nav" role="tablist" aria-label={t('settings.title')} aria-orientation="vertical">
    {#each SECTIONS as sec, i (sec.id)}
      <button
        role="tab"
        id="settings-tab-{sec.id}"
        aria-controls="settings-panel"
        data-tab={sec.id}
        aria-selected={app.settingsTab === sec.id}
        tabindex={app.settingsTab === sec.id ? 0 : -1}
        class:active={app.settingsTab === sec.id}
        onclick={() => (app.settingsTab = sec.id)}
        onkeydown={(e) => onTabKey(e, i)}
      >
        <Icon name={sec.icon} size={15} />
        <span>{t(sec.label)}</span>
      </button>
    {/each}
  </div>

  <div class="pane" role="tabpanel" id="settings-panel" aria-labelledby="settings-tab-{app.settingsTab}">
    {#if app.settingsTab === 'general'}
      <GeneralSection {guard} />
    {:else if app.settingsTab === 'appearance'}
      <AppearanceSection {guard} />
    {:else if app.settingsTab === 'notify'}
      <NotifySection {guard} />
    {:else if app.settingsTab === 'pricing'}
      <PricingSection {guard} />
    {:else if app.settingsTab === 'data'}
      <DataSection {flash} {guard} />
    {:else}
      <AboutSection {flash} />
    {/if}
  </div>
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 14px;
    padding: 16px 0 14px;
  }
  .bar h1 {
    flex: 0 0 auto;
  }
  .notice {
    display: inline-flex;
    gap: 6px;
    align-items: flex-start;
    min-width: 0;
    max-width: 100%;
    overflow-wrap: anywhere;
    font-size: 13px;
    color: var(--ink-2);
    background: var(--surface);
    border: 0.5px solid var(--hairline);
    padding: 4px 10px;
    border-radius: 8px;
  }
  .notice > :global(svg) {
    height: 1lh;
  }
  .notice-body {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    overflow-wrap: anywhere;
  }
  .notice-text {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .notice-close {
    flex: none;
    height: 22px;
    padding: 0 4px;
    margin: -1px -4px -1px 2px;
  }
  .notice.error {
    color: var(--bad-ink);
  }
  .layout {
    display: grid;
    grid-template-columns: 232px minmax(0, 1fr);
    gap: 18px;
    align-items: start;
  }
  .sec-nav {
    position: sticky;
    top: 12px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .sec-nav button {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    padding: 8px 11px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    color: var(--ink-2);
    font: inherit;
    font-size: 13.5px;
    text-align: left;
    white-space: nowrap;
  }
  .sec-nav button:hover {
    background: var(--surface-hover);
    color: var(--ink);
  }
  .sec-nav button.active {
    background: color-mix(in srgb, var(--accent) 13%, transparent);
    color: var(--ink);
    font-weight: 600;
  }
  .pane {
    min-width: 0;
  }
  /* below this the price table (600px) would no longer fit beside the section list */
  @container main (max-width: 960px) {
    .layout {
      grid-template-columns: 1fr;
    }
    .sec-nav {
      position: static;
      flex-direction: row;
      flex-wrap: wrap;
      gap: 6px;
    }
    .sec-nav button {
      width: auto;
      padding: 6px 10px;
      border: 0.5px solid var(--hairline);
    }
  }
  .pane :global(.group),
  .pane :global(.failed) {
    margin-bottom: 16px;
  }
  .pane :global(.group h2) {
    margin-bottom: 12px;
  }
  .pane :global(.group .row > h2) {
    margin-bottom: 0;
  }
  .pane :global(.group h2 + .prose) {
    margin-top: -4px;
    margin-bottom: 14px;
  }
  .pane :global(.item) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 12px 0;
    border-bottom: 0.5px solid var(--hairline);
  }
  .pane :global(.item > :first-child) {
    min-width: 0;
  }
  .pane :global(.item:last-child) {
    border-bottom: 0;
  }
  @container main (max-width: 760px) {
    .pane :global(.item) {
      flex-wrap: wrap;
    }
    .pane :global(.item > :first-child) {
      flex: 1 1 200px;
      min-width: 0;
    }
    .pane :global(.item .row) {
      flex-wrap: wrap;
    }
  }
  .pane :global(.bundle) {
    border-bottom: 0.5px solid var(--hairline);
  }
  .pane :global(.bundle:last-child) {
    border-bottom: 0;
  }
  .pane :global(.bundle > .item) {
    border-bottom: 0;
  }
  .pane :global(.choices) {
    margin: 0 0 14px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    border-radius: 12px;
    overflow: hidden;
  }
  .pane :global(.choice) {
    position: relative;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
  }
  .pane :global(.choice + .choice::before) {
    content: '';
    position: absolute;
    top: 0;
    left: 54px;
    right: 0;
    height: 0.5px;
    background: var(--hairline);
  }
  .pane :global(.glyph) {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: 8px;
    background: var(--surface-hover);
    color: var(--ink-2);
  }
  .pane :global(.choice.plain::before) {
    left: 14px;
  }
  .pane :global(.choices-title) {
    display: block;
    margin: 16px 2px 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
  }
  .pane :global(.bundle > .item + .choices-title) {
    margin-top: 8px;
  }
  .pane :global(.choice .label) {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 13px;
  }
  .pane :global(.prose) {
    margin: 6px 0 8px;
  }
  .pane :global(section[id]),
  .pane :global(div[id]) {
    scroll-margin-top: 12px;
  }
  .pane :global(.spacer) {
    flex: 1;
  }
  .pane :global(.wrap) {
    flex-wrap: wrap;
  }
</style>
