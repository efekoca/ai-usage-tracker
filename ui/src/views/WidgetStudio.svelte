<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from 'svelte'
  import { ask } from '@tauri-apps/plugin-dialog'
  import { accountName, app, latest, navigate, saveSettings } from '../lib/store.svelte'
  import { api, on, PROVIDERS, type AntigravityPool, type HotkeyStatus, type Provider, type WidgetData, type WidgetItemKind, type WidgetSettings } from '../lib/api'
  import { fmtPct, searchKey, t } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Select from '../components/Select.svelte'
  import Toggle from '../components/Toggle.svelte'
  import ColorPick from '../components/ColorPick.svelte'
  import Icon from '../components/Icon.svelte'
  import WidgetView from '../components/WidgetView.svelte'
  import { cacheShown } from '../lib/caches'

  let { embedded = false }: { embedded?: boolean } = $props()

  // Windows sees a full-screen program; macOS lets the widget join one only with show_in_dock off
  const behaviorKeys = $derived(
    app.info?.platform === 'windows' || (app.info?.platform === 'macos' && app.settings?.show_in_dock === false)
      ? (['visible', 'always_on_top', 'lock_position', 'auto_hide_fullscreen'] as const)
      : (['visible', 'always_on_top', 'lock_position'] as const),
  )

  let ws = $state<WidgetSettings>($state.snapshot(app.settings!.widget) as WidgetSettings)
  let data = $state<WidgetData | null>(null)
  let backdrop: 'light' | 'dark' | 'photo' = $state('photo')
  // a wide widget (single line, large scale) is shrunk to fit the preview instead of being cut off
  let stageW = $state(0)
  let natW = $state(0)
  let natH = $state(0)
  const fit = $derived(natW && stageW ? Math.min(1, (stageW - 56) / natW) : 1)

  let fonts = $state<string[]>([])
  let fontQuery = $state('')
  const DEFAULT_HOTKEY = 'Ctrl+Alt+Shift+W'
  let hk: HotkeyStatus | null = $state(null)
  let recording = $state(false)
  let hkError = $state('')
  const NAMED: Record<string, string> = {
    Space: 'Space', ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right', Home: 'Home', End: 'End',
    PageUp: 'PageUp', PageDown: 'PageDown', Insert: 'Insert', Delete: 'Delete', Backquote: 'Backquote', Minus: 'Minus',
    Equal: 'Equal', BracketLeft: 'BracketLeft', BracketRight: 'BracketRight', Backslash: 'Backslash', Semicolon: 'Semicolon',
    Quote: 'Quote', Comma: 'Comma', Period: 'Period', Slash: 'Slash', Pause: 'Pause', PrintScreen: 'PrintScreen',
  }
  function keyName(code: string): string | null {
    if (/^Key[A-Z]$/.test(code)) return code.slice(3)
    if (/^Digit\d$/.test(code)) return code.slice(5)
    if (/^F([1-9]|1\d|2[0-4])$/.test(code)) return code
    if (/^Numpad\d$/.test(code)) return code
    return NAMED[code] ?? null
  }
  const needsModifier = () =>
    t(app.info?.platform === 'macos' ? 'settings.hotkey.err.hotkey_needs_modifier.mac' : app.info?.platform === 'windows' ? 'settings.hotkey.err.hotkey_needs_modifier' : 'settings.hotkey.err.hotkey_needs_modifier.linux')
  const MAC_KEYS: Record<string, string> = { Ctrl: '⌃', Alt: '⌥', Shift: '⇧', Super: '⌘', Up: '↑', Down: '↓', Left: '←', Right: '→' }
  const MAC_ORDER = ['Ctrl', 'Alt', 'Shift', 'Super']
  const keycaps = (v: string) => {
    const parts = v.split('+')
    if (app.info?.platform === 'windows') return parts.map((k) => (k === 'Super' ? 'Win' : k))
    if (app.info?.platform !== 'macos') return parts
    const rank = (k: string) => (MAC_ORDER.includes(k) ? MAC_ORDER.indexOf(k) : MAC_ORDER.length)
    return [...parts].sort((a, b) => rank(a) - rank(b)).map((k) => MAC_KEYS[k] ?? k)
  }
  let changeBtn: HTMLButtonElement | undefined = $state()
  // the recorder, Clear or Default goes away once used: the focus goes to Change instead of the page
  async function stopRecording() {
    const had = document.activeElement
    recording = false
    await tick()
    if (had && !had.isConnected) changeBtn?.focus()
  }
  function onRecordKey(e: KeyboardEvent) {
    // Tab is no shortcut key, so it moves on as anywhere else
    if (e.key === 'Tab') return
    e.preventDefault()
    e.stopPropagation()
    const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Super'].filter(Boolean) as string[]
    if (e.key === 'Escape' && mods.length === 0) {
      hkError = ''
      stopRecording()
      return
    }
    if (['Control', 'Alt', 'Shift', 'Meta', 'AltGraph'].includes(e.key)) return
    const key = keyName(e.code)
    if (!key) return
    if (mods.length === 0) {
      hkError = needsModifier()
      return
    }
    setHotkey([...mods, key].join('+'))
  }
  async function setHotkey(v: string) {
    try {
      hk = await api.setHotkey(v)
      ws.hotkey = hk.hotkey
      if (app.settings) app.settings = { ...app.settings, widget: { ...app.settings.widget, hotkey: hk.hotkey } }
      hkError = ''
      stopRecording()
    } catch (e) {
      hkError = String(e) === 'hotkey_needs_modifier' ? needsModifier() : t(String(e) === 'hotkey_unknown_key' ? 'settings.hotkey.err.unknown' : 'settings.hotkey.err.taken')
    }
  }
  onMount(() => {
    api.listFonts().then((f) => (fonts = f)).catch(() => {})
    api.hotkeyStatus().then((h) => (hk = h)).catch(() => {})
    const sub = on('hotkey-changed', async () => (hk = await api.hotkeyStatus().catch(() => hk)))
    return () => void sub.then((off) => off())
  })
  // follows new data like the widget does; a failed read keeps the last preview
  $effect(() => {
    void app.tick
    void cacheShown('cache_widget')
    return latest(() => api.widgetData(), (d) => (data = d), () => {})
  })
  const SUGGESTED = ['Segoe UI Variable Display', 'Segoe UI', 'Aptos', 'Bahnschrift', 'Calibri', 'Cascadia Mono', 'Consolas', 'Georgia', 'Verdana', 'Arial']
  const suggested = $derived(SUGGESTED.filter((f) => fonts.includes(f)))
  const fontMatches = $derived.by(() => {
    const q = searchKey(fontQuery.trim())
    return q ? fonts.filter((f) => searchKey(f).includes(q)) : fonts
  })
  // the list is one Tab stop, the chosen font where it first shows; arrow keys move through it
  const fontStop = $derived.by(() => {
    const listed = fontQuery.trim() ? fontMatches : ['', ...suggested, ...fonts]
    return listed.includes(ws.font_family) ? ws.font_family : (listed[0] ?? '')
  })
  let fontList: HTMLDivElement | undefined = $state()
  const fontOptions = () => [...(fontList?.querySelectorAll<HTMLButtonElement>('[role="option"]') ?? [])]
  function fontKey(e: KeyboardEvent) {
    const opts = fontOptions()
    const at = opts.indexOf(document.activeElement as HTMLButtonElement)
    const to = e.key === 'ArrowDown' ? at + 1 : e.key === 'ArrowUp' ? at - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? opts.length - 1 : null
    if (to === null || !opts.length) return
    e.preventDefault()
    opts[Math.max(0, Math.min(opts.length - 1, to))].focus()
  }
  function searchKeyDown(e: KeyboardEvent) {
    if (e.key !== 'ArrowDown') return
    e.preventDefault()
    fontOptions().find((o) => o.tabIndex === 0)?.focus()
  }

  // only fields edited here are saved, so a stale copy never overwrites the tray's or shortcut's changes
  type Key = keyof WidgetSettings
  const pending = new Map<Key, number>()
  let edits = 0
  function sync(saved: WidgetSettings) {
    for (const k of Object.keys(saved) as Key[]) if (!pending.has(k)) (ws as Record<Key, unknown>)[k] = $state.snapshot(saved[k])
  }
  $effect(() => {
    const saved = app.settings?.widget
    if (saved) {
      const snap = $state.snapshot(saved) as WidgetSettings
      untrack(() => sync(snap))
    }
  })

  let timer: ReturnType<typeof setTimeout> | undefined
  // a refused save says why, and the sync below brings the saved values back
  let saveError = $state('')
  function flush() {
    clearTimeout(timer)
    timer = undefined
    if (!pending.size) return
    const marks = [...pending]
    const patch = Object.fromEntries(marks.map(([k]) => [k, $state.snapshot(ws[k])])) as Partial<WidgetSettings>
    saveSettings((c) => ({ widget: { ...c.widget, ...patch } }))
      .then(() => (saveError = ''))
      .catch((e) => (saveError = t('common.saveFailed', { e: String(e) })))
      .finally(() => {
        for (const [k, n] of marks) if (pending.get(k) === n) pending.delete(k)
        if (app.settings) sync($state.snapshot(app.settings.widget) as WidgetSettings)
      })
  }
  function commit(...keys: Key[]) {
    for (const k of keys) pending.set(k, ++edits)
    clearTimeout(timer)
    timer = setTimeout(flush, 250)
  }
  onDestroy(flush)
  function set<K extends Key>(k: K, v: WidgetSettings[K]) {
    ws[k] = v
    commit(k)
  }
  function move(i: number, d: -1 | 1) {
    const j = i + d
    if (j < 0 || j >= ws.items.length) return
    const items = [...ws.items]
    ;[items[i], items[j]] = [items[j], items[i]]
    ws.items = items
    commit('items')
  }
  function toggleItem(i: number, v: boolean) {
    ws.items[i].enabled = v
    commit('items')
  }
  function toggleProvider(p: Provider, v: boolean) {
    const all = (data?.providers ?? PROVIDERS) as Provider[]
    // only the providers listed here count: one of a tool no longer read must not stand in for another
    const cur = ws.providers.length ? ws.providers.filter((x) => all.includes(x)) : [...all]
    const next = v ? [...new Set([...cur, p])] : cur.filter((x) => x !== p)
    // an empty list means "all", so the last provider cannot be switched off
    if (!next.length) return
    ws.providers = all.every((x) => next.includes(x)) ? [] : next
    commit('providers')
  }
  // a provider missing from the saved order comes last, as on the widget
  const rankOf = (p: Provider) => {
    const i = (ws.provider_order ?? []).indexOf(p)
    return i < 0 ? 99 : i
  }
  const ordered = $derived([...PROVIDERS].sort((a, b) => rankOf(a) - rankOf(b)))
  // only the providers of the tools that are read: the widget shows no other, so a switch for one would do nothing
  const listedProviders = $derived(ordered.filter((p) => ((data?.providers ?? PROVIDERS) as Provider[]).includes(p)))
  function moveProvider(i: number, d: -1 | 1) {
    const j = i + d
    if (j < 0 || j >= listedProviders.length) return
    const [a, b] = [ordered.indexOf(listedProviders[i]), ordered.indexOf(listedProviders[j])]
    const next = [...ordered]
    ;[next[a], next[b]] = [next[b], next[a]]
    ws.provider_order = next
    commit('provider_order')
  }
  const providerOn = (p: Provider) => ws.providers.length === 0 || ws.providers.includes(p)
  // each provider whose accounts are told apart, in the widget's order
  const accountGroups = $derived(listedProviders.map((p) => ({ p, list: app.accounts.filter((a) => a.provider === p && a.id !== null) })).filter((g) => g.list.length > 0))
  function toggleAccount(id: string, v: boolean) {
    set('accounts', v ? [...ws.accounts, id] : ws.accounts.filter((x) => x !== id))
  }
  const lastOn = (p: Provider) => {
    const all = (data?.providers ?? providers) as Provider[]
    return all.includes(p) && providerOn(p) && all.filter(providerOn).length === 1
  }
  // one question at a time: a second click while the system dialog is up asks nothing
  let asking = false
  async function reset() {
    if (asking) return
    asking = true
    let sure: boolean
    try {
      sure = await ask(t('ws.resetConfirm'), { title: t('ws.reset'), kind: 'warning' })
    } catch (e) {
      saveError = t('common.error', { e: String(e) })
      return
    } finally {
      asking = false
    }
    if (!sure) return
    const d: WidgetSettings = {
      visible: ws.visible, opacity: 0.85, size: 'm', scale: 1, x: ws.x, y: ws.y, points: ws.points, anchor: 'bottom-right', auto_hide_fullscreen: true,
      layout: 'horizontal',
      items: (['primary', 'cost', 'limit_five_hour', 'limit_seven_day', 'limit_seven_day_fable', 'opencode', 'tools', 'week_tokens', 'week_cost', 'month_cost', 'updated'] as WidgetItemKind[]).map((k) => ({ kind: k, enabled: ['primary', 'cost', 'limit_five_hour', 'limit_seven_day', 'opencode'].includes(k) })),
      providers: [], provider_order: ['anthropic', 'google', 'openai'], antigravity_pool: 'fullest', accounts: [], primary_period: 'today', primary_metric: 'tokens', limit_style: 'ring', theme: 'system', accent: '',
      corner_radius: 14, border: true, shadow: false, show_labels: true, show_icons: false, show_reset_time: false, warn_at: ws.warn_at, high_at: ws.high_at,
      always_on_top: true, lock_position: false, click_action: 'open_dashboard',
      font_family: '', text_scale: 1, number_scale: 1, number_weight: 700, tabular_nums: true,
      hotkey: ws.hotkey,
    }
    ws = d
    commit(...(Object.keys(d) as Key[]).filter((k) => !['visible', 'x', 'y', 'points', 'anchor', 'hotkey', 'warn_at', 'high_at'].includes(k)))
    api.placeWidget('bottom-right').catch(() => {})
  }
  const providers: Provider[] = PROVIDERS
</script>

{#if !embedded}
  <header class="bar">
    <h1>{t('ws.title')}</h1>
    <span class="spacer"></span>
    <button class="btn" onclick={reset}><Icon name="refresh" size={14} />{t('ws.reset')}</button>
  </header>
{/if}
{#if saveError}<p class="small err save-err" role="alert">{saveError}</p>{/if}

<div class="studio">
  <section class="preview card">
    <div class="ph">
      <h2>{t('ws.preview')}</h2>
      <span class="spacer"></span>
      <Segmented label={t('ws.backdrop')} bind:value={backdrop} options={[{ value: 'photo', label: t('ws.backdrop.photo') }, { value: 'light', label: t('settings.theme.light') }, { value: 'dark', label: t('settings.theme.dark') }]} />
    </div>
    <div class="stage {backdrop}" data-theme={ws.theme === 'system' ? undefined : ws.theme} bind:clientWidth={stageW}>
      <div class="fit" style:width={natW ? `${natW * fit}px` : undefined} style:height={natH ? `${natH * fit}px` : undefined}>
        <div class="natural" bind:offsetWidth={natW} bind:offsetHeight={natH} style:transform="scale({fit})">
          <WidgetView {data} {ws} mode={app.settings?.limit_display ?? 'used'} colors={app.settings?.provider_colors} tintIcons={app.settings?.tint_icons} accountNames={app.settings?.account_names} />
        </div>
      </div>
    </div>
    <p class="subtle small">{t('ws.preview.help')}</p>
  </section>

  <div class="panels">
    <section class="card group">
      <div class="group-head">
        <h2>{t('ws.content')}</h2>
        {#if embedded}
          <button class="btn ghost small" onclick={reset}><Icon name="refresh" size={13} />{t('ws.reset')}</button>
        {/if}
      </div>
      <ul class="items" aria-label={t('ws.content')}>
        {#each ws.items as it, i (it.kind)}
          <li class:off={!it.enabled}>
            <Toggle checked={it.enabled} label={t(`ws.item.${it.kind}`)} onchange={(v) => toggleItem(i, v)} />
            <span class="iname">{t(`ws.item.${it.kind}`)}</span>
            <span class="spacer"></span>
            <button class="btn ghost icon" aria-label="{t(`ws.item.${it.kind}`)}: {t('ws.up')}" disabled={i === 0} onclick={() => move(i, -1)}><Icon name="up" size={14} /></button>
            <button class="btn ghost icon" aria-label="{t(`ws.item.${it.kind}`)}: {t('ws.down')}" disabled={i === ws.items.length - 1} onclick={() => move(i, 1)}><Icon name="down" size={14} /></button>
          </li>
        {/each}
      </ul>
      <div class="item">
        <span>{t('ws.period')}</span>
        <Segmented label={t('ws.period')} value={ws.primary_period} options={[{ value: 'today', label: t('widget.period.today') }, { value: 'days7', label: t('widget.period.days7') }, { value: 'month1', label: t('widget.period.month1') }]} onchange={(v) => set('primary_period', v)} />
      </div>
      <div class="item">
        <span>{t('ws.metric')}</span>
        <Segmented label={t('ws.metric')} value={ws.primary_metric} options={[{ value: 'tokens', label: t('metric.tokens') }, { value: 'cost', label: t('metric.cost') }]} onchange={(v) => set('primary_metric', v)} />
      </div>
      <div class="item">
        <span>{t('limits.mode')}<span class="subtle small block">{t('settings.usesApp', { v: t(`limits.mode.${app.settings?.limit_display ?? 'used'}`) })}</span></span>
        <button class="btn ghost small" onclick={() => navigate('settings:appearance-display', { from: true })}>{t('settings.change')}</button>
      </div>
      <div class="item">
        <span>{t('ws.cache')}<span class="subtle small block">{t(cacheShown('cache_widget') ? 'settings.on' : 'settings.off')}</span></span>
        <button class="btn ghost small" onclick={() => navigate('settings:cache', { from: true })}>{t('settings.change')}</button>
      </div>
      {#if listedProviders.length}
        <div class="item stack">
          <span>{t('ws.providers')}<span class="subtle small block">{t('ws.providers.help')}</span></span>
          <ul class="items" aria-label={t('ws.providers')}>
            {#each listedProviders as p, i (p)}
              <li class:off={!providerOn(p)}>
                <Toggle checked={providerOn(p)} disabled={lastOn(p)} label={t(`provider.${p}`)} onchange={(v) => toggleProvider(p, v)} />
                <span class="iname">{t(`provider.${p}`)}</span>
                <span class="spacer"></span>
                <button class="btn ghost icon" aria-label="{t(`provider.${p}`)}: {t('ws.up')}" disabled={i === 0} onclick={() => moveProvider(i, -1)}><Icon name="up" size={14} /></button>
                <button class="btn ghost icon" aria-label="{t(`provider.${p}`)}: {t('ws.down')}" disabled={i === listedProviders.length - 1} onclick={() => moveProvider(i, 1)}><Icon name="down" size={14} /></button>
              </li>
            {/each}
          </ul>
        </div>
      {/if}
      {#if listedProviders.includes('google') && providerOn('google')}
        <div class="item">
          <span>{t('ws.agPool')}<span class="subtle small block">{t('ws.agPool.help')}</span></span>
          <Select
            label={t('ws.agPool')}
            value={ws.antigravity_pool}
            minWidth={170}
            options={(['fullest', 'gemini', '3p', 'all'] as AntigravityPool[]).map((v) => ({ value: v, label: t(`ws.agPool.${v}`) }))}
            onchange={(v) => set('antigravity_pool', v as AntigravityPool)}
          />
        </div>
      {/if}
      {#each accountGroups.filter((g) => providerOn(g.p)) as g (g.p)}
        <div class="item stack">
          <span>{t(`accounts.title.${g.p}`)}<span class="subtle small block">{t('ws.accounts.help')}</span></span>
          <ul class="items" aria-label={t(`accounts.title.${g.p}`)}>
            {#each g.list as a (a.id)}
              {@const id = a.id as string}
              <li class:off={!a.active && !ws.accounts.includes(id)}>
                <Toggle checked={ws.accounts.includes(id)} label={accountName(id, g.p)} onchange={(v) => toggleAccount(id, v)} />
                <span class="iname">{accountName(id, g.p)}</span>
                {#if a.active}<span class="subtle small">{t('accounts.inUse')}</span>{/if}
              </li>
            {/each}
          </ul>
        </div>
      {/each}
    </section>

    <section class="card group">
      <h2>{t('ws.look')}</h2>
      <div class="item">
        <span>{t('ws.layout')}</span>
        <Segmented label={t('ws.layout')} value={ws.layout} options={[{ value: 'horizontal', label: t('ws.layout.horizontal') }, { value: 'vertical', label: t('ws.layout.vertical') }, { value: 'line', label: t('ws.layout.line') }]} onchange={(v) => set('layout', v)} />
      </div>
      <div class="item">
        <span>{t('ws.limitStyle')}</span>
        <Segmented label={t('ws.limitStyle')} value={ws.limit_style} options={[{ value: 'ring', label: t('ws.limitStyle.ring') }, { value: 'bar', label: t('ws.limitStyle.bar') }, { value: 'text', label: t('ws.limitStyle.text') }]} onchange={(v) => set('limit_style', v)} />
      </div>
      <div class="item">
        <span>{t('ws.theme')}</span>
        <Segmented label={t('ws.theme')} value={ws.theme} options={[{ value: 'system', label: t('ws.theme.app') }, { value: 'light', label: t('settings.theme.light') }, { value: 'dark', label: t('settings.theme.dark') }]} onchange={(v) => set('theme', v)} />
      </div>
      <div class="item">
        <span>{t('ws.accent')}</span>
        <ColorPick value={ws.accent} label={t('ws.accent')} defaultLabel={t('ws.accent.system')} customLabel={t('ws.accent.custom')} swatches={[['#2f6feb', 'blue'], ['#1baf7a', 'green'], ['#eb6834', 'orange'], ['#e87ba4', 'pink'], ['#4a3aa7', 'purple'], ['#52514e', 'gray']]} onchange={(v) => set('accent', v)} />
      </div>
      {#each [['scale', 0.6, 2, 0.05, (v: number) => fmtPct(v * 100)], ['opacity', 0.3, 1, 0.05, (v: number) => fmtPct(v * 100)]] as const as [key, min, max, step, fmt] (key)}
        <div class="item">
          <span>{t(`ws.${key}`)}</span>
          <div class="row slider">
            <input type="range" {min} {max} {step} value={ws[key]} aria-label={t(`ws.${key}`)} aria-valuetext={fmt(ws[key])} oninput={(e) => set(key, Number(e.currentTarget.value))} />
            <span class="num val">{fmt(ws[key])}</span>
          </div>
        </div>
      {/each}
    </section>

    <details class="card group advanced">
      <summary class="fold">
        <span class="fold-title">{t('ws.advanced')}</span>
        <span class="fold-chev" aria-hidden="true"><Icon name="chevron" size={12} /></span>
      </summary>
      <div class="item">
        <span>{t('ws.corner_radius')}</span>
        <div class="row slider">
          <input type="range" min={0} max={28} step={1} value={ws.corner_radius} aria-label={t('ws.corner_radius')} aria-valuetext="{ws.corner_radius}px" oninput={(e) => set('corner_radius', Number(e.currentTarget.value))} />
          <span class="num val">{ws.corner_radius}px</span>
        </div>
      </div>
      {#each ['border', 'shadow', 'show_labels', 'show_icons', 'show_reset_time'] as const as key (key)}
        <div class="item">
          <span>{t(`ws.${key}`)}</span>
          <Toggle checked={ws[key]} label={t(`ws.${key}`)} onchange={(v) => set(key, v)} />
        </div>
      {/each}
      <div class="item stack">
        <div class="fhead">
          <span>{t('ws.font')}</span>
          <span class="subtle small current" style="font-family:{ws.font_family ? `'${ws.font_family}', var(--font)` : 'var(--font)'}">{ws.font_family || t('ws.font.app')}</span>
        </div>
        <input type="search" class="field" placeholder={t('ws.font.search')} aria-label={t('ws.font.search')} bind:value={fontQuery} onkeydown={searchKeyDown} />
        <div class="fontlist" role="listbox" aria-label={t('ws.font')} tabindex="-1" bind:this={fontList} onkeydown={fontKey}>
          {#snippet fontOption(name: string, label: string, first = true)}
            <button role="option" aria-selected={ws.font_family === name && first} tabindex={first && name === fontStop ? 0 : -1} class:sel={ws.font_family === name} style="font-family:{name ? `'${name}', var(--font)` : 'var(--font)'}" onclick={() => set('font_family', name)}>
              <span>{label}</span>
              {#if ws.font_family === name}<Icon name="check" size={14} />{/if}
            </button>
          {/snippet}
          {#if !fontQuery.trim()}
            {@render fontOption('', t('ws.font.app'))}
            {#if suggested.length}
              <div class="fgh" role="presentation">{t('ws.font.suggested')}</div>
              {#each suggested as f (f)}{@render fontOption(f, f)}{/each}
            {/if}
            {#if fonts.length}<div class="fgh" role="presentation">{t('ws.font.all', { n: fonts.length })}</div>{/if}
          {/if}
          {#each fontMatches as f (f)}{@render fontOption(f, f, !!fontQuery.trim() || !suggested.includes(f))}{/each}
          {#if fontQuery.trim() && !fontMatches.length}<p class="subtle small none">{t('ws.font.none')}</p>{/if}
        </div>
      </div>
      {#each [['text_scale', 0.8, 1.6, 0.05], ['number_scale', 0.6, 2, 0.05]] as const as [key, min, max, step] (key)}
        <div class="item">
          <span>{t(`ws.${key}`)}</span>
          <div class="row slider">
            <input type="range" {min} {max} {step} value={ws[key]} aria-label={t(`ws.${key}`)} aria-valuetext={fmtPct(ws[key] * 100)} oninput={(e) => set(key, Number(e.currentTarget.value))} />
            <span class="num val">{fmtPct(ws[key] * 100)}</span>
          </div>
        </div>
      {/each}
      <div class="item">
        <span>{t('ws.number_weight')}</span>
        <div class="row slider">
          <input type="range" min="300" max="900" step="100" value={ws.number_weight} aria-label={t('ws.number_weight')} aria-valuetext={t(`ws.weight.${ws.number_weight}`)} oninput={(e) => set('number_weight', Number(e.currentTarget.value))} />
          <span class="val wname" style="font-weight:{ws.number_weight}">{t(`ws.weight.${ws.number_weight}`)}</span>
        </div>
      </div>
      <div class="item">
        <span>{t('ws.tabular_nums')}<span class="subtle small block">{t('ws.tabular_nums.help')}</span></span>
        <Toggle checked={ws.tabular_nums} label={t('ws.tabular_nums')} onchange={(v) => set('tabular_nums', v)} />
      </div>
    </details>

    <section class="card group">
      <h2>{t('ws.behavior')}</h2>
      {#each behaviorKeys as key (key)}
        <div class="item">
          <span>{t(`ws.${key}`)}</span>
          <Toggle checked={ws[key]} label={t(`ws.${key}`)} onchange={(v) => set(key, v)} />
        </div>
      {/each}
      <div class="item" id="widget-hotkey">
        <div>
          <span>{t('settings.hotkey')}</span>
          <div class="subtle small">{t('settings.hotkey.help')}</div>
          {#if hk?.desktop}<div class="subtle small">{t('settings.hotkey.desktop')}</div>{/if}
          {#if hkError || hk?.error}<div class="small err" role="alert">{hkError || t(hk?.error === 'hotkey_declined' ? 'settings.hotkey.err.declined' : hk?.error === 'hotkey_unknown_key' ? 'settings.hotkey.err.unknown' : 'settings.hotkey.err.taken')}</div>{/if}
        </div>
        <div class="row wrap end">
          {#if recording}
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <div class="recorder" tabindex="0" role="textbox" aria-label={t('settings.hotkey.record')} onkeydown={onRecordKey} onblur={() => (recording = false)} {@attach (el: HTMLElement) => el.focus()}>
              {t('settings.hotkey.record')}
            </div>
          {:else if ws.hotkey}
            <span class="keys"><span class="sr-only">{ws.hotkey}</span>{#each keycaps(ws.hotkey) as k, i (i)}<kbd aria-hidden="true">{k}</kbd>{/each}</span>
          {:else}
            <span class="subtle small">{t('settings.hotkey.none')}</span>
          {/if}
          {#if !recording}
            <button class="btn small" bind:this={changeBtn} onclick={() => { hkError = ''; recording = true }}><Icon name="keyboard" size={14} />{t('settings.hotkey.change')}</button>
            {#if ws.hotkey}<button class="btn ghost small" onclick={() => setHotkey('')}>{t('settings.hotkey.clear')}</button>{/if}
            {#if ws.hotkey !== DEFAULT_HOTKEY}<button class="btn ghost small" onclick={() => setHotkey(DEFAULT_HOTKEY)}>{t('settings.hotkey.reset')}</button>{/if}
          {/if}
        </div>
      </div>
      <div class="item">
        <span>{t('ws.thresholds')}<span class="subtle small block">{t('ws.warn')} {fmtPct(ws.warn_at)}, {t('ws.high')} {fmtPct(ws.high_at)}</span></span>
        <button class="btn ghost small" onclick={() => navigate('settings:notify-thresholds', { from: true })}>{t('settings.change')}</button>
      </div>
      <div class="item">
        <span>{t('ws.click')}</span>
        <Segmented label={t('ws.click')} value={ws.click_action} options={[{ value: 'open_dashboard', label: t('ws.click.open') }, { value: 'none', label: t('ws.click.none') }]} onchange={(v) => set('click_action', v)} />
      </div>
      <div class="item">
        <span>{t('ws.position')}</span>
        <div class="corners" role="group" aria-label={t('ws.position')}>
          {#each [['top-left', '↖'], ['top-right', '↗'], ['bottom-left', '↙'], ['bottom-right', '↘']] as [c, g] (c)}
            <button class="btn" aria-label={t(`ws.corner.${c}`)} title={t(`ws.corner.${c}`)} aria-pressed={ws.anchor === c} onclick={() => { ws.anchor = c; api.placeWidget(c).catch(() => (ws.anchor = app.settings?.widget.anchor ?? '')) }}>{g}</button>
          {/each}
        </div>
      </div>
    </section>
  </div>
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 16px 0 14px;
  }
  .group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 10px;
  }
  .group-head h2 {
    margin: 0;
  }
  .err.save-err {
    margin: 0 0 12px;
  }
  /* the fold is the card's own heading */
  .advanced .fold-title {
    font-size: 14px;
  }
  .advanced[open] summary {
    margin-bottom: 8px;
  }
  .spacer {
    flex: 1;
  }
  .studio {
    display: grid;
    grid-template-columns: minmax(320px, 1fr) minmax(360px, 1.1fr);
    gap: 16px;
    align-items: start;
  }
  @container main (max-width: 1040px) {
    .studio {
      grid-template-columns: 1fr;
    }
  }
  .preview {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  /* above the settings in one column it would cover them while scrolling */
  @container main (max-width: 1040px) {
    .preview {
      position: static;
    }
  }
  .ph {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .stage {
    display: grid;
    place-items: center;
    min-height: 240px;
    border-radius: 12px;
    padding: 28px;
    overflow: hidden;
  }
  .natural {
    width: max-content;
    transform-origin: top left;
  }
  .stage.light {
    background: #eef0f3;
  }
  .stage.dark {
    background: #16181c;
  }
  .stage.photo {
    background:
      radial-gradient(120% 90% at 10% 10%, #7aa7e8 0%, transparent 55%),
      radial-gradient(100% 80% at 90% 20%, #f2a37b 0%, transparent 55%),
      radial-gradient(120% 100% at 50% 100%, #3d4f7a 0%, #1c2236 70%);
  }
  .panels {
    container-type: inline-size;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  /* this column is narrow even in a wide window, so its segments size to their labels here too */
  @container (max-width: 520px) {
    .panels :global(.seg) {
      grid-template-columns: repeat(var(--n), auto);
    }
  }
  .group h2 {
    margin-bottom: 6px;
  }
  .item {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 16px;
    padding: 10px 0;
    border-bottom: 0.5px solid var(--hairline);
    min-height: 44px;
  }
  /* the words give way first, so a long help line no longer pushes the control below it */
  .item:not(.stack) > :first-child {
    flex: 1 1 0;
    min-width: 5rem;
  }
  .item:last-child {
    border-bottom: 0;
  }
  .items {
    list-style: none;
    margin: 4px 0 8px;
    padding: 0;
    border-radius: 10px;
    border: 0.5px solid var(--hairline);
    overflow: hidden;
  }
  .items li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px 6px 12px;
    border-bottom: 0.5px solid var(--hairline);
    background: var(--surface);
  }
  .items li:last-child {
    border-bottom: 0;
  }
  .items li.off .iname {
    color: var(--ink-3);
  }
  .icon {
    width: 28px;
    height: 28px;
    padding: 0;
    justify-content: center;
  }
  .slider input {
    width: 170px;
    accent-color: var(--accent);
  }
  .val {
    min-width: 64px;
    text-align: right;
    color: var(--ink-2);
    font-size: 12.5px;
  }
  .item.stack {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
  }
  .fhead {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
  }
  .current {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fontlist {
    max-height: 232px;
    overflow-y: auto;
    border: 0.5px solid var(--hairline);
    border-radius: 10px;
    padding: 4px;
    background: var(--surface);
  }
  .fontlist button {
    display: flex;
    width: 100%;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 10px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink);
    font-size: 14px;
    text-align: left;
    cursor: default;
  }
  .fontlist button:hover {
    background: var(--surface-hover, var(--surface-press));
  }
  .fontlist button.sel {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--ink);
  }
  .fontlist button span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fgh {
    padding: 8px 10px 4px;
    font-size: 11px;
    font-weight: 600;
    color: var(--ink-3);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .none {
    padding: 8px 10px;
    margin: 0;
  }
  .wname {
    font-size: 13px;
  }
  .block {
    display: block;
    margin-top: 2px;
  }
  .err {
    color: var(--bad-ink);
    margin-top: 4px;
  }
  .wrap {
    flex-wrap: wrap;
  }
  .end {
    justify-content: flex-end;
  }
  .keys {
    display: inline-flex;
    gap: 4px;
  }
  kbd {
    font: 600 12px/1 var(--font);
    padding: 5px 7px;
    border-radius: 6px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline-strong);
    box-shadow: 0 1px 0 var(--hairline-strong);
  }
  .recorder {
    font-size: 13px;
    padding: 7px 12px;
    border-radius: 8px;
    border: 1px dashed var(--accent);
    color: var(--ink-2);
  }
  .corners {
    display: grid;
    grid-template-columns: repeat(4, 34px);
    gap: 6px;
  }
  .corners .btn {
    padding: 0;
    justify-content: center;
    font-size: 15px;
  }
  .corners .btn[aria-pressed='true'] {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
</style>
