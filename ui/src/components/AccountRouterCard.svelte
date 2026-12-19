<script lang="ts">
  import { app, navigate, saveSettings } from '../lib/store.svelte'
  import type { Settings } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { formatError, type FormattedError } from '../lib/errorFormat'
  import AutoCard from './AutoCard.svelte'
  import ErrorDetails from './ErrorDetails.svelte'
  import Icon from './Icon.svelte'
  import Toggle from './Toggle.svelte'

  const s = $derived(app.settings)
  const notifyOn = $derived(!!(s?.notify.enabled && s?.notify.route))
  // the switches follow the saved settings, so a save that fails says so here
  let error = $state<FormattedError | null>(null)
  function save(patch: Partial<Settings>) {
    saveSettings(patch).then(
      () => {
        error = null
      },
      (e) => {
        error = formatError(e)
      },
    )
  }
</script>

{#snippet icon()}
  <Icon name="sync" size={19} />
{/snippet}

{#if s}
  <AutoCard
    id="automations-router"
    title={t('settings.router')}
    help={t('settings.router.help')}
    on={s.account_router}
    inline
    onchange={(v) => save({ account_router: v })}
    {icon}
    attention={!!error}
  >
    {#if error}
      <div class="error">
        <ErrorDetails summary={t('common.error', { e: error.summary })} detail={error.detail} role="alert" />
      </div>
    {/if}
    {#if s.account_router}
      <div class="router-grid">
        <div class="router-item">
          <span class="glyph" aria-hidden="true"><Icon name="limits" size={15} /></span>
          <div class="copy">
            <b>{t('settings.router.page')}</b>
          </div>
          <Toggle small checked={s.router_page} label="{t('settings.router')}: {t('settings.router.page')}" onchange={(v) => save({ router_page: v })} />
        </div>
        <div class="router-item">
          <span class="glyph" aria-hidden="true"><Icon name="bell" size={15} /></span>
          <div class="copy">
            <b>{t('settings.router.notify')}</b>
            <span class="state-pill" class:active={notifyOn}>
              {t(notifyOn ? 'limits.handoff.tool.on' : s.notify.enabled ? 'common.off' : 'settings.notifyOff')}
            </span>
          </div>
          <button class="btn ghost small" onclick={() => navigate('settings:notify', { from: true })}>
            {t('settings.change')}<Icon name="chevron" size={12} />
          </button>
        </div>
      </div>
    {/if}
  </AutoCard>
{/if}

<style>
  .error {
    margin: 0 0 10px;
    color: var(--bad-ink);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .router-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }
  .router-item {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    border-radius: 12px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    min-width: 0;
  }
  .glyph {
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 8px;
    display: grid;
    place-items: center;
    background: var(--surface-hover);
    color: var(--ink-2);
  }
  .copy {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
  }
  .copy b {
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
  }
  .state-pill {
    display: inline-flex;
    align-items: center;
    padding: 2px 8px;
    border-radius: 6px;
    background: var(--surface-hover);
    color: var(--ink-3);
    font-size: 11px;
    font-weight: 500;
  }
  .state-pill.active {
    background: color-mix(in srgb, var(--good-ink) 14%, transparent);
    color: var(--good-ink);
  }
  @container main (max-width: 720px) {
    .router-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
