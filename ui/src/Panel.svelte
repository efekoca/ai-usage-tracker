<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window'
  import { api, on, type AppInfo, type PanelData, type ScanStatus, type Settings } from './lib/api'
  import { applyAppearance } from './lib/store.svelte'
  import { page } from './lib/page.svelte'
  import { fmtClock, t } from './lib/i18n.svelte'
  import PanelGrid from './components/panel/PanelGrid.svelte'
  import Icon from './components/Icon.svelte'

  let data = $state<PanelData | null>(null)
  let settings = $state<Settings | null>(null)
  let info = $state<AppInfo | null>(null)
  let failed = $state('')
  let host: HTMLElement | undefined = $state()
  let now = $state(Date.now())
  let loadedAt = $state(Date.now())

  // the system's glass on macOS and Windows 11; a plain surface elsewhere
  const material = $derived(info?.platform === 'macos' || info?.supports_mica ? 'native' : 'solid')

  function apply(s: Settings) {
    applyAppearance(s, info)
    document.documentElement.dataset.mica = 'false'
  }

  let gen = 0
  let scanEpoch = 0
  let scanEnded = false
  let lastScanEndedMs: number | null = null
  async function load() {
    const mine = ++gen
    const startEpoch = scanEpoch
    try {
      const d = await api.panelData()
      if (mine === gen) {
        if (scanEnded && scanEpoch > startEpoch && d.scanning) {
          const last = Math.max(d.last_scan_ms ?? 0, lastScanEndedMs ?? 0)
          data = { ...d, scanning: false, last_scan_ms: last || d.last_scan_ms }
        } else {
          data = d
        }
        now = loadedAt = Date.now()
      }
    } catch {
      /* backend busy; the next refresh retries */
    }
  }

  let lastSize = ''
  // the panel grows with its modules up to the screen's height; what does not fit scrolls
  let maxH = $state(0)
  async function fit() {
    if (window.screen?.availHeight) maxH = window.screen.availHeight - 40
    await tick()
    if (!host) return
    const r = host.getBoundingClientRect()
    const key = `${Math.ceil(r.width)}x${Math.ceil(r.height)}`
    if (r.width > 10 && r.height > 10 && key !== lastSize) {
      lastSize = key
      try {
        await getCurrentWindow().setSize(new LogicalSize(Math.ceil(r.width), Math.ceil(r.height)))
      } catch {
        /* no window to size (the browser preview) */
      }
    }
  }
  $effect(() => {
    void data
    void settings?.panel.modules
    void failed
    fit()
  })

  // a scan with nothing new ends in a moment, after the worker's short wait: the button spins from
  // the click until the scan is over, at least long enough to be seen, then shows it is done
  let busy = $state(false)
  let done = $state(false)
  let minUntil = 0
  let timers: ReturnType<typeof setTimeout>[] = []
  function rescan() {
    timers.forEach(clearTimeout)
    busy = true
    done = false
    minUntil = Date.now() + 900
    // a refused or silent scan stops the spinner without the check mark
    timers = [setTimeout(() => finished(false), 20_000)]
    api.panelAction('rescan').catch(() => finished(false))
  }
  function finished(ok = true) {
    if (!busy) return
    timers.forEach(clearTimeout)
    timers = [
      setTimeout(() => {
        busy = false
        done = ok
        if (ok) timers.push(setTimeout(() => (done = false), 1600))
      }, Math.max(0, minUntil - Date.now())),
    ]
  }
  const view = $derived(data ? { ...data, scanning: data.scanning || busy } : null)

  // a hidden panel reads nothing and its clock stands still; opening it reads at once (focus)
  const update = () => page.visible && load()
  let debounceTimer: ReturnType<typeof setTimeout> | undefined
  let waitingSince = 0
  function updateSoon() {
    if (!page.visible) return
    clearTimeout(debounceTimer)
    const ts = Date.now()
    waitingSince ||= ts
    const at = Math.min(ts + 500, waitingSince + 1500)
    debounceTimer = setTimeout(() => {
      waitingSince = 0
      update()
    }, Math.max(0, at - ts))
  }
  function updateNow() {
    clearTimeout(debounceTimer)
    waitingSince = 0
    update()
  }
  $effect(() => {
    if (!page.visible) return
    now = Date.now()
    const clock = setInterval(() => (now = Date.now()), 15_000)
    return () => clearInterval(clock)
  })
  // advance `now` right when the soonest active cache expires so PanelGrid shrinks its row span in sync
  $effect(() => {
    if (!page.visible || !data?.caches.length) return
    const next = data.caches.map((c) => c.expires_ms).filter((t) => t > now).sort((a, b) => a - b)[0]
    if (!next) return
    const id = setTimeout(() => (now = Date.now()), Math.max(0, next - Date.now()) + 50)
    return () => clearTimeout(id)
  })

  const act = (a: string) => (a === 'rescan' ? rescan() : api.panelAction(a).catch(() => {}))

  onMount(() => {
    let alive = true
    ;(async () => {
      try {
        const [i, s] = await Promise.all([api.appInfo(), api.getSettings()])
        if (!alive) return
        info = i
        settings = s
        failed = ''
        apply(s)
        await load()
      } catch (e) {
        if (alive) failed = String(e)
      }
    })()
    const subs = [
      on('data-changed', updateSoon),
      on('scan-progress', () => {
        scanEpoch++
        scanEnded = false
        if (data && !data.scanning) data = { ...data, scanning: true }
      }),
      // a scan that could not read some files, or not open the archive, ends without the check mark
      on<ScanStatus>('scan-finished', (s) => {
        scanEpoch++
        scanEnded = true
        if (s?.last_scan_ms != null) lastScanEndedMs = s.last_scan_ms
        if (data) {
          data = { ...data, scanning: false, last_scan_ms: s?.last_scan_ms ?? data.last_scan_ms }
        } else {
          updateNow()
        }
        finished(!s?.errors)
      }),
      on('update-status', updateNow),
      on<Settings>('settings-changed', (s) => {
        settings = s
        failed = ''
        apply(s)
        updateNow()
      }),
    ]
    // opened again: show fresh values at once
    const focus = () => {
      clearTimeout(debounceTimer)
      waitingSince = 0
      load()
    }
    window.addEventListener('focus', focus)
    const keys = (e: KeyboardEvent) => e.key === 'Escape' && act('close')
    window.addEventListener('keydown', keys)
    const refresh = setInterval(() => document.hasFocus() && load(), 60_000)
    const ro = new ResizeObserver(() => fit())
    if (host) ro.observe(host)
    return () => {
      alive = false
      ro.disconnect()
      clearTimeout(debounceTimer)
      timers.forEach(clearTimeout)
      clearInterval(refresh)
      window.removeEventListener('focus', focus)
      window.removeEventListener('keydown', keys)
      subs.forEach((p) => p.then((u) => u()))
    }
  })
</script>

<div class="host" bind:this={host} data-material={material}>
  {#if settings}
    <section class="cc" aria-label={t('panel.label')} style:max-height={maxH > 200 ? `${maxH}px` : undefined}>
      {#if data?.update}
        <button class="update" onclick={() => act('update')}>
          <span class="dot"><Icon name="download" size={14} /></span>
          <span class="grow">{t('panel.update', { v: data.update })}</span>
          <span class="go">{t('panel.update.install')}</span>
        </button>
      {/if}
      {#each data?.signed_out ?? [] as p (p)}
        <button class="notice" onclick={() => act('limits')}>
          <span class="dot"><Icon name="warning" size={14} /></span>
          <span class="grow">{t(`panel.signedOut.${p}`)}</span>
          <Icon name="chevron" size={12} />
        </button>
      {/each}
      {#if settings.panel.modules.length}
        <PanelGrid modules={settings.panel.modules} data={view} {settings} {now} scanned={done} onaction={act} />
      {:else}
        <p class="empty">{t(info?.platform === 'macos' ? 'panel.empty' : 'panel.empty.taskbar')}</p>
      {/if}
      <footer>
        <span class="when">{data ? t('widget.updated', { t: fmtClock(loadedAt) }) : ''}</span>
      </footer>
    </section>
  {:else if failed}
    <section class="cc" aria-label={t('panel.label')} style:max-height={maxH > 200 ? `${maxH}px` : undefined}>
      <p class="empty err" role="alert">{t('common.error', { e: failed })}</p>
    </section>
  {/if}
</div>

<style>
  :global(html.panel),
  :global(html.panel body),
  :global(html.panel #app) {
    background: transparent !important;
    overflow: hidden;
    height: auto;
    -webkit-user-select: none;
    user-select: none;
    cursor: default;
  }
  .host {
    display: inline-block;
  }
  .cc {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 304px;
    padding: 12px;
    overflow-y: auto;
    /* the tiles fill the width exactly, so a classic scrollbar would squeeze them; the wheel still scrolls */
    scrollbar-width: none;
  }
  .cc::-webkit-scrollbar {
    display: none;
  }
  .cc > :global(*) {
    flex-shrink: 0;
  }
  .host[data-material='solid'] .cc {
    --cc-tile: var(--surface);
    --cc-tile-hover: var(--surface);
    border-radius: 16px;
    border: 0.5px solid var(--hairline-strong);
    background: var(--window);
  }
  .update {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 44px;
    padding: 0 8px 0 10px;
    border: 0;
    border-radius: 14px;
    background: var(--accent);
    color: var(--accent-ink);
    font: inherit;
    font-size: 12.5px;
    font-weight: 600;
    text-align: left;
  }
  .update:hover {
    background: var(--accent-hover);
  }
  .update .dot {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--accent-ink) 20%, transparent);
  }
  .update .go {
    padding: 5px 10px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent-ink) 20%, transparent);
  }
  .grow {
    flex: 1;
  }
  .notice {
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 40px;
    padding: 7px 10px;
    border: 0.5px solid color-mix(in srgb, var(--warning) 40%, transparent);
    border-radius: 14px;
    background: color-mix(in srgb, var(--warning) 14%, var(--cc-tile));
    color: var(--ink);
    font: inherit;
    font-size: 11.5px;
    line-height: 1.3;
    text-align: left;
  }
  .notice:hover {
    background: color-mix(in srgb, var(--warning) 22%, var(--cc-tile));
  }
  .notice .dot {
    display: grid;
    place-items: center;
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--warning) 30%, transparent);
  }
  .notice:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .empty {
    margin: 0;
    padding: 22px 12px;
    border-radius: 18px;
    background: var(--cc-tile);
    color: var(--ink-2);
    font-size: 12.5px;
    text-align: center;
  }
  .empty.err {
    color: var(--bad-ink);
  }
  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 0 2px;
  }
  .when {
    font-size: 11px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }
  .update:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
