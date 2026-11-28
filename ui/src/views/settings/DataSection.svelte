<script lang="ts">
  import { onMount } from 'svelte'
  import { ask, open } from '@tauri-apps/plugin-dialog'
  import { saveAs } from '../../lib/dialogs'
  import { accountKey, app, providerAccount, refresh, saveSettings } from '../../lib/store.svelte'
  import { api, type ProjectRow } from '../../lib/api'
  import { fmtDate, fmtInt, has, listText, localDate, t, toolLabel } from '../../lib/i18n.svelte'
  import Segmented from '../../components/Segmented.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import CliScripts from '../../components/CliScripts.svelte'
  import Icon from '../../components/Icon.svelte'
  import ReportCard from '../../components/ReportCard.svelte'

  let { flash, guard }: { flash: (msg: string) => void; guard: (fn: () => Promise<void>) => Promise<void> } = $props()

  const s = $derived(app.settings!)
  let exportFormat = $state<'csv' | 'csv_semicolon' | 'json'>('csv')
  let exportGran = $state<'events' | 'daily'>('daily')
  let cli: { command?: string; error?: string } = $state({})
  let projects: ProjectRow[] = $state([])

  onMount(() => {
    api.cliCommand().then((command) => (cli = { command }), (e) => (cli = { error: String(e) }))
    if (app.filter.projects?.length) api.projects().then((p) => (projects = p)).catch(() => {})
  })

  const periodText = $derived(
    app.period.kind === 'custom' ? `${fmtDate(app.period.from, 'medium')} – ${fmtDate(app.period.to, 'medium')}` : t(`period.${app.period.kind}`),
  )
  const filterText = $derived.by(() => {
    const parts: string[] = []
    for (const tl of app.filter.tools ?? []) parts.push(toolLabel(tl))
    for (const m of app.filter.models ?? []) parts.push(m)
    for (const id of app.filter.projects ?? []) {
      const p = projects.find((x) => x.id === id)
      parts.push(!p || p.hidden || s.hide_project_names ? `${t('projects.hidden')} #${id}` : p.name)
    }
    for (const ak of app.filter.accounts ?? []) {
      const a = app.accounts.find((x) => accountKey(x.provider, x.id) === ak)
      if (a) parts.push(providerAccount(a.provider, a.id))
    }
    return listText(parts)
  })
  const formatText = $derived(exportFormat === 'json' ? 'JSON' : exportFormat === 'csv_semicolon' ? t('settings.data.csvSemicolon') : 'CSV')
  const granText = $derived(t(exportGran === 'daily' ? 'settings.data.exportDaily' : 'settings.data.exportEvents').toLowerCase())
  const exportScope = $derived(
    filterText
      ? t('settings.data.exportScope', { period: periodText, filter: filterText, gran: granText, format: formatText })
      : t('settings.data.exportScopeAll', { period: periodText, gran: granText, format: formatText }),
  )

  async function doExport() {
    const ext = exportFormat === 'json' ? 'json' : 'csv'
    const path = await saveAs(`ai-usage-${exportGran}.${ext}`, ext.toUpperCase(), ext)
    if (!path) return
    await guard(async () => {
      const n = await api.exportData(path, $state.snapshot(app.period), $state.snapshot(app.filter), exportGran, exportFormat)
      flash(t('settings.data.exported', { n: fmtInt(n) }))
    })
  }
  async function doBackup() {
    const path = await saveAs(`ai-usage-tracker-${localDate()}.db`, 'SQLite', 'db')
    if (!path) return
    await guard(async () => {
      await api.backup(path)
      flash(t('settings.data.done'))
    })
  }
  async function doImport() {
    const path = await open({ multiple: false, filters: [{ name: 'SQLite', extensions: ['db', 'sqlite'] }] })
    if (typeof path !== 'string') return
    await guard(async () => {
      const r = await api.importDb(path)
      const added = r.events + r.limits
      flash(added ? t('settings.data.imported', { n: fmtInt(added) }) : t('settings.data.importedNone'))
    })
  }
  async function doWipe() {
    const ok = await ask(t('settings.data.wipe.confirm'), { title: t('settings.data.wipe'), kind: 'warning' })
    if (ok)
      await guard(async () => {
        app.wipeLeft = await api.wipe()
      })
  }
</script>

<section class="card group" id="settings-privacy">
  <h2>{t('settings.privacy')}</h2>
  <div class="item">
    <span>{t('settings.hideProjects')}</span>
    <Toggle checked={s.hide_project_names} label={t('settings.hideProjects')} onchange={(v) => saveSettings({ hide_project_names: v }).then(refresh)} />
  </div>
  <p class="subtle small prose">{t('settings.privacy.text', { dir: app.info?.data_dir ?? '' })}</p>
  <div class="item">
    <div><span>{t('settings.network')}</span><div class="subtle small">{t('settings.network.text')}</div></div>
    <Icon name="lock" size={16} />
  </div>
</section>

<ReportCard />

<section class="card group" id="settings-data">
  <h2>{t('settings.data.section')}</h2>
  <div class="item">
    <div>
      <span>{t('settings.data.exportLabel')}</span>
      <div class="subtle small">{exportScope}</div>
      {#if exportFormat === 'csv_semicolon'}<div class="subtle small">{t('settings.data.csvSemicolon.help')}</div>{/if}
    </div>
    <div class="row wrap">
      <Segmented label={t('settings.data.exportLabel')} bind:value={exportGran} options={[{ value: 'daily', label: t('settings.data.exportDaily') }, { value: 'events', label: t('settings.data.exportEvents') }]} />
      <Segmented label={t('settings.data.format')} bind:value={exportFormat} options={[{ value: 'csv', label: 'CSV' }, { value: 'csv_semicolon', label: t('settings.data.csvSemicolon') }, { value: 'json', label: 'JSON' }]} />
      <button class="btn" onclick={doExport}><Icon name="download" size={15} />{t('settings.data.export')}</button>
    </div>
  </div>
  <div class="item">
    <div><span>{t('settings.data.backupLabel')}</span><div class="subtle small">{t('settings.data.backup.help')}</div></div>
    <button class="btn" onclick={doBackup}><Icon name="download" size={15} />{t('settings.data.backup')}</button>
  </div>
  <div class="item">
    <div><span>{t('settings.data.importLabel')}</span><div class="subtle small">{t('settings.data.import.help')}</div></div>
    <button class="btn" onclick={doImport}><Icon name="upload" size={15} />{t('settings.data.import')}</button>
  </div>
  <div class="item">
    <div><span>{t('settings.data.folderLabel')}</span><div class="subtle small path">{app.info?.data_dir}</div></div>
    <button class="btn" onclick={() => api.openDataFolder()}><Icon name="folder" size={15} />{t('settings.data.openFolder')}</button>
  </div>
  <div class="item">
    <div class="cli">
      <span>{t('settings.cli')}</span>
      <div class="subtle small">{t('settings.cli.help')}</div>
      {#if cli.command}<CliScripts command={cli.command} platform={app.info?.platform ?? ''} />{:else if cli.error}<div class="subtle small">{has(`cap.msg.${cli.error}`) ? t(`cap.msg.${cli.error}`) : cli.error}</div>{/if}
    </div>
  </div>
  <div class="item">
    <div><span class="danger-text">{t('settings.data.wipeLabel')}</span><div class="subtle small">{t('settings.data.wipe.help')}</div></div>
    <button class="btn danger" onclick={doWipe}><Icon name="trash" size={15} />{t('settings.data.wipe')}</button>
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
  .danger-text {
    color: var(--bad-ink);
  }
</style>
