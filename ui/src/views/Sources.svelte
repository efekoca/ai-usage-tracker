<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog'
  import { app, markTint, saveSettings, type SettingsPatch } from '../lib/store.svelte'
  import { api, type ParserWarning, type Provider, type SourceId, type SourceInfo } from '../lib/api'
  import { fmtDuration, t, warningText } from '../lib/i18n.svelte'
  import Toggle from '../components/Toggle.svelte'
  import Icon from '../components/Icon.svelte'
  import BrandIcon from '../components/BrandIcon.svelte'
  import Explain from '../components/Explain.svelte'
  import CapturePanel from '../components/CapturePanel.svelte'

  let sources: SourceInfo[] = $state([])
  let warnings: ParserWarning[] = $state([])
  let now = $state(Date.now())
  let extraOpen = $state(false)
  let warnOpen = $state(false)
  // a link here (setup's "Add a folder") opens the fold
  let extraCard: HTMLElement | undefined = $state()
  $effect(() => {
    const el = extraCard
    const show = () => (extraOpen = true)
    el?.addEventListener('reveal', show)
    return () => el?.removeEventListener('reveal', show)
  })
  // "last scan 2 min ago" moves on while the page stays open
  $effect(() => {
    const id = setInterval(() => (now = Date.now()), 30_000)
    return () => clearInterval(id)
  })

  let loadFailed = $state('')
  let failed = $state('')

  const extraCount = $derived((app.settings?.extra_paths.claude_config_dirs.length ?? 0) + (app.settings?.extra_paths.codex_homes.length ?? 0))
  $effect(() => {
    if (extraCount > 0) extraOpen = true
  })

  let gen = 0
  async function load() {
    const mine = ++gen
    // the warnings are read apart: their failure or a slow read does not hold back the sources and their switches
    const results = await Promise.allSettled([
      api.detectSources().then((v) => {
        if (mine !== gen) return
        sources = v
        now = Date.now()
      }),
      api.parserWarnings().then((v) => {
        if (mine === gen) warnings = v
      }),
    ])
    if (mine !== gen) return
    const failed = results.find((x): x is PromiseRejectedResult => x.status === 'rejected')
    loadFailed = failed ? String(failed.reason) : ''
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

  // one folder dialog at a time
  let adding = false
  async function addFolder(kind: 'claude' | 'codex') {
    if (adding) return
    adding = true
    let dir: string | string[] | null
    try {
      dir = await open({ directory: true, multiple: false })
    } catch (e) {
      failed = String(e)
      return
    } finally {
      adding = false
    }
    if (typeof dir !== 'string') return
    const picked = dir
    // a folder is read only while its tool is on, so adding one turns the tool on
    const source: SourceId = kind === 'claude' ? 'claude_code' : 'codex'
    save((c) => {
      const ep = { ...c.extra_paths }
      if (kind === 'claude') ep.claude_config_dirs = [...new Set([...ep.claude_config_dirs, picked])]
      else ep.codex_homes = [...new Set([...ep.codex_homes, picked])]
      return { extra_paths: ep, enabled_sources: c.enabled_sources.includes(source) ? c.enabled_sources : [...c.enabled_sources, source] }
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

  const brandOf = (id: SourceId): Provider | 'opencode' => {
    if (id === 'claude_code' || id === 'cowork' || id === 'claude_desktop') return 'anthropic'
    if (id === 'codex' || id === 'chatgpt_desktop') return 'openai'
    if (id === 'antigravity') return 'google'
    return 'opencode'
  }
  const colorOf = (id: SourceId) => {
    const b = brandOf(id)
    return b === 'opencode' ? null : markTint(b)
  }
  const statusKind = (s: SourceInfo) => (s.cloud_only ? 'cloud' : s.found && s.supported ? 'ok' : 'off')
  const statusLabel = (s: SourceInfo) => (s.cloud_only ? t('source.cloud') : s.found ? (s.supported ? t('source.found') : t('source.unsupported')) : t('source.notFound'))
</script>

<header class="bar">
  <h1>{t('sources.title')}</h1>
  <span class="spacer"></span>
  {#if app.scan?.running}
    <span class="scan-pill">{t('sources.scanning', { done: app.scan.done, total: app.scan.total })}</span>
  {:else if app.scan?.last_scan_ms}
    <span class="scan-pill">{t('sources.lastScan', { t: fmtDuration(now - app.scan.last_scan_ms) })}</span>
  {/if}
  <button class="btn" onclick={rescan} disabled={app.scan?.running}><Icon name="refresh" size={15} />{t('sources.rescan')}</button>
</header>
<p class="subtle small help">{t('sources.help')}</p>
{#if failed || loadFailed}
  <div class="banner failed error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed || loadFailed })}</div>
{/if}

<section class="card list-card">
  <div class="card-head">
    <h2>{t('sources.logs')} <Explain text={t('sources.retention')} /></h2>
  </div>
  <div class="rows">
    {#each sources as s (s.id)}
      <div class="src-row" class:dim={!s.enabled && s.supported}>
        <span class="tile" aria-hidden="true">
          <BrandIcon provider={brandOf(s.id)} size={17} color={colorOf(s.id)} always />
        </span>
        <div class="body">
          <div class="title">
            <span class="with-help">
              <b>{t(`source.${s.id}`)}</b>
              <Explain wide label={t('sources.details')}>
                <p>{t(s.cloud_only ? `source.desc.${s.id}.cloud` : `source.desc.${s.id}`)}</p>
                {#if s.roots.length}
                  <div class="pop-paths">
                    {#each s.roots as r (r)}<code class="pop-path">{r}</code>{/each}
                  </div>
                {/if}
              </Explain>
            </span>
          </div>
          <!-- the same two lines on every row: the name, then its state, its files and where they are -->
          <div class="meta">
            <span class="badge {statusKind(s)}">{statusLabel(s)}</span>
            {#if s.file_count}<span class="count">{t('source.files', { n: s.file_count })}</span>{/if}
            {#if s.roots.length}
              <span class="path" title={s.roots.join(', ')}>{s.roots[0]}{#if s.roots.length > 1}{' '}+{s.roots.length - 1}{/if}</span>
            {:else}
              <span class="desc">{t(s.cloud_only ? `source.desc.${s.id}.cloud` : `source.desc.${s.id}`)}</span>
            {/if}
          </div>
        </div>
        {#if s.supported}
          <Toggle checked={s.enabled} label={t(`source.${s.id}`)} onchange={(v) => setEnabled(s.id, v)} />
        {/if}
      </div>
    {:else}
      {#if !loadFailed}<p class="muted small loading">{t('common.loading')}</p>{/if}
    {/each}
  </div>
</section>

<CapturePanel />

<section class="card fold-card extra-card" id="sources-extra" bind:this={extraCard}>
  <h2 class="fold-heading">
    <button type="button" class="fold-head" aria-expanded={extraOpen} aria-controls={extraOpen ? 'sources-extra-body' : undefined} onclick={() => (extraOpen = !extraOpen)}>
      <span class="tile small-tile" aria-hidden="true"><Icon name="folder" size={16} /></span>
      <span class="fold-title">
        <span>{t('sources.extra')}</span>
        {#if extraCount > 0}<span class="meta-pill">{t('sources.extra.count', { n: extraCount })}</span>{/if}
      </span>
      <span class="chev" class:up={extraOpen} aria-hidden="true"><Icon name="chevron" size={13} /></span>
    </button>
  </h2>
  {#if extraOpen}
    <div class="fold-body" id="sources-extra-body">
      {#each [['claude', t('sources.extra.claude'), app.settings?.extra_paths.claude_config_dirs ?? []], ['codex', t('sources.extra.codex'), app.settings?.extra_paths.codex_homes ?? []]] as [kind, label, dirs] (kind)}
        <div class="extra-group">
          <div class="extra-head">
            <span class="small subtle">{label}</span>
            <button class="btn small" onclick={() => addFolder(kind as 'claude' | 'codex')}><Icon name="plus" size={13} />{t('sources.addFolder')}</button>
          </div>
          {#if (dirs as string[]).length}
            <div class="extra-list">
              {#each dirs as d (d)}
                <div class="extra-row">
                  <Icon name="folder" size={14} />
                  <span class="path" title={d as string}>{d}</span>
                  <span class="spacer"></span>
                  <button class="btn ghost small icon-btn" aria-label="{t('common.remove')}: {d}" onclick={() => removeFolder(kind as 'claude' | 'codex', d as string)}><Icon name="trash" size={14} /></button>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</section>

{#if warnings.length}
  <section class="card fold-card warn-card">
    <h2 class="fold-heading">
      <button type="button" class="fold-head" aria-expanded={warnOpen} aria-controls={warnOpen ? 'sources-warnings-body' : undefined} onclick={() => (warnOpen = !warnOpen)}>
        <span class="tile small-tile warn-tile" aria-hidden="true"><Icon name="warning" size={16} /></span>
        <span class="fold-title">
          <span>{t('sources.warnings')}</span>
          <span class="badge warn">{warnings.length}</span>
        </span>
        <span class="chev" class:up={warnOpen} aria-hidden="true"><Icon name="chevron" size={13} /></span>
      </button>
    </h2>
    {#if warnOpen}
      <div class="fold-body" id="sources-warnings-body">
        <p class="subtle small warn-help">{t('sources.warnings.help')}</p>
        <div class="extra-list">
          {#each warnings.slice(0, 20) as w, i (i)}
            <div class="extra-row warn-row">
              <span class="path" title={w.path}>{w.path}</span>
              <span class="spacer"></span>
              <span class="subtle small">{warningText(w.last)} ({w.count})</span>
            </div>
          {/each}
        </div>
        {#if warnings.length > 20}<p class="subtle small warn-help">{t('sources.warnings.more', { n: warnings.length - 20 })}</p>{/if}
      </div>
    {/if}
  </section>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 16px 0 8px;
  }
  .spacer {
    flex: 1;
  }
  /* the same shape as the scan button beside it, without its stronger edge and shadow, so it reads as a status and not a control */
  .scan-pill {
    display: inline-flex;
    align-items: center;
    box-sizing: border-box;
    height: 30px;
    padding: 0 12px;
    border-radius: 8px;
    background: var(--surface);
    border: 0.5px solid var(--hairline);
    color: var(--ink-3);
    font-size: 12.5px;
    white-space: nowrap;
  }
  .help {
    margin: 0 0 16px;
  }
  section,
  .failed {
    margin-bottom: 16px;
  }
  .list-card {
    padding: 18px 20px 8px;
  }
  .card-head {
    margin-bottom: 8px;
  }
  .card-head h2 {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .rows {
    display: flex;
    flex-direction: column;
  }
  .src-row {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 13px 0;
    border-top: 0.5px solid var(--hairline);
  }
  .src-row:first-child {
    border-top: 0;
  }
  .tile {
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    display: grid;
    place-items: center;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink);
  }
  .src-row.dim .tile {
    color: var(--ink-3);
  }
  .small-tile {
    width: 32px;
    height: 32px;
    border-radius: 9px;
    color: var(--ink-2);
  }
  .warn-tile {
    color: var(--warn-ink);
  }
  .body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .title {
    display: flex;
    align-items: center;
    gap: 7px;
    flex-wrap: wrap;
  }
  .title b {
    font-size: 14px;
    font-weight: 600;
  }
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 8px;
    border-radius: 6px;
    font-size: 11.5px;
    font-weight: 500;
    background: var(--surface-2);
    color: var(--ink-2);
  }
  .badge.ok {
    background: color-mix(in srgb, var(--good-ink) 14%, transparent);
    color: var(--good-ink);
  }
  .badge.warn {
    background: color-mix(in srgb, var(--serious) 16%, transparent);
    color: var(--warn-ink);
  }
  .badge.off {
    color: var(--ink-3);
  }
  .meta-pill {
    padding: 1px 7px;
    font-weight: 400;
    border-radius: 6px;
    background: var(--surface-hover);
    color: var(--ink-3);
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    font-size: 12px;
    color: var(--ink-3);
  }
  .meta .badge,
  .count {
    flex: none;
  }
  .count {
    font-variant-numeric: tabular-nums;
  }
  .meta .path,
  .desc {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
  .pop-paths {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 8px;
  }
  .pop-path {
    display: block;
    padding: 4px 8px;
    border-radius: 6px;
    background: var(--surface-2);
    color: var(--ink-2);
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 11px;
    word-break: break-all;
  }
  .fold-card {
    padding: 0;
    overflow: hidden;
  }
  .fold-heading {
    margin: 0;
    font-size: 14.5px;
    font-weight: 600;
  }
  .fold-head {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 14px 18px;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    transition: background var(--dur) var(--ease);
  }
  .fold-head:hover {
    background: var(--surface-hover);
  }
  .fold-title {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .chev {
    display: inline-flex;
    color: var(--ink-3);
    transform: rotate(90deg);
    transition: transform var(--dur) var(--ease);
  }
  .chev.up {
    transform: rotate(-90deg);
  }
  .fold-body {
    padding: 0 18px 16px;
    border-top: 0.5px solid var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .extra-group {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 12px;
  }
  .extra-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .extra-list {
    border-radius: 10px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    overflow: hidden;
  }
  .extra-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border-top: 0.5px solid var(--hairline);
    color: var(--ink-2);
  }
  .extra-row:first-child {
    border-top: 0;
  }
  .warn-row {
    flex-wrap: wrap;
  }
  .warn-help {
    margin: 12px 0 0;
  }
  .loading {
    margin: 0;
    padding: 12px 0;
  }
  .icon-btn {
    width: 26px;
    height: 26px;
    padding: 0;
    justify-content: center;
  }
</style>
