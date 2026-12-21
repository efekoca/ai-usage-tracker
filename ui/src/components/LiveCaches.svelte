<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { api, on, type LiveCache } from '../lib/api'
  import { app, navigate } from '../lib/store.svelte'
  import { clockCase, fmtCompact, fmtMoney, listText, t } from '../lib/i18n.svelte'
  import { cacheClient, cacheName, cacheProject, cacheSince, cacheTone, cacheTwin, clip, mmss, refreshError, shortModel } from '../lib/caches'
  import { ensureRefresh, loadRefreshInfo, refresh } from '../lib/refresh.svelte'
  import CachePie from './CachePie.svelte'
  import Icon from './Icon.svelte'

  let { strip = false }: { strip?: boolean } = $props()

  let caches = $state<LiveCache[]>([])
  let now = $state(Date.now())
  let open = $state<string | null>(null)
  let menu = $state<string | null>(null)
  let dropped = $state<LiveCache[]>([])
  let showDropped = $state(false)
  let droppedToggle = $state<HTMLButtonElement>()
  let stripEl = $state<HTMLButtonElement>()
  let stripWidth = $state(0)

  $effect(() => {
    if (!strip || !stripEl || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver((entries) => {
      stripWidth = entries[0]?.contentRect.width ?? 0
    })
    ro.observe(stripEl)
    return () => ro.disconnect()
  })
  // keep the overview strip on one line by trimming visible items as width shrinks
  const stripLimit = $derived(!stripWidth || stripWidth >= 980 ? 3 : stripWidth >= 680 ? 2 : 1)

  let gen = 0
  async function load() {
    if (!app.settings?.cache_timer) {
      caches = []
      return
    }
    const mine = ++gen
    try {
      if (strip) {
        const list = await api.liveCaches()
        if (mine === gen) {
          now = Date.now()
          caches = list
        }
      } else {
        const [list, gone] = await Promise.all([api.liveCaches(), api.droppedCaches(), loadRefreshInfo()])
        if (mine === gen) {
          now = Date.now()
          caches = list
          dropped = gone
        }
      }
    } catch {
      /* backend busy; the next refresh retries */
    }
  }

  let lastLoadAt = 0
  let dataChangedTimer: ReturnType<typeof setTimeout> | undefined
  function loadSoon() {
    const nowMs = Date.now()
    const wait = 500 - (nowMs - lastLoadAt)
    if (nowMs < lastLoadAt || wait <= 0) {
      clearTimeout(dataChangedTimer)
      dataChangedTimer = undefined
      lastLoadAt = nowMs
      load()
    } else if (!dataChangedTimer) {
      dataChangedTimer = setTimeout(() => {
        dataChangedTimer = undefined
        lastLoadAt = Date.now()
        load()
      }, wait)
    }
  }

  onMount(() => {
    load()
    const subs = [on('data-changed', loadSoon)]
    const poll = setInterval(load, 20_000)
    const away = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest?.('.menu-wrap')) menu = null
    }
    if (!strip) window.addEventListener('pointerdown', away)
    return () => {
      clearTimeout(dataChangedTimer)
      clearInterval(poll)
      for (const id of errorTimers.values()) clearTimeout(id)
      errorTimers.clear()
      if (!strip) window.removeEventListener('pointerdown', away)
      subs.forEach((p) => p.then((u) => u()))
    }
  })

  const live = $derived(caches.filter((c) => c.expires_ms > now))
  // a yes or no, so the clock below is not set up again with every tick that makes a new list
  const anyLive = $derived(live.length > 0)
  // the clock runs only while the card shows, and in strip mode only while a countdown is visible
  $effect(() => {
    if (!app.settings?.cache_timer || (strip && !anyLive)) return
    now = Date.now()
    const id = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(id)
  })
  // switched on, the list is read at once; switched off, what it showed goes
  let timerWas: boolean | undefined
  $effect(() => {
    const on = !!app.settings?.cache_timer
    if (timerWas !== undefined && on !== timerWas) {
      if (on) load()
      else {
        // a read still on its way when it was switched off is dropped too
        gen++
        ;[caches, dropped] = [[], []]
      }
    }
    timerWas = on
  })
  const gone = $derived(dropped.filter((c) => c.expires_ms > now))
  $effect(() => {
    if (!gone.length) showDropped = false
  })
  // while a refresh is on its way, the list looks again sooner than its usual round
  $effect(() => {
    if (!caches.some((c) => c.refreshing)) return
    const id = setInterval(load, 3000)
    return () => clearInterval(id)
  })

  // a row waits for its refresh to reach the logs, then shows the cache's new time
  let asked = $state<string[]>([])
  // why an action asked for here did not go, on its row for a few seconds
  let errors = $state<Record<string, string>>({})
  const errorTimers = new Map<string, ReturnType<typeof setTimeout>>()
  function showError(id: string, text: string) {
    clearTimeout(errorTimers.get(id))
    errors = { ...errors, [id]: text }
    errorTimers.set(
      id,
      setTimeout(() => {
        errorTimers.delete(id)
        const next = { ...errors }
        delete next[id]
        errors = next
      }, 6000),
    )
  }
  async function refreshNow(c: LiveCache) {
    if (!refresh.info?.installed) {
      if (!(await ensureRefresh())) return
      // the row as it is once the hook is there: a conversation waiting already can go at once
      await load()
      c = caches.find((x) => x.session_id === c.session_id) ?? c
    }
    if (!c.refreshable) return
    asked = [...asked, c.session_id]
    try {
      await api.refreshCache(c.session_id)
    } catch (e) {
      showError(c.session_id, refreshError(e))
    }
    asked = asked.filter((id) => id !== c.session_id)
    load()
  }
  async function flipAuto(c: LiveCache) {
    menu = null
    if (!c.auto && !(await ensureRefresh())) return
    await api.setCacheAuto(c.session_id, !c.auto).catch((e) => showError(c.session_id, t('common.error', { e: String(e) })))
    triggers[c.session_id]?.focus()
    load()
  }
  // when an automatic refresh comes: the lead set in Settings, a 5-minute cache in its last minute
  const lead = (c: LiveCache) => (c.ttl_ms <= 300_000 ? 1 : (app.settings?.cache_lead ?? 2))
  const autoAt = (c: LiveCache) => c.expires_ms - lead(c) * 60_000
  function status(c: LiveCache): { text: string; tone: string; auto: boolean; help?: string } {
    if (errors[c.session_id]) return { text: errors[c.session_id], tone: 'bad', auto: false }
    if (c.refreshing || asked.includes(c.session_id)) return { text: t('cache.live.refreshing'), tone: 'busy', auto: false }
    if (c.refresh_failed) return { text: t('cache.live.failed'), tone: 'bad', auto: false, help: t('cache.live.failed.help') }
    if (c.auto && c.auto_capped) return { text: t('cache.live.autoStopped'), tone: '', auto: true, help: t('cache.live.autoStopped.help') }
    if (c.auto && c.refreshable) return { text: t('cache.live.refreshAt', { at: clockCase(autoAt(c), 'at') }), tone: '', auto: true }
    return { text: t('cache.live.endsAt', { at: clockCase(c.expires_ms, 'at') }), tone: '', auto: false, help: c.unasked ? t('cache.live.unasked') : undefined }
  }

  function untrack(c: LiveCache) {
    menu = null
    // a list already on its way would bring the row back
    gen++
    caches = caches.filter((x) => x.session_id !== c.session_id)
    dropped = [...dropped, c]
    // the row and its menu are gone: the keyboard goes to the list it joined
    tick().then(() => droppedToggle?.focus())
    api.dropCache(c.session_id).catch((e) => {
      showError(c.session_id, t('common.error', { e: String(e) }))
      load()
    })
  }
  async function restore(c: LiveCache) {
    gen++
    dropped = dropped.filter((x) => x.session_id !== c.session_id)
    await api.restoreCache(c.session_id).catch(() => {})
    await load()
    await tick()
    ;(triggers[c.session_id] ?? droppedToggle)?.focus()
  }

  const meta = (c: LiveCache, max = Infinity) =>
    [cacheProject(c, max), shortModel(c.model), cacheClient(c.client), t(c.ttl_ms <= 300_000 ? 'cache.live.ttl.5' : 'cache.live.ttl.60'), (!c.branch && !c.title) || cacheTwin(c, live) ? cacheSince(c) : ''].filter(Boolean)
  const money = (usd: number | null) => (usd === null ? '—' : fmtMoney(usd))

  // the row menu takes the focus when it opens and gives it back to its button when it closes
  const triggers: Record<string, HTMLButtonElement | null> = {}
  function focusFirst(node: HTMLElement) {
    node.querySelector<HTMLElement>('[role^="menuitem"]')?.focus()
  }
  function menuKeys(e: KeyboardEvent, id: string) {
    const items = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('[role^="menuitem"]')]
    const i = items.indexOf(document.activeElement as HTMLElement)
    if (e.key === 'Escape') {
      menu = null
      triggers[id]?.focus()
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      items[(i + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length]?.focus()
    } else if (e.key === 'Tab') {
      menu = null
    }
  }
</script>

{#if strip}
  <button class="card strip" bind:this={stripEl} onclick={() => navigate('efficiency:cache', { from: true })}>
    <Icon name="cache" size={15} />
    {#if app.settings?.cache_timer && live.length}
      <span class="strip-items">
        {#each live.slice(0, stripLimit) as c (c.session_id)}
          {@const left = c.expires_ms - now}
          {@const tone = cacheTone(c, left)}
          <span class="strip-item">
            <CachePie frac={left / c.ttl_ms} {tone} size={15} />
            <b class="time {tone}">{mmss(left)}</b>
            <span class="cname">{clip(cacheName(c), 24)}</span>
          </span>
        {/each}
        {#if live.length > stripLimit}<span class="strip-more">{t('overview.moreCaches', { n: live.length - stripLimit })}</span>{/if}
      </span>
      <span class="grow"></span>
      <span class="strip-open subtle small">{t('overview.openCache')}</span>
    {:else}
      <span class="strip-open">{t('overview.openCache')}</span>
      <span class="grow"></span>
    {/if}
    <Icon name="chevron" size={14} />
  </button>
{:else if app.settings?.cache_timer}
  <section class="card live" aria-labelledby="live-caches">
    <div class="head">
      <h2 id="live-caches">{t('cache.live.title')}</h2>
      <span class="grow"></span>
      {#if refresh.info?.today}
        <span class="today" title={t('cache.live.today.help')}><Icon name="refresh" size={13} />{t('cache.live.today', { n: refresh.info.today, cost: fmtMoney(refresh.info.today_usd) })}</span>
      {/if}
      <button class="btn ghost square" aria-label={t('cache.live.settings')} title={t('cache.live.settings')} onclick={() => navigate('settings:cache', { from: true })}><Icon name="gear" size={15} /></button>
    </div>
    {#if !live.length}
      {#if !gone.length}<p class="empty">{t('cache.live.empty')}</p>{/if}
    {:else}
      <ul>
        {#each live as c (c.session_id)}
          {@const left = c.expires_ms - now}
          {@const tone = cacheTone(c, left)}
          {@const name = cacheName(c)}
          {@const st = status(c)}
          <li>
            <div class="row">
              <button class="who" aria-expanded={open === c.session_id} aria-label={t('cache.live.details', { name })} onclick={() => (open = open === c.session_id ? null : c.session_id)}>
                <span class="lead" title={t('cache.live.left', { t: mmss(left) })}>
                  <CachePie frac={left / c.ttl_ms} {tone} />
                  <b class="time {tone}">{mmss(left)}</b>
                </span>
                <span class="txt">
                  <span class="line">
                    <span class="name" class:hidden={!c.project} title={name}>{name}</span>
                    {#if c.branch}<span class="chip" title={c.branch}><Icon name="branch" size={11} /><span class="clip">{c.branch}</span></span>{/if}
                    <span class="chev" class:open={open === c.session_id}><Icon name="chevron" size={12} /></span>
                  </span>
                  <span class="meta spaced" title={listText(meta(c))}>{#each meta(c, 28) as x, i}{#if i > 0}{' '}{/if}<span>{x}</span>{/each}</span>
                </span>
              </button>
              <span class="status {st.tone}" class:urgent={tone === 'urgent' && !st.auto && !st.tone} title={st.help} role={st.tone === 'bad' ? 'alert' : undefined}>
                {#if st.auto}<Icon name="refresh" size={12} />{/if}{st.text}
              </span>
              <button
                class="btn go"
                disabled={c.refreshing || asked.includes(c.session_id) || (!!refresh.info?.installed && !c.refreshable)}
                title={c.unasked ? t('cache.live.unasked') : refresh.info?.installed && !c.refreshable && !c.refreshing ? t('cache.live.notWaiting') : t('cache.live.refresh.help')}
                onclick={() => refreshNow(c)}>{t('cache.live.refresh')}</button
              >
              <div class="menu-wrap">
                <button class="btn ghost square" class:active={menu === c.session_id} bind:this={() => triggers[c.session_id], (el) => (triggers[c.session_id] = el)} aria-label={t('cache.live.more', { name })} aria-haspopup="menu" aria-expanded={menu === c.session_id} onclick={() => (menu = menu === c.session_id ? null : c.session_id)}><Icon name="more" size={16} /></button>
                {#if menu === c.session_id}
                  <div class="menu" role="menu" tabindex="-1" use:focusFirst onkeydown={(e) => menuKeys(e, c.session_id)}>
                    <button role="menuitemcheckbox" aria-checked={c.auto} onclick={() => flipAuto(c)}>
                      <span class="ico"><Icon name="refresh" size={14} /></span>
                      <span class="label">{t('cache.live.auto')}<small>{t('cache.live.auto.when', { n: lead(c) })}</small></span>
                      <span class="switch" class:on={c.auto}><span></span></span>
                    </button>
                    <div class="sep" role="separator"></div>
                    <button role="menuitem" onclick={() => untrack(c)}>
                      <span class="ico"><Icon name="eyeOff" size={14} /></span>
                      <span class="label">{t('cache.live.untrack')}</span>
                    </button>
                  </div>
                {/if}
              </div>
            </div>
            {#if open === c.session_id}
              <dl class="facts">
                <div><dt>{t('cache.live.tokens')}</dt><dd>{t('cache.live.tokensValue', { v: fmtCompact(c.tokens) })}</dd></div>
                <div><dt title={t('cache.live.refreshCost.help')}>{t('cache.live.refreshCost')}</dt><dd>{money(c.refresh_usd)}</dd></div>
                <div><dt title={t('cache.live.rewriteCost.help')}>{t('cache.live.rewriteCost')}</dt><dd>{money(c.rewrite_usd)}</dd></div>
                <div><dt>{t('cache.live.here')}</dt><dd>{c.refreshes ? t('cache.live.hereValue', { n: c.refreshes, cost: fmtMoney(c.refreshes_usd) }) : t('cache.live.hereNone')}</dd></div>
              </dl>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if gone.length}
      <div class="dropped">
        <button class="toggle" aria-expanded={showDropped} bind:this={droppedToggle} onclick={() => (showDropped = !showDropped)}>
          <Icon name="eyeOff" size={13} />{t('cache.live.dropped', { n: gone.length })}
          <span class="chev" class:open={showDropped}><Icon name="chevron" size={11} /></span>
        </button>
        {#if showDropped}
          <div class="gone">
            {#each gone as c (c.session_id)}
              {@const name = cacheName(c)}
              {@const left = t('cache.live.left', { t: mmss(c.expires_ms - now) })}
              {@const parts = (max: number) => [left, cacheProject(c, max), shortModel(c.model), cacheClient(c.client)].filter(Boolean)}
              <div class="gone-row">
                <span class="name" class:hidden={!c.project} title={name}>{name}</span>
                {#if c.branch}<span class="chip" title={c.branch}><Icon name="branch" size={11} /><span class="clip">{c.branch}</span></span>{/if}
                <span class="meta spaced" title={listText(parts(Infinity))}>{#each parts(20) as x, i}{#if i > 0}{' '}{/if}<span>{x}</span>{/each}</span>
                <button class="restore" aria-label={t('cache.live.restoreOne', { name })} onclick={() => restore(c)}>{t('cache.live.restore')}</button>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </section>
{/if}

<style>
  .strip {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    margin-bottom: 16px;
    padding: 10px 16px;
    color: var(--ink);
    font: inherit;
    text-align: left;
  }
  .strip:hover {
    background: var(--surface-hover);
  }
  .strip-items {
    display: flex;
    align-items: center;
    flex-wrap: nowrap;
    gap: 14px;
    min-width: 0;
    overflow: hidden;
  }
  .strip-item {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex: 0 1 auto;
    font-size: 13px;
  }
  .strip-item .time {
    font-size: 13.5px;
    flex: none;
  }
  .cname {
    color: var(--ink-2);
    max-width: 170px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .strip-more {
    flex: none;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink-2);
    font-size: 11.5px;
    font-weight: 500;
    white-space: nowrap;
  }
  .strip-open {
    flex: none;
    font-size: 13px;
    font-weight: 500;
    white-space: nowrap;
  }
  .live {
    margin-bottom: 16px;
    padding-bottom: 6px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
  }
  .grow {
    flex: 1;
  }
  .square {
    width: 30px;
    padding: 0;
    justify-content: center;
    color: var(--ink-3);
  }
  .empty {
    padding: 4px 0 14px;
    font-size: 13px;
    color: var(--ink-3);
  }
  ul {
    list-style: none;
    margin: 0 -20px;
    padding: 0;
  }
  li {
    border-top: 0.5px solid var(--hairline);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 20px 8px 12px;
  }
  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 6px 8px;
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
  }
  .who:hover {
    background: var(--surface-hover);
  }
  .who:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .lead {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 78px;
  }
  .time {
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }
  .time.soon {
    color: var(--warn-ink);
  }
  .time.urgent {
    color: var(--bad-ink);
  }
  .txt {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .name {
    font-size: 14px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .name.hidden {
    color: var(--ink-2);
    font-weight: 500;
  }
  .chip {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 40%;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 7px;
    border-radius: 6px;
    background: var(--surface-2);
    font-size: 11.5px;
    color: var(--ink-2);
    white-space: nowrap;
  }
  .chip :global(svg) {
    flex: none;
  }
  .clip {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chev {
    flex: none;
    display: inline-flex;
    color: var(--ink-3);
    transition: transform var(--dur) var(--ease);
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .meta {
    font-size: 12px;
    color: var(--ink-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .status {
    flex: none;
    font-size: 12.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }
  .status {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .status.urgent {
    color: var(--bad-ink);
  }
  .status.busy {
    color: var(--accent-text);
  }
  .status.bad {
    color: var(--bad-ink);
  }
  .today {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }
  .go {
    flex: none;
    border-color: transparent;
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent-text);
    font-weight: 600;
  }
  .go:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 22%, transparent);
  }
  .square.active {
    background: var(--surface-hover);
    color: var(--ink);
  }
  .menu-wrap {
    position: relative;
    flex: none;
  }
  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 6px);
    z-index: 5;
    width: max-content;
    min-width: 220px;
    padding: 5px;
    border-radius: 11px;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    box-shadow: var(--shadow-pop);
    animation: drop 120ms var(--ease);
  }
  @keyframes drop {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }
  .menu button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 34px;
    padding: 6px 10px 6px 8px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    text-align: left;
    white-space: nowrap;
  }
  .menu button:hover,
  .menu button:focus-visible {
    background: var(--surface-hover);
    outline: none;
  }
  /* the keyboard's place in the menu shows as a ring too, not only a faint tint */
  .menu button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .ico {
    flex: none;
    display: inline-flex;
    color: var(--ink-3);
  }
  .label {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .label small {
    font-size: 11.5px;
    color: var(--ink-3);
  }
  .switch {
    flex: none;
    display: inline-flex;
    width: 28px;
    height: 16px;
    margin-left: 12px;
    padding: 2px;
    border-radius: 8px;
    background: var(--hairline-strong);
    transition: background var(--dur) var(--ease);
  }
  .switch span {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.25);
    transition: transform var(--dur) var(--ease);
  }
  .switch.on {
    background: var(--accent);
  }
  .switch.on span {
    transform: translateX(12px);
  }
  .sep {
    height: 0.5px;
    margin: 4px 6px;
    background: var(--hairline);
  }
  @media (prefers-reduced-motion: reduce) {
    .menu {
      animation: none;
    }
  }
  .dropped {
    margin: 0 -20px;
    padding: 6px 20px 2px;
    border-top: 0.5px solid var(--hairline);
  }
  .toggle {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 8px;
    margin-left: -8px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink-3);
    font: inherit;
    font-size: 12.5px;
  }
  .toggle:hover {
    background: var(--surface-hover);
    color: var(--ink-2);
  }
  .toggle:focus-visible,
  .restore:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .gone {
    display: flex;
    flex-direction: column;
    padding: 2px 0 6px 20px;
  }
  .gone-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 36px;
  }
  .gone-row .name {
    max-width: 35%;
    font-size: 13px;
    font-weight: 500;
  }
  .gone-row .chip {
    max-width: 25%;
  }
  .gone-row .meta {
    flex: 1;
    min-width: 0;
  }
  .restore {
    flex: none;
    height: 26px;
    padding: 0 10px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--accent-text);
    font: inherit;
    font-size: 12.5px;
    font-weight: 500;
  }
  .restore:hover {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .facts {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    margin: 0 20px 12px 112px;
    padding: 12px 16px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
  }
  .facts > div {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .facts > div + div {
    padding-left: 16px;
    border-left: 0.5px solid var(--hairline);
  }
  .facts > div:not(:last-child) {
    padding-right: 12px;
  }
  dt {
    font-size: 11.5px;
    color: var(--ink-3);
  }
  dd {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  /* a narrow row drops the plain end time but keeps an error or a refresh under way, on a line of its own */
  @container main (max-width: 760px) {
    .row {
      flex-wrap: wrap;
      row-gap: 0;
    }
    .status {
      order: 1;
      flex-basis: 100%;
      padding: 0 8px 4px;
    }
    .status:not(.bad):not(.busy) {
      display: none;
    }
    .facts {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      row-gap: 10px;
      margin-left: 20px;
    }
    .facts > div:nth-child(3) {
      padding-left: 0;
      border-left: 0;
    }
  }
</style>
