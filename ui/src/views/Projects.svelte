<script lang="ts">
  import { onMount } from 'svelte'
  import { app, latest, navigate, refresh, setFilter } from '../lib/store.svelte'
  import { api, type ProjectRow } from '../lib/api'
  import { fmtCompact, fmtMoney, fmtPct, t } from '../lib/i18n.svelte'
  import Icon from '../components/Icon.svelte'
  import Branches from '../components/Branches.svelte'

  let rows: ProjectRow[] = $state([])
  let loaded = $state(false)
  let loadFailed = $state('')
  let saveFailed = $state('')
  let menu = $state<number | null>(null)
  const triggers: Record<number, HTMLButtonElement | null> = {}

  $effect(() => {
    void app.tick
    return latest(
      () => api.projectsForSettings(),
      (r) => {
        rows = r
        loaded = true
        loadFailed = ''
      },
      (e) => (loadFailed = String(e)),
    )
  })
  onMount(() => {
    const away = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest?.('.menu-wrap')) menu = null
    }
    window.addEventListener('pointerdown', away)
    return () => window.removeEventListener('pointerdown', away)
  })

  const byId = $derived(new Map((app.report?.by_project ?? []).map((g) => [g.key, g])))
  const total = $derived(Math.max(1e-9, app.report?.totals.cost_usd ?? 0))
  const hideAll = $derived(!!app.settings?.hide_project_names)
  const sorted = $derived(
    [...rows].sort((a, b) => (byId.get(String(b.id))?.totals.cost_usd ?? -1) - (byId.get(String(a.id))?.totals.cost_usd ?? -1)),
  )
  const noProject = $derived(byId.get('none'))

  async function toggle(p: ProjectRow, hidden: boolean) {
    menu = null
    // the menu item goes away with the menu, whatever the save does
    triggers[p.id]?.focus()
    try {
      await api.setProjectHidden(p.id, hidden)
    } catch (e) {
      saveFailed = String(e)
      return
    }
    saveFailed = ''
    p.hidden = hidden
    refresh()
  }
  function focus(id: number) {
    setFilter({ ...app.filter, projects: [id] })
    navigate('overview', { from: true })
  }
  const name = (p: ProjectRow) => (hideAll || p.hidden ? `${t('projects.hidden')} #${p.id}` : p.name)
  function focusFirst(node: HTMLElement) {
    node.querySelector<HTMLElement>('[role="menuitem"]')?.focus()
  }
  function menuKeys(e: KeyboardEvent, id: number) {
    if (e.key === 'Escape') {
      menu = null
      triggers[id]?.focus()
    } else if (e.key === 'Tab') {
      menu = null
    }
  }
</script>

{#if hideAll}
  <div class="privacy-note subtle small">
    <span class="icon-text"><Icon name="lock" size={13} />{t('projects.allHidden')}</span>
    <button class="btn ghost small" onclick={() => navigate('settings:privacy', { from: true })}>{t('settings.change')}</button>
  </div>
{/if}
{#if saveFailed || loadFailed}
  <div class="banner failed error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: saveFailed || loadFailed })}</div>
{/if}

{#if sorted.length || noProject || !loadFailed}
<section class="card list-card">
  {#if sorted.length || noProject}
    <div class="list-row head">
      <span>{t('branches.col.project')}</span>
      <span class="num">{t('metric.tokens')}</span>
      <span class="num">{t('metric.cost')}</span>
      <span class="num share">{t('breakdown.share')}</span>
      <span class="more-col"></span>
    </div>
  {:else if loaded}
    <p class="muted">{t('common.empty')}</p>
  {:else if !loadFailed}
    <p class="muted">{t('common.loading')}</p>
  {/if}
  {#each sorted as p (p.id)}
    {@const g = byId.get(String(p.id))}
    <div class="list-row">
      <button class="name" onclick={() => focus(p.id)} title={t('projects.filter')} disabled={!g}>
        <Icon name="folder" size={16} />
        <span class="txt">{name(p)}</span>
        {#if !hideAll && !p.hidden}<span class="path subtle small">{p.path}</span>{/if}
      </button>
      {#if g}
        <span class="num">{fmtCompact(g.totals.total_tokens)}</span>
        {#if g.totals.unpriced_events === g.totals.events}
          <span class="num money subtle" title={t('settings.pricing.noPrice')}>—</span>
          <span class="num subtle share">—</span>
        {:else}
          <span class="num money">{fmtMoney(g.totals.cost_usd)}</span>
          <span class="num subtle share">{fmtPct((g.totals.cost_usd / total) * 100, 1)}</span>
        {/if}
      {:else}
        <span class="subtle small idle">—</span>
      {/if}
      <!-- while every name is hidden, one project's own setting changes nothing in view -->
      {#if hideAll}
        <span class="more-col"></span>
      {:else}
      <div class="menu-wrap">
        <button
          class="btn ghost square"
          class:active={menu === p.id}
          bind:this={() => triggers[p.id], (el) => (triggers[p.id] = el)}
          aria-label="{t('projects.actions')}: {name(p)}"
          aria-haspopup="menu"
          aria-expanded={menu === p.id}
          onclick={() => (menu = menu === p.id ? null : p.id)}
        >
          <Icon name="more" size={15} />
        </button>
        {#if menu === p.id}
          <div class="menu" role="menu" tabindex="-1" use:focusFirst onkeydown={(e) => menuKeys(e, p.id)}>
            <button role="menuitem" onclick={() => toggle(p, !p.hidden)}>
              <Icon name={p.hidden ? 'eye' : 'eyeOff'} size={14} />
              <span>{t(p.hidden ? 'projects.showName' : 'projects.hideName')}</span>
            </button>
          </div>
        {/if}
      </div>
      {/if}
    </div>
  {/each}
  {#if noProject}
    <div class="list-row">
      <span class="name static"><Icon name="folder" size={16} /><span class="txt muted">{t('projects.noProject')}</span></span>
      <span class="num">{fmtCompact(noProject.totals.total_tokens)}</span>
      {#if noProject.totals.unpriced_events === noProject.totals.events}
        <span class="num money subtle" title={t('settings.pricing.noPrice')}>—</span>
        <span class="num subtle share">—</span>
      {:else}
        <span class="num money">{fmtMoney(noProject.totals.cost_usd)}</span>
        <span class="num subtle share">{fmtPct((noProject.totals.cost_usd / total) * 100, 1)}</span>
      {/if}
      <span class="more-col"></span>
    </div>
  {/if}
</section>
{/if}

<Branches />

<style>
  .privacy-note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 12px;
  }
  .failed {
    margin-bottom: 12px;
  }
  .list-card {
    padding: 4px 20px;
  }
  .list-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 90px 100px 60px 32px;
    gap: 14px;
    align-items: center;
  }
  .head {
    min-height: 0;
    padding: 10px 0 6px;
    border-bottom: 0.5px solid var(--hairline);
    font-size: 12px;
    font-weight: 500;
    color: var(--ink-2);
  }
  .head .num {
    white-space: nowrap;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    border: 0;
    background: transparent;
    padding: 6px 8px;
    margin-left: -8px;
    border-radius: 8px;
    text-align: left;
  }
  button.name:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .name :global(svg) {
    color: var(--ink-3);
  }
  .txt {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-weight: 500;
    white-space: nowrap;
  }
  /* the path gives way before the name */
  .path {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .idle {
    grid-column: span 3;
    text-align: right;
  }
  .menu-wrap {
    position: relative;
    display: flex;
    justify-content: flex-end;
  }
  .square {
    width: 30px;
    padding: 0;
    justify-content: center;
    color: var(--ink-3);
  }
  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 20;
    min-width: 150px;
    padding: 4px;
    border-radius: 10px;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    box-shadow: var(--shadow-pop);
  }
  .menu button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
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
  @container main (max-width: 640px) {
    .list-row {
      grid-template-columns: minmax(0, 1fr) auto auto 32px;
      gap: 12px;
    }
    .share {
      display: none;
    }
    .idle {
      grid-column: span 2;
    }
  }
</style>
