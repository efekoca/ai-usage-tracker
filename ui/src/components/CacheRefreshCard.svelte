<script lang="ts">
  import { app, navigate, saveSettings } from '../lib/store.svelte'
  import { api } from '../lib/api'
  import { backToSwitch } from '../lib/focus'
  import { fmtMoney, hookError, t } from '../lib/i18n.svelte'
  import { loadRefreshInfo, refresh as hook, removeRefresh } from '../lib/refresh.svelte'
  import AutoCard from './AutoCard.svelte'
  import ConsentPanel from './ConsentPanel.svelte'
  import HooksOff from './HooksOff.svelte'
  import Icon from './Icon.svelte'
  import Segmented from './Segmented.svelte'
  import Toggle from './Toggle.svelte'

  let asking = $state(false)
  let busy = $state(false)
  let error = $state('')

  $effect(() => {
    void app.tick
    loadRefreshInfo()
  })

  const s = $derived(app.settings)
  const on = $derived(!!hook.info?.installed)
  const tag = $derived(on && hook.info?.today ? t('cache.live.today', { n: hook.info.today, cost: fmtMoney(hook.info.today_usd) }) : '')

  async function enable() {
    busy = true
    error = ''
    try {
      hook.info = await api.setCacheRefresh(true)
      asking = false
    } catch (e) {
      error = String(e)
    } finally {
      busy = false
    }
  }

  async function disable() {
    busy = true
    error = ''
    try {
      await removeRefresh()
      if (app.settings) app.settings.cache_auto = false
    } catch (e) {
      error = String(e)
    } finally {
      busy = false
    }
  }

  function toggle(v: boolean) {
    if (v && !hook.info?.installed) {
      error = ''
      asking = true
    } else if (!v) {
      disable()
    }
  }
</script>

{#snippet icon()}
  <Icon name="refresh" size={19} />
{/snippet}

{#if hook.info && s}
  <AutoCard
    id="automations-cache"
    title={t('auto.cache.title')}
    help={t('auto.cache.help')}
    {tag}
    {on}
    disabled={busy}
    onchange={toggle}
    {icon}
    attention={asking || !!error || (on && !!hook.info.hooks_off)}
  >
    {#if asking}
      <ConsentPanel
        title={t('auto.cache.ask.title')}
        when={t('auto.cache.ask.when')}
        scope={t('auto.cache.ask.scope')}
        files={t('auto.cache.ask.files')}
        paths={hook.info.settings_file ? [hook.info.settings_file] : []}
        requests={t('auto.cache.ask.requests')}
        off={t('auto.cache.ask.off')}
        okLabel={t('limits.resume.ok')}
        {busy}
        error={error ? t('refresh.consent.failed', { why: hookError(error) }) : ''}
        oncancel={(e) => backToSwitch(e, () => ((asking = false), (error = '')), () => !asking)}
        onconfirm={(e) => backToSwitch(e, enable, () => !asking)}
      />
    {:else if error}
      <p class="error small" role="alert">{t('common.error', { e: hookError(error) })}</p>
    {/if}
    {#if on}<HooksOff setting={hook.info.hooks_off} />{/if}
    {#if on}
      <div class="inset">
        <div class="row option">
          <div>
            <b>{t('settings.cacheTimer.auto')}</b>
            <div class="subtle small">{t('settings.cacheTimer.auto.help')}</div>
          </div>
          <Toggle small checked={s.cache_auto} label={t('settings.cacheTimer.auto')} onchange={(v) => saveSettings({ cache_auto: v }).then(() => (error = ''), (e) => (error = String(e)))} />
        </div>
        {#if s.cache_auto}
          <div class="row option">
            <span>{t('settings.cacheTimer.lead')}</span>
            <Segmented
              label={t('settings.cacheTimer.lead')}
              value={String(s.cache_lead)}
              options={['1', '2', '5'].map((n) => ({ value: n, label: t('settings.cacheTimer.lead.n', { n }) }))}
              onchange={(v) => saveSettings({ cache_lead: Number(v) as 1 | 2 | 5 }).then(() => (error = ''), (e) => (error = String(e)))}
            />
          </div>
        {/if}
      </div>
      {#if !s.cache_timer}
        <div class="watch-note subtle small">
          <span>{t('auto.cache.timerOff')}</span>
          <button class="btn ghost small" onclick={() => navigate('settings:cache', { from: true })}>{t('auto.cache.openTimer')}</button>
        </div>
      {/if}
      <p class="note">
        <Icon name="info" size={15} />
        <span>{t('settings.cacheTimer.limit')}</span>
      </p>
    {/if}
  </AutoCard>
{/if}

<style>
  .row.option {
    grid-template-columns: minmax(0, 1fr) auto;
    font-size: 13.5px;
  }
  .row.option b {
    font-weight: 600;
  }
  .watch-note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }
  .error {
    margin: 0;
    color: var(--bad-ink);
    min-width: 0;
    overflow-wrap: anywhere;
  }
</style>
