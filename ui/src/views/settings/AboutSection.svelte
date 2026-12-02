<script lang="ts">
  import { ask } from '@tauri-apps/plugin-dialog'
  import { app, saveSettings } from '../../lib/store.svelte'
  import { api } from '../../lib/api'
  import { fmtDateTime, fmtPct, t } from '../../lib/i18n.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import Icon from '../../components/Icon.svelte'

  let { flash }: { flash: (msg: string, error?: boolean) => void } = $props()

  const s = $derived(app.settings!)
  const upd = $derived(app.update)
  let checking = $state(false)

  async function checkNow() {
    checking = true
    try {
      app.update = await api.checkUpdate()
    } catch {
      app.update = await api.updateStatus().catch(() => app.update)
    } finally {
      checking = false
    }
  }
  let asking = $state(false)
  async function installNow(v: string) {
    if (asking) return
    asking = true
    try {
      if (await ask(t('settings.updates.confirm', { v }), { title: t('settings.updates'), kind: 'info' })) await api.installUpdate()
    } catch (e) {
      flash(String(e) === 'update_install_manual' ? t('settings.updates.manual') : t('common.error', { e: String(e) }), true)
    } finally {
      asking = false
    }
  }
</script>

<section class="card group" id="settings-updates">
  <h2>{t('settings.updates')}</h2>
  {#if upd && !upd.configured}
    <p class="subtle small prose">{t('settings.updates.notConfigured')} {t('settings.updates.version', { v: upd.current })}</p>
  {:else if upd}
    <div class="item">
      <div><span>{t('settings.updates.auto')}</span><div class="subtle small">{t('settings.updates.autoHelp')}</div></div>
      <Toggle checked={s.update_check} label={t('settings.updates.auto')} onchange={(v) => saveSettings({ update_check: v }).catch((e) => flash(t('common.error', { e: String(e) }), true))} />
    </div>
    <div class="item">
      <div>
        <span>{t('settings.updates.version', { v: upd.current })}</span>
        <div class="subtle small" role="status">
          {#if upd.installing}
            {t('settings.updates.installing', { pct: upd.total ? fmtPct((upd.downloaded / upd.total) * 100) : '…' })}
          {:else if upd.available}
            {t('settings.updates.available', { v: upd.available.version })}{#if upd.available.notes}{' '}<span class="trail">{upd.available.notes}</span>{/if}
          {:else if upd.last_error}
            {t('settings.updates.error', { e: upd.last_error })}
          {:else if upd.last_check_ms}
            {t('settings.updates.upToDate', { t: fmtDateTime(upd.last_check_ms) })}
          {:else}
            {t('settings.updates.never')}
          {/if}
        </div>
        {#if upd.installing && upd.total}
          <div class="progress" aria-hidden="true"><span style="width:{(upd.downloaded / upd.total) * 100}%"></span></div>
        {/if}
      </div>
      <div class="row">
        {#if upd.available && !upd.installing}
          <button class="btn primary" disabled={asking} onclick={() => installNow(upd.available!.version)}><Icon name="download" size={15} />{t('settings.updates.install')}</button>
        {/if}
        <button class="btn" onclick={checkNow} disabled={checking || upd.checking || upd.installing}><Icon name="refresh" size={15} />{checking || upd.checking ? t('settings.updates.checking') : t('settings.updates.check')}</button>
      </div>
    </div>
  {:else}
    <!-- the status could not be read: the check reads it again -->
    <div class="item">
      <span class="subtle small" role="status">{t('settings.updates.unread')}</span>
      <button class="btn" onclick={checkNow} disabled={checking}><Icon name="refresh" size={15} />{checking ? t('settings.updates.checking') : t('settings.updates.check')}</button>
    </div>
  {/if}
</section>

<section class="card group" id="settings-about">
  <h2>{t('settings.about.section')}</h2>
  <div class="item">
    <!-- the version once: the update card above names it when it can read it -->
    <span>{upd ? t('app.name') : t('settings.version', { v: app.info?.version ?? '' })}</span>
    <button class="btn" onclick={() => api.quit()}><Icon name="power" size={15} />{t('settings.quit')}</button>
  </div>
</section>

<style>
  .progress {
    height: 4px;
    border-radius: 2px;
    background: var(--surface-hover);
    margin-top: 6px;
    overflow: hidden;
    max-width: 320px;
  }
  .progress span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
</style>
