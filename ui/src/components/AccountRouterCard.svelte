<script lang="ts">
  import { app, navigate, saveSettings } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import AutoCard from './AutoCard.svelte'
  import Icon from './Icon.svelte'
  import Toggle from './Toggle.svelte'

  const s = $derived(app.settings)
  const notifyOn = $derived(!!(s?.notify.enabled && s?.notify.route))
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
    onchange={(v) => saveSettings({ account_router: v })}
    {icon}
  >
    {#if s.account_router}
      <div class="inset">
        <div class="row option">
          <span>{t('settings.router.page')}</span>
          <Toggle small checked={s.router_page} label="{t('settings.router')}: {t('settings.router.page')}" onchange={(v) => saveSettings({ router_page: v })} />
        </div>
        <div class="row option">
          <div>
            <span>{t('settings.router.notify')}</span>
            <div class="subtle small">{t(notifyOn ? 'limits.handoff.tool.on' : s.notify.enabled ? 'common.off' : 'settings.notifyOff')}</div>
          </div>
          <button class="btn ghost small" onclick={() => navigate('settings:notify', { from: true })}>{t('settings.change')}</button>
        </div>
      </div>
    {/if}
  </AutoCard>
{/if}

<style>
  .row.option {
    grid-template-columns: minmax(0, 1fr) auto;
    font-size: 13.5px;
  }
</style>
