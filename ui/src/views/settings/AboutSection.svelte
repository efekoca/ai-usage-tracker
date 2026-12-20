<script lang="ts">
  import { ask } from '@tauri-apps/plugin-dialog'
  import { app, saveSettings } from '../../lib/store.svelte'
  import { api } from '../../lib/api'
  import { fmtDateTime, fmtPct, t } from '../../lib/i18n.svelte'
  import { formatError } from '../../lib/errorFormat'
  import Toggle from '../../components/Toggle.svelte'
  import Icon from '../../components/Icon.svelte'
  import ErrorDetails from '../../components/ErrorDetails.svelte'

  let { flash }: { flash: (msg: string, error?: boolean, detail?: string | null) => void } = $props()

  const s = $derived(app.settings!)
  const upd = $derived(app.update)
  const updateErr = $derived(upd?.last_error ? formatError(upd.last_error) : null)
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
      const err = formatError(e)
      flash(String(e) === 'update_install_manual' ? err.summary : t('common.error', { e: err.summary }), true, err.detail)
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
      <Toggle
        checked={s.update_check}
        label={t('settings.updates.auto')}
        onchange={(v) =>
          saveSettings({ update_check: v }).catch((e) => {
            const err = formatError(e)
            flash(t('common.error', { e: err.summary }), true, err.detail)
          })}
      />
    </div>
    <div class="item">
      <div class="update-copy">
        <span>{t('settings.updates.version', { v: upd.current })}</span>
        {#if upd.installing}
          <div class="subtle small status-line" role="status">
            {t('settings.updates.installing', { pct: upd.total ? fmtPct((upd.downloaded / upd.total) * 100) : '…' })}
          </div>
        {:else if upd.available}
          <div class="subtle small status-line" role="status">
            {t('settings.updates.available', { v: upd.available.version })}{#if upd.available.notes}{' '}<span class="trail">{upd.available.notes}</span>{/if}
          </div>
          {#if updateErr}
            <div class="err-wrap">
              <ErrorDetails summary={t('settings.updates.error', { e: updateErr.summary })} detail={updateErr.detail} role="alert" />
            </div>
          {/if}
        {:else if updateErr}
          <div class="err-wrap">
            <ErrorDetails summary={t('settings.updates.error', { e: updateErr.summary })} detail={updateErr.detail} role="alert" />
          </div>
        {:else if upd.last_check_ms}
          <div class="subtle small status-line" role="status">
            {t('settings.updates.upToDate', { t: fmtDateTime(upd.last_check_ms) })}
          </div>
        {:else}
          <div class="subtle small status-line" role="status">
            {t('settings.updates.never')}
          </div>
        {/if}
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
    <button class="btn" onclick={() => Promise.resolve(api.quit()).catch(() => {})}><Icon name="power" size={15} />{t('settings.quit')}</button>
  </div>
</section>

<style>
  .update-copy {
    flex: 1 1 auto;
    min-width: 0;
  }
  .status-line {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .err-wrap {
    margin-top: 2px;
    min-width: 0;
  }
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
