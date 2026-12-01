<script lang="ts">
  import { onMount } from 'svelte'
  import { saveAs } from '../lib/dialogs'
  import { accountKey, app, providerAccount } from '../lib/store.svelte'
  import { api, type Filter, type Period, type ProjectRow, type Tool } from '../lib/api'
  import { fmtDate, fmtInt, i18n, listText, localDate, t, toolLabel } from '../lib/i18n.svelte'
  import { lastMonthRange, lastWeekRange, periodChoice, type PeriodChoice } from '../lib/periods'
  import Segmented from './Segmented.svelte'
  import Select from './Select.svelte'
  import Icon from './Icon.svelte'

  const s = $derived(app.settings)
  // starts from the app's active period and filters; changes here stay local to the export
  let period = $state<Period>(structuredClone($state.snapshot(app.period)))
  let filter = $state<Filter>(structuredClone($state.snapshot(app.filter)))
  let exportFormat = $state<'csv' | 'csv_semicolon' | 'json'>('csv')
  let exportGran = $state<'events' | 'daily'>('daily')
  let projects = $state<ProjectRow[]>([])
  let models = $state<string[]>([])
  let busy = $state(false)
  let status = $state<{ ok: boolean; text: string } | null>(null)

  onMount(() => {
    api.projects().then((p) => (projects = p)).catch(() => {})
    api.models().then((m) => (models = m)).catch(() => {})
  })

  const PERIOD_OPTIONS: PeriodChoice[] = ['today', 'days7', 'month1', 'lastWeek', 'lastMonth', 'months3', 'months6', 'year1', 'all', 'custom']
  const choice = $derived(periodChoice(period, app.today))

  function pickPeriod(v: string) {
    const c = v as PeriodChoice
    if (c === 'lastWeek') period = { kind: 'custom', ...lastWeekRange(app.today) }
    else if (c === 'lastMonth') period = { kind: 'custom', ...lastMonthRange(app.today) }
    else if (c === 'custom') {
      const to = app.today
      const d = new Date(`${to}T12:00:00`)
      d.setDate(d.getDate() - 13)
      period = period.kind === 'custom' ? period : { kind: 'custom', from: localDate(d), to }
    } else {
      period = { kind: c }
    }
  }

  function setCustom(edge: 'from' | 'to', v: string) {
    if (!v || period.kind !== 'custom') return
    const next = { ...period, [edge]: v }
    if (next.from > next.to) {
      if (edge === 'from') next.to = v
      else next.from = v
    }
    period = next
  }

  const tools = $derived<Tool[]>(['claude_code', 'codex', 'claude_desktop', 'antigravity', 'opencode'])
  function pickTool(v: string) {
    const next = { ...filter }
    if (v) next.tools = [v as Tool]
    else delete next.tools
    filter = next
  }
  function pickProject(v: string) {
    const next = { ...filter }
    if (v) next.projects = [Number(v)]
    else delete next.projects
    filter = next
  }
  function pickModel(v: string) {
    const next = { ...filter }
    if (v) next.models = [v]
    else delete next.models
    filter = next
  }
  function clearFilters() {
    filter = {}
  }

  const hasFilters = $derived(!!(filter.tools?.length || filter.models?.length || filter.projects?.length || filter.accounts?.length || filter.clients?.length))
  const periodText = $derived(
    choice === 'lastWeek'
      ? t('period.lastWeek')
      : choice === 'lastMonth'
        ? t('period.lastMonth')
        : period.kind === 'custom'
          ? `${fmtDate(period.from, 'medium')} – ${fmtDate(period.to, 'medium')}`
          : t(`period.${period.kind}`),
  )
  const filterText = $derived.by(() => {
    const parts: string[] = []
    for (const tl of filter.tools ?? []) parts.push(toolLabel(tl))
    for (const m of filter.models ?? []) parts.push(m)
    for (const id of filter.projects ?? []) {
      const p = projects.find((x) => x.id === id)
      parts.push(!p || p.hidden || s?.hide_project_names ? `${t('projects.hidden')} #${id}` : p.name)
    }
    for (const ak of filter.accounts ?? []) {
      const a = app.accounts.find((x) => accountKey(x.provider, x.id) === ak)
      if (a) parts.push(providerAccount(a.provider, a.id))
    }
    return listText(parts)
  })
  const formatText = $derived(exportFormat === 'json' ? 'JSON' : exportFormat === 'csv_semicolon' ? t('settings.data.csvSemicolon') : 'CSV')
  const granText = $derived(t(exportGran === 'daily' ? 'settings.data.exportDaily' : 'settings.data.exportEvents').toLocaleLowerCase(i18n.lang))
  const exportScope = $derived(
    filterText
      ? t('settings.data.exportScope', { period: periodText, filter: filterText, gran: granText, format: formatText })
      : t('settings.data.exportScopeAll', { period: periodText, gran: granText, format: formatText }),
  )

  async function doExport() {
    const ext = exportFormat === 'json' ? 'json' : 'csv'
    const path = await saveAs(`ai-usage-${exportGran}.${ext}`, ext.toUpperCase(), ext)
    if (!path) return
    busy = true
    status = null
    try {
      const n = await api.exportData(path, $state.snapshot(period), $state.snapshot(filter), exportGran, exportFormat)
      status = { ok: true, text: t('settings.data.exported', { n: fmtInt(n) }) }
    } catch (e) {
      status = { ok: false, text: t('common.error', { e: String(e) }) }
    } finally {
      busy = false
    }
  }
</script>

<section class="card group" id="share-export">
  <h2><Icon name="download" size={17} /> {t('settings.data.exportLabel')}</h2>
  <p class="subtle small scope">{exportScope}</p>

  <div class="item">
    <span>{t('share.export.period')}</span>
    <div class="row wrap">
      <Select
        label={t('share.export.period')}
        value={choice}
        minWidth={150}
        options={PERIOD_OPTIONS.map((c) => ({ value: c, label: t(`period.${c}`) }))}
        onchange={pickPeriod}
      />
      {#if period.kind === 'custom'}
        <input class="field" type="date" aria-label={t('period.from')} value={period.from} max={app.today} onchange={(e) => setCustom('from', e.currentTarget.value)} />
        <input class="field" type="date" aria-label={t('period.to')} value={period.to} max={app.today} onchange={(e) => setCustom('to', e.currentTarget.value)} />
      {/if}
    </div>
  </div>

  <div class="item">
    <span>{t('common.filters')}</span>
    <div class="row wrap">
      <Select
        label={t('common.tool')}
        value={filter.tools?.length === 1 ? filter.tools[0] : ''}
        minWidth={140}
        options={[{ value: '', label: t('share.export.allTools') }, ...tools.map((tl) => ({ value: tl, label: toolLabel(tl) }))]}
        onchange={pickTool}
      />
      {#if projects.length}
        <Select
          label={t('common.project')}
          value={filter.projects?.length === 1 ? String(filter.projects[0]) : ''}
          minWidth={150}
          options={[{ value: '', label: t('share.export.allProjects') }, ...projects.map((p) => ({ value: String(p.id), label: p.hidden || s?.hide_project_names ? `${t('projects.hidden')} #${p.id}` : p.name }))]}
          onchange={pickProject}
        />
      {/if}
      {#if models.length}
        <Select
          label={t('common.model')}
          value={filter.models?.length === 1 ? filter.models[0] : ''}
          minWidth={160}
          options={[{ value: '', label: t('share.export.allModels') }, ...models.map((m) => ({ value: m, label: m }))]}
          onchange={pickModel}
        />
      {/if}
      {#if hasFilters}
        <button class="btn ghost small" onclick={clearFilters}>{t('common.clearAll')}</button>
      {/if}
    </div>
  </div>

  <div class="item">
    <span>{t('share.export.level')}</span>
    <Segmented label={t('share.export.level')} bind:value={exportGran} options={[{ value: 'daily', label: t('settings.data.exportDaily') }, { value: 'events', label: t('settings.data.exportEvents') }]} />
  </div>

  <div class="item">
    <div>
      <span>{t('settings.data.format')}</span>
      {#if exportFormat === 'csv_semicolon'}<div class="subtle small">{t('settings.data.csvSemicolon.help')}</div>{/if}
    </div>
    <Segmented label={t('settings.data.format')} bind:value={exportFormat} options={[{ value: 'csv', label: 'CSV' }, { value: 'csv_semicolon', label: t('settings.data.csvSemicolon') }, { value: 'json', label: 'JSON' }]} />
  </div>

  <div class="item foot">
    <button class="btn primary" disabled={busy} onclick={doExport}><Icon name="download" size={15} />{t('settings.data.export')}</button>
  </div>

  {#if status}
    <div class="status small" class:bad={!status.ok} role={status.ok ? 'status' : 'alert'}>
      <Icon name={status.ok ? 'check' : 'warning'} size={15} />
      <span>{status.text}</span>
    </div>
  {/if}
</section>

<style>
  .group {
    margin-bottom: 16px;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .scope {
    margin: 6px 0 8px;
  }
  .item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 12px 0;
    border-bottom: 0.5px solid var(--hairline);
    flex-wrap: wrap;
  }
  .item:last-of-type {
    border-bottom: 0;
  }
  .foot {
    justify-content: flex-end;
    padding-bottom: 2px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .wrap {
    flex-wrap: wrap;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
    color: var(--good-ink);
  }
  .status.bad {
    color: var(--bad-ink);
  }
</style>
