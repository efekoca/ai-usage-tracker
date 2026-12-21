<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window'
  import { api, on, type AppInfo, type Settings, type WidgetData } from './lib/api'
  import { applyAppearance } from './lib/store.svelte'
  import WidgetView from './components/WidgetView.svelte'

  let data = $state<WidgetData | null>(null)
  let settings = $state<Settings | null>(null)
  let info: AppInfo | null = null
  let root: HTMLElement | undefined = $state()
  let host: HTMLElement | undefined = $state()

  function apply(s: Settings) {
    // the widget can have its own theme; "system" follows the app's theme setting
    applyAppearance({ ...s, theme: s.widget.theme === 'system' ? s.theme : s.widget.theme }, info)
    document.documentElement.dataset.mica = 'false'
  }

  let gen = 0
  async function load() {
    const mine = ++gen
    try {
      const d = await api.widgetData()
      if (mine === gen) data = d
    } catch {
      /* backend busy; the next tick retries */
    }
  }
  // a hidden widget reads nothing; it reads once when shown again
  const update = () => !document.hidden && load()
  let debounceTimer: ReturnType<typeof setTimeout> | undefined
  let waitingSince = 0
  function updateSoon() {
    if (document.hidden) return
    clearTimeout(debounceTimer)
    const now = Date.now()
    waitingSince ||= now
    const at = Math.min(now + 500, waitingSince + 1500)
    debounceTimer = setTimeout(() => {
      waitingSince = 0
      update()
    }, Math.max(0, at - now))
  }
  function updateNow() {
    clearTimeout(debounceTimer)
    waitingSince = 0
    update()
  }

  let lastSize = ''
  async function fit() {
    await tick()
    if (!host || !root) return
    const r = host.getBoundingClientRect()
    const w = Math.ceil(r.width)
    const h = Math.ceil(r.height)
    const key = `${w}x${h}`
    if (w > 10 && h > 10 && key !== lastSize) {
      lastSize = key
      try {
        await getCurrentWindow().setSize(new LogicalSize(w, h))
      } catch {
        /* no window to size (the browser preview) */
      }
      // a widget anchored to a corner stays flush with it as its size changes
      if (settings?.widget.anchor) await api.placeWidget(settings.widget.anchor, false).catch(() => {})
    }
  }
  $effect(() => {
    void data
    void settings
    fit()
  })
  // when the soonest cache runs out, the next one takes its place at once
  $effect(() => {
    const at = data?.cache?.expires_ms
    if (!at) return
    const id = setTimeout(update, Math.max(0, at - Date.now()) + 500)
    return () => clearTimeout(id)
  })

  onMount(() => {
    let alive = true
    ;(async () => {
      try {
        const [i, s] = await Promise.all([api.appInfo(), api.getSettings()])
        if (!alive) return
        info = i
        settings = s
        apply(s)
        await load()
      } catch {
        /* retry on next settings-changed or timer tick */
      }
    })()
    const subs = [
      on('data-changed', updateSoon),
      on<Settings>('settings-changed', (s) => {
        settings = s
        apply(s)
        updateNow()
      }),
    ]
    const id = setInterval(updateNow, 60_000)
    document.addEventListener('visibilitychange', updateNow)
    // a web font that finishes loading late changes the size without any data change
    const ro = new ResizeObserver(() => fit())
    if (host) ro.observe(host)
    return () => {
      alive = false
      ro.disconnect()
      clearTimeout(debounceTimer)
      clearInterval(id)
      document.removeEventListener('visibilitychange', updateNow)
      subs.forEach((p) => p.then((u) => u()))
    }
  })

  let down: { x: number; y: number } | null = null
  function pointerdown(e: PointerEvent) {
    if (e.button !== 0) return
    down = { x: e.screenX, y: e.screenY }
  }
  function pointermove(e: PointerEvent) {
    if (down && Math.hypot(e.screenX - down.x, e.screenY - down.y) > 4) {
      down = null
      if (!settings?.widget.lock_position) {
        try {
          void Promise.resolve(getCurrentWindow().startDragging()).catch(() => {})
        } catch {
          /* browser preview */
        }
      }
    }
  }
  function pointerup() {
    if (down && settings?.widget.click_action !== 'none') api.openMain().catch(() => {})
    down = null
  }
  function menu(e: MouseEvent) {
    e.preventDefault()
    api.widgetMenu().catch(() => {})
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="host" bind:this={host} onpointerdown={pointerdown} onpointermove={pointermove} onpointerup={pointerup} oncontextmenu={menu}>
  {#if settings}
    <WidgetView {data} ws={settings.widget} mode={settings.limit_display} colors={settings.provider_colors} tintIcons={settings.tint_icons} accountNames={settings.account_names} bind:root />
  {/if}
</div>

<style>
  :global(html.widget),
  :global(html.widget body),
  :global(html.widget #app) {
    background: transparent !important;
    overflow: hidden;
    height: auto;
    -webkit-user-select: none;
    user-select: none;
  }
  .host {
    display: inline-block;
    line-height: 0;
  }
  .host :global(.w) {
    line-height: 1.35;
  }
</style>
