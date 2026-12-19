<script lang="ts">
  import { tick, untrack } from 'svelte'
  import { app, latest, navLabel, navigate, saveSettings, setFilter } from '../lib/store.svelte'
  import { onSubscription } from '../lib/plans'
  import { loadRefreshInfo, refresh } from '../lib/refresh.svelte'
  import { api, type ProjectRow, type SessionRow } from '../lib/api'
  import { NAV } from '../lib/nav'
  import { fmtDateTime, listText, searchKey, t, toolLabel } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'

  let { open = $bindable(false) }: { open?: boolean } = $props()

  type Group = 'pages' | 'settings' | 'actions' | 'projects' | 'models' | 'sessions'
  type Item = { id: string; group: Group; label: string; detail?: string; icon: string; keys: string; run: () => void }

  const GROUPS: Group[] = ['pages', 'settings', 'actions', 'projects', 'models', 'sessions']
  // only these show before anything is typed; the rest would be a long list
  const BROWSE: Group[] = ['pages', 'actions']
  const PER_GROUP = 6

  let query = $state('')
  // the option the keys are on, by its id, so a late answer that adds options above it does not move Enter to another
  let activeId = $state<string | null>(null)
  let input: HTMLInputElement | undefined = $state()
  let list: HTMLUListElement | undefined = $state()
  let sessions = $state<SessionRow[]>([])
  // every project and model, not only those in the current period and filter
  let projects = $state<ProjectRow[]>([])
  let models = $state<string[]>([])

  // "bütçe", "butce" and "BÜTÇE" all match
  const norm = searchKey

  function go(view: typeof app.view, section?: string) {
    navigate(section ? `${view}:${section}` : view, { from: true })
  }

  const SETTINGS: [string, string][] = [
    ['settings.general', 'general'],
    ['settings.appearance', 'appearance'],
    ['settings.notify.title', 'notify'],
    ['settings.pricing', 'pricing'],
    ['settings.data', 'data'],
    ['settings.about', 'about'],
    ['settings.language', 'general'],
    ['settings.theme', 'general'],
    ['settings.accent', 'general'],
    ['settings.currency', 'general'],
    ['settings.toolColors', 'appearance'],
    ['limits.mode', 'appearance-display'],
    ['settings.primaryMetric', 'appearance'],
    ['settings.cacheTimer', 'cache'],
    ['ws.thresholds', 'notify-thresholds'],
    ['settings.notify', 'notify'],
    ['settings.notify.test', 'notify'],
    ['settings.updates', 'updates'],
    ['settings.updates.auto', 'updates'],
    ['settings.privacy', 'privacy'],
    ['settings.hideProjects', 'privacy'],
    ['settings.cli', 'data'],
  ]
  const sectionName: Record<string, string> = Object.fromEntries(SETTINGS.slice(0, 6).map(([k, s]) => [s, k]))
  // a tab's own entry opens it at its first card: "notify", "data" and "about" name the card further down
  const FIRST_CARD: Record<string, string> = { notify: 'notify-thresholds', data: 'privacy', about: 'updates' }

  // names a page had before when no dedicated tab entry already carries them
  const FORMER: Record<string, string> = {
    sessions: 'oturumlar sessions',
    widget: 'widget menü çubuğu menu bar görev çubuğu taskbar',
  }

  const projectName = (s: SessionRow) => (s.hidden ? `${t('projects.hidden')}${s.project_id !== null ? ` #${s.project_id}` : ''}` : s.project || t('projects.noProject'))

  const items = $derived.by((): Item[] => {
    const out: Item[] = []
    for (const g of NAV) {
      for (const p of g.items) {
        const label = navLabel(p.id)
        out.push({ id: `page:${p.id}`, group: 'pages', label, icon: p.icon, keys: `${label} ${FORMER[p.id] ?? ''}`, run: () => go(p.id) })
      }
    }
    for (const [tab, key, icon, former] of [
      ['time', 'usage.tab.time', 'daily', 'günlük daily'],
      ['models', 'usage.tab.models', 'breakdown', 'dağılım breakdown'],
      ['projects', 'usage.tab.projects', 'projects', 'projeler projects'],
    ] as const) {
      const label = t(key)
      out.push({ id: `page:usage:${tab}`, group: 'pages', label, detail: t('nav.usage'), icon, keys: `${label} ${t('nav.usage')} ${former}`, run: () => go('usage', tab) })
    }
    for (const [tab, key, icon, former] of [
      ['cache', 'efficiency.tab.cache', 'cache', 'önbellek cache'],
      ['context', 'efficiency.tab.context', 'context', 'bağlam context'],
      ['experiments', 'efficiency.tab.experiments', 'chart', 'deneyler experiments önce sonra before after'],
      ['tips', 'efficiency.tab.tips', 'tips', 'öneriler tips'],
    ] as const) {
      const label = t(key)
      out.push({ id: `page:efficiency:${tab}`, group: 'pages', label, detail: t('nav.efficiency'), icon, keys: `${label} ${t('nav.efficiency')} ${former}`, run: () => go('efficiency', tab) })
    }
    for (const [tab, key, former] of [
      ['history', 'limits.tab.history', 'geçmiş history'],
      ['plans', 'limits.tab.plans', 'planlar hesaplar plans accounts'],
    ] as const) {
      const label = t(key)
      out.push({ id: `page:limits:${tab}`, group: 'pages', label, detail: t('nav.limits'), icon: 'limits', keys: `${label} ${t('nav.limits')} ${former}`, run: () => go('limits', tab) })
    }
    const turnsLabel = t('sessions.tab.turns')
    out.push({ id: 'page:sessions:turns', group: 'pages', label: turnsLabel, detail: t('nav.sessions'), icon: 'sessions', keys: `${turnsLabel} ${t('nav.sessions')} turlar turns`, run: () => go('sessions', 'turns') })
    for (const [tab, key, icon, former] of [
      ['cards', 'share.tab.cards', 'images', 'özet kartları summary cards'],
      ['pdf', 'share.tab.pdf', 'report', 'pdf rapor report'],
      ['export', 'share.tab.export', 'download', 'csv json dışa aktar export'],
    ] as const) {
      const label = t(key)
      out.push({ id: `page:share:${tab}`, group: 'pages', label, detail: t('nav.share'), icon, keys: `${label} ${t('nav.share')} ${former}`, run: () => go('share', tab) })
    }
    const barLabel = t(app.info?.platform === 'macos' ? 'nav.menubar' : 'nav.taskbar')
    out.push({ id: 'page:widget:menubar', group: 'pages', label: barLabel, detail: navLabel('widget'), icon: 'menubar', keys: `${barLabel} ${navLabel('widget')} menü çubuğu menu bar tepsi tray görev çubuğu taskbar`, run: () => go('widget', 'menubar') })
    const autostart = app.info && app.info.platform !== 'windows' ? 'settings.autostart.mac' : 'settings.autostart'
    // only rows the Settings page shows now
    const absent = new Set([
      ...(app.info?.accent_color ? [] : ['settings.accent']),
      ...(app.settings?.notify.enabled ? [] : ['settings.notify.test']),
      ...(app.update?.configured ? [] : ['settings.updates.auto']),
    ])
    const settingKeys: [string, string][] = [
      ...SETTINGS.filter(([key]) => !absent.has(key)),
      [autostart, 'general'],
      ...(app.info?.platform === 'macos' ? ([['settings.dock', 'general']] as [string, string][]) : []),
    ]
    for (const [key, section] of settingKeys) {
      const label = t(key)
      // a part of a tab ("cache", "notify-thresholds") is named after its tab
      const head = section.split('-')[0]
      const tab = ({ cache: 'appearance', privacy: 'data', updates: 'about' } as Record<string, string>)[head] ?? head
      const isSection = sectionName[tab] === key
      out.push({
        id: `setting:${key}`,
        group: 'settings',
        label,
        detail: isSection ? t('nav.settings') : `${t('nav.settings')} › ${t(sectionName[tab])}`,
        icon: 'settings',
        keys: `${label} ${t(sectionName[tab])}`,
        run: () => go('settings', isSection ? (FIRST_CARD[section] ?? section) : section),
      })
    }
    const budgetLabel = t('settings.budget')
    out.push({
      id: 'setting:settings.budget',
      group: 'settings',
      label: budgetLabel,
      detail: `${t('nav.limits')} › ${t('limits.tab.plans')}`,
      icon: 'limits',
      keys: `${budgetLabel} ${t('nav.limits')} ${t('limits.tab.plans')}`,
      run: () => go('limits', 'plans-budget'),
    })
    const hotkeyLabel = t('settings.hotkey')
    out.push({
      id: 'setting:settings.hotkey',
      group: 'settings',
      label: hotkeyLabel,
      detail: t('nav.widget'),
      icon: 'widget',
      keys: `${hotkeyLabel} ${t('nav.widget')}`,
      run: () => go('widget', 'hotkey'),
    })
    // only the automations the Automations page shows for these sources and plans
    const sources = app.settings?.enabled_sources ?? []
    const claude = sources.includes('claude_code')
    const claudePlan = claude && onSubscription(app.settings, app.accounts, 'anthropic')
    const codex = sources.includes('codex')
    for (const [key, part, shown] of [
      ['limits.resume.title', 'resume', claudePlan || !!app.settings?.limit_resume],
      ['limits.handoff.title', 'handoff', claudePlan || codex || !!app.settings?.limit_handoff || !!app.settings?.codex_handoff],
      ['opener.title', 'opener', claudePlan || !!app.settings?.window_opener?.enabled],
      ['auto.cache.title', 'cache', claude || !!refresh.info?.installed],
      ['settings.router', 'router', true],
    ] as const) {
      if (!shown) continue
      const label = t(key)
      out.push({
        id: `auto:${part}`,
        group: 'settings',
        label,
        detail: t('nav.automations'),
        icon: 'automations',
        keys: `${label} ${t('nav.automations')}`,
        run: () => go('automations', part),
      })
    }
    const s = app.settings
    const action = (id: string, icon: string, run: () => void) => {
      const label = t(`palette.action.${id}`)
      out.push({ id: `action:${id}`, group: 'actions', label, icon, keys: label, run })
    }
    action('rescan', 'refresh', () => void api.rescan().catch((e) => (app.error = String(e))))
    if (s) {
      action('widget', 'widget', () => void api.setWidgetVisible(!s.widget.visible).catch((e) => (app.error = String(e))))
      for (const theme of ['light', 'dark', 'system'] as const) {
        if (s.theme !== theme) action(`theme.${theme}`, 'eye', () => void saveSettings({ theme }).catch((e) => (app.error = String(e))))
      }
    }
    if (app.update?.configured)
      action('updates', 'download', () => {
        go('settings', 'updates')
        api
          .checkUpdate()
          .then((u) => {
            app.update = u
          })
          .catch(() => {})
      })
    const hideAll = !!s?.hide_project_names
    for (const p of projects) {
      const hidden = hideAll || p.hidden
      const label = hidden ? `${t('projects.hidden')} #${p.id}` : p.name
      out.push({
        id: `project:${p.id}`,
        group: 'projects',
        label,
        detail: t('palette.filterProject'),
        icon: 'projects',
        keys: hidden ? label : `${label} ${p.path}`,
        run: () => {
          setFilter({ ...app.filter, projects: [p.id] })
          go('overview')
        },
      })
    }
    for (const m of models) {
      out.push({
        id: `model:${m}`,
        group: 'models',
        label: m,
        detail: t('palette.filterModel'),
        icon: 'breakdown',
        keys: m,
        run: () => {
          setFilter({ ...app.filter, models: [m] })
          go('overview')
        },
      })
    }
    for (const r of sessions) {
      const name = projectName(r)
      out.push({
        id: `session:${r.tool}${r.session_id}`,
        group: 'sessions',
        label: listText([name, fmtDateTime(r.started_ms)]),
        detail: listText([toolLabel(r.tool), ...r.models.slice(0, 2).map((m) => m.model)]),
        icon: 'sessions',
        keys: [r.hidden ? name : r.project, r.session_id, ...r.models.map((m) => m.model)].join(' '),
        run: () => {
          app.openSession = r.tool + r.session_id
          go('sessions')
        },
      })
    }
    return out
  })

  // normalized once per list, not on every key
  const searchable = $derived(items.map((i) => ({ i, label: norm(i.label), keys: norm(i.keys) })))

  const shown = $derived.by((): Item[] => {
    const q = norm(query.trim())
    const out: Item[] = []
    for (const g of GROUPS) {
      if (!q && !BROWSE.includes(g)) continue
      const scored = searchable
        .filter(({ i }) => i.group === g)
        .map(({ i, label, keys }) => {
          const score = !q ? 0 : label.startsWith(q) ? 0 : label.split(/[\s,/›-]+/).some((w) => w.startsWith(q)) ? 1 : keys.includes(q) ? 2 : -1
          return { i, score }
        })
        .filter((x) => x.score >= 0)
        .sort((a, b) => a.score - b.score)
      out.push(...scored.slice(0, q ? PER_GROUP : scored.length).map((x) => x.i))
    }
    return out
  })

  /** The shown items by group, each with its place in `shown`, which the arrow keys move through. */
  const groups = $derived.by(() => {
    const out: { group: Group; items: { item: Item; i: number }[] }[] = []
    shown.forEach((item, i) => {
      const last = out[out.length - 1]
      if (last?.group === item.group) last.items.push({ item, i })
      else out.push({ group: item.group, items: [{ item, i }] })
    })
    return out
  })

  const active = $derived(Math.max(0, shown.findIndex((i) => i.id === activeId)))
  // typing starts again from the first match
  $effect(() => {
    void query
    activeId = untrack(() => shown[0]?.id ?? null)
  })
  // the highlighted result is held by its id, so results that arrive later above it never take Enter from it
  $effect(() => {
    if (activeId === null && shown.length) activeId = shown[0].id
  })

  let picked = false
  $effect(() => {
    if (!open) return
    picked = false
    // dismissing returns focus to where it was; picking a destination lets the target take focus
    const back = document.activeElement as HTMLElement | null
    query = ''
    activeId = null
    sessions = []
    // names hidden since the last look never show from the list kept from then
    projects = []
    tick().then(() => input?.focus())
    const [period, filter] = untrack(() => [$state.snapshot(app.period), $state.snapshot(app.filter)])
    const stop = [
      latest(() => api.sessions(period, filter), (r) => (sessions = r.sessions.sort((a, b) => b.started_ms - a.started_ms))),
      latest(() => api.projects(), (p) => (projects = p)),
      latest(() => api.models(), (m) => (models = m)),
    ]
    void loadRefreshInfo()
    return () => {
      stop.forEach((f) => f())
      if (!picked) back?.focus()
    }
  })

  function close() {
    open = false
  }

  function choose(i: Item | undefined) {
    if (!i) return
    // an action that stays on the page (rescan, widget, theme) gives the focus back like a dismissal
    picked = i.group !== 'actions' || i.id === 'action:updates'
    open = false
    i.run()
  }

  function keydown(e: KeyboardEvent) {
    // keys that finish an IME composition belong to the input method
    if (e.isComposing) return
    const n = shown.length
    if (e.key === 'ArrowDown' && n) {
      e.preventDefault()
      activeId = shown[(active + 1) % n].id
    } else if (e.key === 'ArrowUp' && n) {
      e.preventDefault()
      activeId = shown[(active - 1 + n) % n].id
    } else if (e.key === 'Home' && n) {
      e.preventDefault()
      activeId = shown[0].id
    } else if (e.key === 'End' && n) {
      e.preventDefault()
      activeId = shown[n - 1].id
    } else if (e.key === 'Enter') {
      e.preventDefault()
      choose(shown[active])
    } else if (e.key === 'Escape') {
      e.preventDefault()
      close()
    } else if (e.key === 'Tab') {
      // focus stays in the search field; the list is reached with the arrow keys
      e.preventDefault()
    }
  }

  $effect(() => {
    void active
    list?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: 'nearest' })
  })
</script>

<svelte:window
  onkeydown={(e) => {
    if (open && e.key === 'Escape' && !e.isComposing) {
      e.preventDefault()
      close()
    }
  }}
/>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="backdrop" onclick={close}></div>
  <!-- a click inside keeps the focus in the search field, so the keys keep working -->
  <div class="palette" role="dialog" tabindex="-1" aria-modal="true" aria-label={t('palette.label')} onmousedown={(e) => e.target !== input && e.preventDefault()}>
    <div class="search">
      <Icon name="search" size={16} />
      <input
        bind:this={input}
        bind:value={query}
        onkeydown={keydown}
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-autocomplete="list"
        aria-activedescendant={shown.length ? `palette-${active}` : undefined}
        aria-label={t('palette.label')}
        placeholder={t('palette.placeholder')}
        spellcheck="false"
        autocomplete="off"
      />
    </div>
    <ul id="palette-list" role="listbox" aria-label={t('palette.label')} bind:this={list}>
      {#each groups as g (g.group)}
        <li role="group" aria-labelledby="palette-group-{g.group}">
          <div class="group" id="palette-group-{g.group}">{t(`palette.group.${g.group}`)}</div>
          <ul role="presentation">
            {#each g.items as { item, i } (item.id)}
              <!-- the search field moves through the options (aria-activedescendant), so they take no focus -->
              <!-- svelte-ignore a11y_click_events_have_key_events, a11y_interactive_supports_focus -->
              <li
                id="palette-{i}"
                data-index={i}
                role="option"
                aria-selected={i === active}
                class:active={i === active}
                onmousemove={() => (activeId = item.id)}
                onclick={() => choose(item)}
              >
                <Icon name={item.icon} size={15} />
                <span class="label">{item.label}</span>
                {#if item.detail}<span class="detail">{item.detail}</span>{/if}
              </li>
            {/each}
          </ul>
        </li>
      {/each}
    </ul>
    {#if !shown.length}<p class="empty" role="status">{t('palette.empty')}</p>{/if}
    <div class="hint small subtle">{t('palette.hint')}</div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 50;
    background: rgba(0, 0, 0, 0.32);
  }
  .palette {
    position: fixed;
    z-index: 51;
    top: 12vh;
    left: 50%;
    transform: translateX(-50%);
    width: min(640px, calc(100vw - 32px));
    max-height: 64vh;
    display: flex;
    flex-direction: column;
    background: var(--surface);
    border: 1px solid var(--hairline-strong);
    border-radius: var(--radius);
    box-shadow: var(--shadow-pop);
    overflow: hidden;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
    border-bottom: 1px solid var(--hairline);
    color: var(--ink-2);
  }
  input {
    flex: 1;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 15px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 6px;
    overflow-y: auto;
  }
  li[role='group'] > ul {
    padding: 0;
    overflow: visible;
  }
  li[role='option'] {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    color: var(--ink);
    cursor: default;
  }
  li.active {
    background: var(--surface-hover);
  }
  .label {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .detail {
    margin-left: auto;
    padding-left: 12px;
    color: var(--ink-3);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 45%;
  }
  .group {
    padding: 10px 10px 4px;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.02em;
    color: var(--ink-3);
  }
  .empty {
    margin: 0;
    padding: 18px 10px;
    color: var(--ink-3);
    text-align: center;
  }
  .hint {
    padding: 8px 14px;
    border-top: 1px solid var(--hairline);
  }
</style>
