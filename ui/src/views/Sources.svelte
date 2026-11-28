<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog'
  import { app, saveSettings, type SettingsPatch } from '../lib/store.svelte'
  import { api, type ParserWarning, type SourceId, type SourceInfo } from '../lib/api'
  import { fmtDuration, t, warningText } from '../lib/i18n.svelte'
  import Toggle from '../components/Toggle.svelte'
  import Icon from '../components/Icon.svelte'
  import Explain from '../components/Explain.svelte'
  import CapturePanel from '../components/CapturePanel.svelte'

  let sources: SourceInfo[] = $state([])
  let warnings: ParserWarning[] = $state([])
  let now = $state(Date.now())

  let loadFailed = $state('')
  let failed = $state('')

  const extraCount = $derived((app.settings?.extra_paths.claude_config_dirs.length ?? 0) + (app.settings?.extra_paths.codex_homes.length ?? 0))

  let gen = 0
  async function load() {
    const mine = ++gen
    try {
      const [s, w] = await Promise.all([api.detectSources(), api.parserWarnings()])
      if (mine !== gen) return
      sources = s
      warnings = w
      now = Date.now()
      loadFailed = ''
    } catch (e) {
      if (mine === gen) loadFailed = String(e)
    }
  }
  $effect(() => {
    void app.tick
    void app.scan?.last_scan_ms
    load()
    return () => gen++
  })

  async function save(patch: SettingsPatch) {
    try {
      await saveSettings(patch)
      failed = ''
    } catch (e) {
      failed = String(e)
      return
    }
    load()
  }
  function rescan() {
    api.rescan().then(
      () => (failed = ''),
      (e) => (failed = String(e)),
    )
  }

  function setEnabled(id: SourceId, on: boolean) {
    save((c) => {
      const cur = new Set(c.enabled_sources)
      if (on) cur.add(id)
      else cur.delete(id)
      return { enabled_sources: [...cur] }
    })
  }

  async function addFolder(kind: 'claude' | 'codex') {
    const dir = await open({ directory: true, multiple: false })
    if (typeof dir !== 'string') return
    save((c) => {
      const ep = { ...c.extra_paths }
      if (kind === 'claude') ep.claude_config_dirs = [...new Set([...ep.claude_config_dirs, dir])]
      else ep.codex_homes = [...new Set([...ep.codex_homes, dir])]
      return { extra_paths: ep }
    })
  }
  function removeFolder(kind: 'claude' | 'codex', dir: string) {
    save((c) => {
      const ep = { ...c.extra_paths }
      if (kind === 'claude') ep.claude_config_dirs = ep.claude_config_dirs.filter((d) => d !== dir)
      else ep.codex_homes = ep.codex_homes.filter((d) => d !== dir)
      return { extra_paths: ep }
    })
  }
</script>

<header class="bar">
  <h1>{t('sources.title')}</h1>
  <span class="spacer"></span>
  {#if app.scan?.running}
    <span class="muted small">{t('sources.scanning', { done: app.scan.done, total: app.scan.total })}</span>
  {:else if app.scan?.last_scan_ms}
    <span class="muted small">{t('sources.lastScan', { t: fmtDuration(now - app.scan.last_scan_ms) })}</span>
  {/if}
  <button class="btn" onclick={rescan} disabled={app.scan?.running}><Icon name="refresh" size={15} />{t('sources.rescan')}</button>
</header>
<p class="subtle small help icon-text"><Icon name="lock" size={13} /> {t('sources.help')}</p>
{#if failed || loadFailed}
  <div class="banner failed error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed || loadFailed })}</div>
{/if}

<section class="card list-card">
  <div class="card-head">
    <h2>{t('sources.logs')} <Explain text={t('sources.retention')} /></h2>
  </div>
  {#each sources as s (s.id)}
    <div class="list-row src">
      <div class="state" class:found={s.found && !s.cloud_only} aria-hidden="true"><Icon name={s.cloud_only ? 'info' : s.found ? 'check' : 'close'} size={14} /></div>
      <div class="body">
        <div class="title">
          <b>{t(`source.${s.id}`)}</b>
          <span class="tag">{s.cloud_only ? t('source.cloud') : s.found ? (s.supported ? t('source.found') : t('source.unsupported')) : t('source.notFound')}</span>
          {#if s.file_count}<span class="subtle small">{t('source.files', { n: s.file_count })}</span>{/if}
        </div>
        <details class="src-details">
          <summary>{t('sources.details')}</summary>
          <div class="details-body">
            <p class="subtle small">{t(s.cloud_only ? `source.desc.${s.id}.cloud` : `source.desc.${s.id}`)}</p>
            {#each s.roots as r (r)}<div class="path small">{r}</div>{/each}
          </div>
        </details>
      </div>
      {#if s.supported}
        <Toggle checked={s.enabled} label={t(`source.${s.id}`)} onchange={(v) => setEnabled(s.id, v)} />
      {/if}
    </div>
  {/each}
</section>

<details class="card group extra-card" open={extraCount > 0}>
  <summary>
    <h2>{t('sources.extra')}</h2>
    {#if extraCount > 0}<span class="tag">{t('sources.extra.count', { n: extraCount })}</span>{/if}
  </summary>
  {#each [['claude', t('sources.extra.claude'), app.settings?.extra_paths.claude_config_dirs ?? []], ['codex', t('sources.extra.codex'), app.settings?.extra_paths.codex_homes ?? []]] as [kind, label, dirs] (kind)}
    <div class="extra">
      <div class="row">
        <span class="muted">{label}</span>
        <span class="spacer"></span>
        <button class="btn" onclick={() => addFolder(kind as 'claude' | 'codex')}><Icon name="plus" size={14} />{t('sources.addFolder')}</button>
      </div>
      {#each dirs as d (d)}
        <div class="list-row">
          <Icon name="folder" size={15} /><span class="path">{d}</span><span class="spacer"></span>
          <button class="btn ghost" aria-label="{t('common.remove')}: {d}" onclick={() => removeFolder(kind as 'claude' | 'codex', d as string)}><Icon name="trash" size={15} /></button>
        </div>
      {/each}
    </div>
  {/each}
</details>

{#if warnings.length}
  <details class="card group warn-card">
    <summary>
      <h2><Icon name="warning" size={16} /> {t('sources.warnings')}</h2>
      <span class="tag">{warnings.length}</span>
    </summary>
    <p class="subtle small help warn-help">{t('sources.warnings.help')}</p>
    {#each warnings.slice(0, 20) as w, i (i)}
      <div class="list-row warn">
        <span class="path small">{w.path}</span>
        <span class="spacer"></span>
        <span class="subtle small">{warningText(w.last)} ({w.count})</span>
      </div>
    {/each}
  </details>
{/if}

<CapturePanel />

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 16px 0 8px;
  }
  .spacer {
    flex: 1;
  }
  .help {
    display: flex;
    gap: 6px;
    margin-bottom: 14px;
    max-width: 760px;
  }
  section,
  .group,
  .failed {
    margin-bottom: 16px;
  }
  .list-card {
    padding: 14px 20px 6px;
  }
  .card-head {
    margin-bottom: 4px;
  }
  .src {
    align-items: flex-start;
    padding: 11px 0;
  }
  .state {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--surface-hover);
    color: var(--ink-3);
    margin-top: 1px;
  }
  .state.found {
    color: var(--good-ink);
  }
  .body {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .title {
    display: flex;
    gap: 8px;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .tag {
    font-size: 11.5px;
    color: var(--ink-2);
    background: var(--surface-hover);
    padding: 1px 7px;
    border-radius: 6px;
  }
  .src-details summary {
    cursor: pointer;
    font-size: 12px;
    color: var(--ink-3);
    user-select: none;
    list-style: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .src-details summary::-webkit-details-marker {
    display: none;
  }
  .src-details summary::before {
    content: '▸';
    font-size: 10px;
    transition: transform var(--dur) var(--ease);
  }
  .src-details[open] summary::before {
    transform: rotate(90deg);
  }
  .src-details summary:hover {
    color: var(--ink-2);
  }
  .details-body {
    margin-top: 6px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .group summary {
    cursor: pointer;
    list-style: none;
    display: flex;
    align-items: center;
    gap: 10px;
    user-select: none;
  }
  .group summary::-webkit-details-marker {
    display: none;
  }
  .group summary::after {
    content: '▸';
    margin-left: auto;
    color: var(--ink-3);
    transition: transform var(--dur) var(--ease);
  }
  .group[open] summary::after {
    transform: rotate(90deg);
  }
  .warn-help {
    margin-top: 10px;
  }
  .path {
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 11.5px;
    color: var(--ink-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .extra {
    margin-top: 12px;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
