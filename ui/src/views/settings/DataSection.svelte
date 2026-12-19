<script lang="ts">
  import { onMount } from 'svelte'
  import { ask, open } from '@tauri-apps/plugin-dialog'
  import { saveAs } from '../../lib/dialogs'
  import { app, refresh, saveSettings } from '../../lib/store.svelte'
  import { api } from '../../lib/api'
  import { fmtInt, hookError, localDate, t } from '../../lib/i18n.svelte'
  import { formatError } from '../../lib/errorFormat'
  import Toggle from '../../components/Toggle.svelte'
  import CliScripts from '../../components/CliScripts.svelte'
  import Icon from '../../components/Icon.svelte'
  import ErrorDetails from '../../components/ErrorDetails.svelte'

  let { flash, guard }: { flash: (msg: string, error?: boolean) => void; guard: (fn: () => Promise<void>) => Promise<unknown> } = $props()

  const s = $derived(app.settings!)
  let cli: { command?: string; error?: string } = $state({})

  onMount(() => {
    api.cliCommand().then((command) => (cli = { command }), (e) => (cli = { error: String(e) }))
  })

  // one dialog at a time: a second click while one is open asks nothing, and a dialog that fails says so
  let busy = $state(false)
  async function once(fn: () => Promise<void>) {
    if (busy) return
    busy = true
    await guard(fn)
    busy = false
  }
  const doBackup = () =>
    once(async () => {
      const path = await saveAs(`ai-usage-tracker-${localDate()}.db`, 'SQLite', 'db')
      if (!path) return
      await api.backup(path)
      flash(t('settings.data.done'))
    })
  const doImport = () =>
    once(async () => {
      const path = await open({ multiple: false, filters: [{ name: 'SQLite', extensions: ['db', 'sqlite'] }] })
      if (typeof path !== 'string') return
      const r = await api.importDb(path)
      const added = r.events + r.limits
      flash(added ? t('settings.data.imported', { n: fmtInt(added) }) : t('settings.data.importedNone'))
    })
  const doWipe = () =>
    once(async () => {
      if (!(await ask(t('settings.data.wipe.confirm'), { title: t('settings.data.wipe'), kind: 'warning' }))) return
      app.wipeLeft = await api.wipe()
    })
</script>

<section class="card group" id="settings-privacy">
  <h2>{t('settings.privacy')}</h2>
  <div class="item">
    <span>{t('settings.hideProjects')}</span>
    <Toggle checked={s.hide_project_names} label={t('settings.hideProjects')} onchange={(v) => guard(() => saveSettings({ hide_project_names: v }).then(refresh))} />
  </div>
  <p class="subtle small prose">{t('settings.privacy.text', { dir: app.info?.data_dir ?? '' })}</p>
  <div class="item">
    <div><span>{t('settings.network')}</span><div class="subtle small">{t('settings.network.text')}</div></div>
  </div>
</section>

<section class="card group" id="settings-data">
  <h2>{t('settings.data.section')}</h2>
  <div class="item">
    <div><span>{t('settings.data.backupLabel')}</span><div class="subtle small">{t('settings.data.backup.help')}</div></div>
    <button class="btn" disabled={busy} onclick={doBackup}><Icon name="download" size={15} />{t('settings.data.backup')}</button>
  </div>
  <div class="item">
    <div><span>{t('settings.data.importLabel')}</span><div class="subtle small">{t('settings.data.import.help')}</div></div>
    <button class="btn" disabled={busy} onclick={doImport}><Icon name="upload" size={15} />{t('settings.data.import')}</button>
  </div>
  <div class="item">
    <div><span>{t('settings.data.folderLabel')}</span><div class="subtle small path">{app.info?.data_dir}</div></div>
    <button class="btn" onclick={() => guard(() => api.openDataFolder())}><Icon name="folder" size={15} />{t('settings.data.openFolder')}</button>
  </div>
  <div class="item">
    <div class="cli">
      <span>{t('settings.cli')}</span>
      <div class="subtle small">{t('settings.cli.help')}</div>
      {#if cli.command}<CliScripts command={cli.command} platform={app.info?.platform ?? ''} />{:else if cli.error}
        {@const translated = hookError(cli.error)}
        {@const cliErr = translated === cli.error ? formatError(cli.error) : { summary: translated, detail: null }}
        <div class="cli-err">
          <ErrorDetails summary={cliErr.summary} detail={cliErr.detail} tone="subtle" />
        </div>
      {/if}
    </div>
  </div>
  <div class="item">
    <div><span class="danger-text">{t('settings.data.wipeLabel')}</span><div class="subtle small">{t('settings.data.wipe.help')}</div></div>
    <button class="btn danger" disabled={busy} onclick={doWipe}><Icon name="trash" size={15} />{t('settings.data.wipe')}</button>
  </div>
</section>

<style>
  .path {
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    overflow-wrap: anywhere;
  }
  .cli {
    flex: 1 1 auto;
    min-width: 0;
  }
  .cli-err {
    margin-top: 2px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .danger-text {
    color: var(--bad-ink);
  }
</style>
