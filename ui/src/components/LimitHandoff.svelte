<script lang="ts">
  import { app, markTint } from '../lib/store.svelte'
  import { onSubscription } from '../lib/plans'
  import { api, type HandoffAgent, type HandoffInfo } from '../lib/api'
  import { backToSwitch } from '../lib/focus'
  import { fmtClock, fmtWhen, has, hookError, t } from '../lib/i18n.svelte'
  import { formatError } from '../lib/errorFormat'
  import AutoCard from './AutoCard.svelte'
  import BrandIcon from './BrandIcon.svelte'
  import ConsentPanel from './ConsentPanel.svelte'
  import HooksOff from './HooksOff.svelte'
  import Toggle from './Toggle.svelte'

  let info = $state<HandoffInfo | null>(null)
  // which tools the consent panel is for
  let asking = $state<HandoffAgent[]>([])
  let busy = $state(false)
  let error = $state('')
  let failed = $state<{ id: string; why: string } | null>(null)

  // a read that comes back after a newer read or a change is dropped
  let seq = 0
  const load = () => {
    const mine = ++seq
    api
      .handoffInfo()
      .then((i) => mine === seq && (info = i))
      .catch(() => {})
  }
  const took = (i: HandoffInfo) => {
    seq++
    info = i
  }
  $effect(() => {
    void app.tick
    load()
  })

  const claudeOn = $derived(!!app.settings?.limit_handoff && !!info?.installed)
  const codexOn = $derived(!!app.settings?.codex_handoff && !!info?.codex_installed)
  const on = $derived(claudeOn || codexOn)
  const needs = (tool: HandoffAgent) => (tool === 'claude' ? !info?.installed : !info?.codex_installed)

  // the user's own Codex hooks that moved up when ours went: Codex asks about them again
  let moved = $state(0)
  // each tool on its own: Claude failing to turn off does not keep Codex on
  async function apply(change: Partial<Record<HandoffAgent, boolean>>) {
    busy = true
    error = ''
    moved = 0
    const failures: string[] = []
    const done: HandoffAgent[] = []
    if (change.claude !== undefined) {
      try {
        took(await api.setLimitHandoff(change.claude))
        if (app.settings) app.settings.limit_handoff = change.claude
        done.push('claude')
      } catch (e) {
        failures.push(String(e))
      }
    }
    if (change.codex !== undefined) {
      try {
        const changed = await api.setCodexHandoff(change.codex)
        took(changed)
        moved = changed.codex_moved
        if (app.settings) app.settings.codex_handoff = change.codex
        done.push('codex')
      } catch (e) {
        failures.push(String(e))
      }
    }
    // each tool's reason in words, also when both failed
    error = failures.map(hookError).join(' ')
    // a tool that went on leaves the question; the one that failed stays with its reason
    asking = failures.length ? asking.filter((tool) => !done.includes(tool)) : []
    busy = false
  }
  // the hooks and the write rule are added only once the user agrees
  // the switch the question came from gets the keyboard back
  let opener: HTMLElement | null = null
  // by its name: a click does not focus a button in every web view
  const switchNamed = (name: string) => document.querySelector<HTMLElement>(`#automations-handoff button[role=switch][aria-label="${name}"]`)
  function ask(tools: HandoffAgent[], from: string) {
    if (tools.some(needs)) {
      error = ''
      opener = switchNamed(from)
      asking = tools
    } else apply(Object.fromEntries(tools.map((tool) => [tool, true])))
  }
  // the main switch turns on only the tools that are read here: Claude Code on a plan, and Codex when it is installed
  const claudeFits = $derived(!!app.settings?.enabled_sources.includes('claude_code') && onSubscription(app.settings, app.accounts, 'anthropic'))
  const codexFits = $derived(!!app.settings?.enabled_sources.includes('codex') && !!info?.codex_here)
  // nothing here can be turned on: the switch says why instead of doing nothing
  const noTool = $derived(!!info && !on && !claudeFits && !codexFits)
  function toggleAll(v: boolean) {
    // off: only the tools that are on, so a tool that never was cannot fail the rest
    if (!v) return apply({ ...(app.settings?.limit_handoff || info?.installed ? { claude: false } : {}), ...(app.settings?.codex_handoff || info?.codex_installed ? { codex: false } : {}) })
    const tools: HandoffAgent[] = [...(claudeFits ? (['claude'] as const) : []), ...(codexFits ? (['codex'] as const) : [])]
    if (tools.length) ask(tools, t('limits.handoff.title'))
  }
  const toggleTool = (tool: HandoffAgent, v: boolean) => (v ? ask([tool], tool === 'claude' ? 'Claude Code' : 'Codex') : apply({ [tool]: false }))

  async function run(id: string, job: (id: string) => Promise<void>) {
    failed = null
    try {
      await job(id)
    } catch (e) {
      const why = String(e)
      failed = { id, why: has(`limits.handoff.failed.${why}`) ? t(`limits.handoff.failed.${why}`) : t('common.error', { e: formatError(why).summary }) }
    }
  }

  const project = (n: { project: string }) => n.project || t('projects.hidden')
  const toolName = (a: HandoffAgent) => (a === 'codex' ? 'Codex' : 'Claude')
  const brand = (a: HandoffAgent) => (a === 'codex' ? 'openai' : 'anthropic')
  // today's times are a clock time; another day's carries its day
  const clock = (ms: number) => (new Date(ms).toDateString() === new Date().toDateString() ? fmtClock(ms) : fmtWhen(ms))
  const tag = $derived(on && info?.notes.length ? t('limits.handoff.count', { n: info.notes.length }) : '')
  const codexState = $derived(!info?.codex_here ? 'missing' : codexOn ? (info.codex_seen ? 'on' : 'waiting') : 'off')
  // the user goes on in the other tool than the one that wrote the note
  const go = (a: HandoffAgent) =>
    a === 'codex'
      ? { label: t('limits.handoff.claude'), found: !!info?.claude_found, missing: 'claude_not_found', to: 'claude' as const }
      : { label: t('limits.handoff.codex'), found: !!info?.codex_found, missing: 'codex_not_found', to: 'codex' as const }
  const brandOf = (to: 'claude' | 'codex' | 'antigravity') => (to === 'codex' ? 'openai' : to === 'claude' ? 'anthropic' : 'google')
  const inAntigravity = (id: string) => api.continueHandoff(id, 'antigravity')

  // with `agy` on this computer every note can also go on in Antigravity, from a menu beside the button
  const agy = $derived(!!info?.antigravity_found)
  let menu = $state<string | null>(null)
  // the menu takes the focus when it opens and gives it back to its arrow when it closes
  const triggers: Record<string, HTMLButtonElement | null> = {}
  $effect(() => {
    if (!menu) return
    const away = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest?.('.chev, .menu')) menu = null
    }
    window.addEventListener('pointerdown', away)
    return () => window.removeEventListener('pointerdown', away)
  })
  function focusFirst(node: HTMLElement) {
    node.querySelector<HTMLElement>('[role=menuitem]:not([aria-disabled=true])')?.focus()
  }
  function menuKeys(e: KeyboardEvent, id: string) {
    const items = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('[role=menuitem]')]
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
  function pick(id: string, job: (id: string) => Promise<void>) {
    menu = null
    triggers[id]?.focus()
    run(id, job)
  }
</script>

{#snippet icon()}
  <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5" /><path d="M9 13h6M9 17h4" /></svg>
{/snippet}

{#snippet about()}
  <ul class="how-list" id="handoff-how">
    <li>
      <svg aria-hidden="true" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></svg>
      <span>{t('limits.handoff.note.status')}</span>
    </li>
    <li>
      <svg aria-hidden="true" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20l4-1 11-11-3-3L5 16z" /></svg>
      <span>{t('limits.handoff.note.once')}</span>
    </li>
    <li>
      <svg aria-hidden="true" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" /></svg>
      <span>{t('limits.handoff.note.keep')}</span>
    </li>
  </ul>
{/snippet}

{#if info}
  <AutoCard id="automations-handoff" title={t('limits.handoff.title')} help={t('limits.handoff.help')} {tag} {on} disabled={busy || noTool} onchange={toggleAll} {icon} {about} attention={noTool || asking.length > 0 || !!error || moved > 0 || (claudeOn && !!info.hooks_off) || (on && info.notes.length > 0)}>
    {#if asking.length}
      {@const both = asking.includes('claude') && asking.includes('codex')}
      <ConsentPanel
        title={both ? t('limits.handoff.title') : asking.includes('codex') ? t('limits.handoff.ask.codex.title') : t('limits.handoff.ask.title')}
        when={both ? t('limits.handoff.ask.when.both') : asking.includes('codex') ? t('limits.handoff.ask.codex.runs') : t('limits.handoff.ask.runs')}
        scope={t('limits.handoff.ask.scope')}
        requests={t('limits.handoff.ask.requests')}
        off={t('limits.handoff.ask.off')}
        okLabel={t('limits.handoff.ok')}
        {busy}
        error={error ? t('refresh.consent.failed', { why: error }) : ''}
        oncancel={(e) => backToSwitch(e, () => ((asking = []), (error = '')), () => !asking.length, opener)}
        onconfirm={(e) => backToSwitch(e, () => apply(Object.fromEntries(asking.map((tool) => [tool, true]))), () => !asking.length, opener)}
      >
        {#snippet filesExtra()}
          {#if info && asking.includes('claude')}
            <div class="part claude">
              <b>{t('limits.handoff.ask.title')}</b>
              <code>{info.settings_file}</code>
              <span class="subtle small">{t('limits.handoff.ask.intro')}</span>
              <span class="folder">{t('limits.handoff.ask.folder')}<code>{info.folder}</code></span>
            </div>
          {/if}
          {#if info && asking.includes('codex')}
            <div class="part codex">
              <b>{t('limits.handoff.ask.codex.title')}</b>
              <code>{info.codex_hooks_file}</code>
              <span class="subtle small">{t('limits.handoff.ask.codex.intro')} {t('limits.handoff.ask.codex.trust')}</span>
              <span class="folder">{t('limits.handoff.ask.codex.folder')}<code>{info.codex_folder}</code></span>
              <span class="subtle small">{t('limits.handoff.ask.codex.same')}</span>
            </div>
          {/if}
          <span class="subtle small">{t('limits.handoff.ask.only')}</span>
        {/snippet}
      </ConsentPanel>
    {:else if error}
      <p class="error small" role="alert">{t('common.error', { e: error })}</p>
    {/if}
    {#if noTool}<p class="subtle small">{t('limits.handoff.noTool')}</p>{/if}
    {#if moved}<p class="moved subtle small" role="status">{t('limits.handoff.codexMoved', { n: moved })}</p>{/if}
    {#if claudeOn}<HooksOff setting={info.hooks_off} />{/if}
    {#if on}
      <div class="inset tools" role="group" aria-label={t('limits.handoff.tools')}>
        <!-- the switch says on or off itself; a word is added only when Codex needs something -->
        <!-- a tool that is not read here shows only while it is on, so it can be turned off -->
        {#if claudeFits || claudeOn}
          <div class="row tool">
            <span class="tool-name"><BrandIcon provider="anthropic" size={14} color={markTint('anthropic')} />Claude Code</span>
            <Toggle small checked={claudeOn} disabled={busy} label="Claude Code" onchange={(v) => toggleTool('claude', v)} />
          </div>
        {/if}
        {#if !!app.settings?.enabled_sources.includes('codex') || codexOn}
        <div class="row tool">
          <span class="tool-name"><BrandIcon provider="openai" size={14} color={markTint('openai')} />Codex</span>
          {#if codexState === 'waiting' || codexState === 'missing'}<span class="tool-note">{t(`limits.handoff.tool.${codexState}`)}</span>{/if}
          <Toggle small checked={codexOn} disabled={busy || !info.codex_here} label="Codex" onchange={(v) => toggleTool('codex', v)} />
        </div>
        {/if}
      </div>
      <div class="inset">
        {#each info.notes as n (n.id)}
          {@const next = go(n.agent)}
          <div class="row note">
            <span class="mark" aria-hidden="true"><BrandIcon provider={brand(n.agent)} size={14} color={markTint(brand(n.agent))} always /></span>
            <div class="who">
              <b class="name">{project(n)}</b>
              <span class="meta"><span>{toolName(n.agent)}</span> <span>{t('limits.handoff.written', { when: clock(n.written_ms) })}</span></span>
              {#if !next.found && !agy}<span class="meta" id="handoff-why-{n.id}">{t(`limits.handoff.failed.${next.missing}`)}</span>{/if}
              {#if failed?.id === n.id}<span class="error small" role="alert">{failed.why}</span>{/if}
            </div>
            <div class="buttons">
              <button type="button" class="txt" aria-label="{t('limits.handoff.open')}: {project(n)}" onclick={() => run(n.id, api.openHandoffNote)}>{t('limits.handoff.open')}</button>
              {#if agy}
                <!-- the other tool stays one click away; when it is missing the button goes on in Antigravity -->
                {@const main = next.found ? next : { label: t('limits.handoff.antigravity'), to: 'antigravity' as const }}
                <span class="split">
                  <button type="button" class="btn small go" aria-label="{main.label}: {project(n)}" onclick={() => run(n.id, main.to === 'antigravity' ? inAntigravity : api.continueHandoff)}
                    ><BrandIcon provider={brandOf(main.to)} size={13} color={markTint(brandOf(main.to))} />{main.label}</button
                  >
                  <button
                    type="button"
                    class="btn small chev"
                    bind:this={() => triggers[n.id], (el) => (triggers[n.id] = el)}
                    aria-haspopup="menu"
                    aria-expanded={menu === n.id}
                    aria-label="{t('limits.handoff.more')}: {project(n)}"
                    onclick={() => (menu = menu === n.id ? null : n.id)}
                    ><svg aria-hidden="true" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 9l6 6 6-6" /></svg></button
                  >
                  {#if menu === n.id}
                    <div class="menu" role="menu" tabindex="-1" aria-label={t('limits.handoff.menu')} use:focusFirst onkeydown={(e) => menuKeys(e, n.id)}>
                      <button type="button" role="menuitem" aria-disabled={!next.found} onclick={() => next.found && pick(n.id, api.continueHandoff)}>
                        <span class="ico"><BrandIcon provider={brandOf(next.to)} size={14} color={markTint(brandOf(next.to))} /></span>
                        <span class="label">{next.label}{#if !next.found}<small>{t(`limits.handoff.failed.${next.missing}`)}</small>{/if}</span>
                      </button>
                      <button type="button" role="menuitem" onclick={() => pick(n.id, inAntigravity)}>
                        <span class="ico"><BrandIcon provider="google" size={14} color={markTint('google')} /></span>
                        <span class="label">{t('limits.handoff.antigravity')}<small>{t('limits.handoff.antigravity.trust')}</small></span>
                      </button>
                    </div>
                  {/if}
                </span>
              {:else}
                <button type="button" class="btn small go" disabled={!next.found} aria-describedby={next.found ? undefined : `handoff-why-${n.id}`} aria-label="{next.label}: {project(n)}" onclick={() => run(n.id, api.continueHandoff)}
                  ><BrandIcon provider={brandOf(next.to)} size={13} color={markTint(brandOf(next.to))} />{next.label}</button
                >
              {/if}
            </div>
          </div>
        {:else}
          <div class="empty-line">
            <svg aria-hidden="true" width="22" height="22" viewBox="0 0 22 22"><circle cx="11" cy="11" r="8" fill="none" stroke="var(--ink-3)" stroke-width="2" stroke-dasharray="2.7 2.95" stroke-linecap="round" /></svg>
            {t('limits.handoff.none')}
          </div>
        {/each}
      </div>
    {/if}
  </AutoCard>
{/if}

<style>
  .row.note {
    grid-template-columns: 30px minmax(0, 1fr) auto;
  }
  /* the name takes the room, then the Codex note when there is one, then the switch */
  .row.tool {
    grid-template-columns: minmax(0, 1fr);
    grid-auto-flow: column;
    grid-auto-columns: auto;
    padding: 10px 16px;
  }
  .tool-name {
    flex: 1;
    min-width: 0;
    display: inline-flex;
    align-items: center;
    gap: 10px;
    font-size: 13.5px;
    font-weight: 560;
  }
  .tool-note {
    font-size: 12px;
    color: var(--ink-3);
  }
  .mark {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 9px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
  }
  .who {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
  }
  .meta {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--ink-3);
  }
  .meta span + span {
    margin-left: 4px;
  }
  .buttons {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 16px;
  }
  .txt {
    padding: 2px 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    font-weight: 520;
    color: var(--ink-2);
    white-space: nowrap;
    text-decoration: underline;
    text-decoration-color: transparent;
    text-underline-offset: 3px;
    transition:
      color var(--dur) var(--ease),
      text-decoration-color var(--dur) var(--ease);
  }
  .txt:hover {
    color: var(--ink);
    text-decoration-color: var(--hairline-strong);
  }
  /* one width for every row's button, so the links beside them line up */
  .go {
    min-width: 168px;
    justify-content: center;
  }
  /* the button and its arrow read as one; Antigravity's name is the longest the button holds */
  .split {
    position: relative;
    display: inline-flex;
  }
  .split .go,
  .split .go:focus-visible {
    min-width: 192px;
    border-radius: 8px 0 0 8px;
  }
  .chev,
  .chev:focus-visible {
    width: 30px;
    padding: 0;
    justify-content: center;
    border-left: 0;
    border-radius: 0 8px 8px 0;
  }
  .chev[aria-expanded='true'] {
    background: var(--surface-2);
  }
  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 6px);
    z-index: 5;
    display: grid;
    gap: 2px;
    width: max-content;
    min-width: 220px;
    max-width: 300px;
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
    align-items: flex-start;
    gap: 10px;
    width: 100%;
    min-height: 34px;
    padding: 7px 10px 7px 8px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    text-align: left;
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
  .menu button[aria-disabled='true'] {
    color: var(--ink-3);
    cursor: default;
  }
  .menu button[aria-disabled='true']:hover {
    background: transparent;
  }
  .ico {
    flex: none;
    display: inline-flex;
    padding-top: 2px;
    color: var(--ink-3);
  }
  .ico:empty {
    display: none;
  }
  .label {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .label small {
    font-size: 11.5px;
    line-height: 1.4;
    color: var(--ink-3);
  }
  @media (prefers-reduced-motion: reduce) {
    .menu {
      animation: none;
    }
  }
  .empty-line {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 11px 16px;
    font-size: 13px;
    color: var(--ink-2);
  }
  .empty-line svg {
    flex: none;
  }
  .part {
    display: grid;
    gap: 6px;
    justify-items: start;
    min-width: 0;
  }
  .part + .part {
    padding-top: 10px;
    border-top: 0.5px solid var(--hairline);
    width: 100%;
  }
  .part b {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink);
  }
  code {
    max-width: 100%;
    padding: 3px 9px;
    border-radius: 7px;
    background: var(--surface-2);
    color: var(--ink-2);
    font: 12px ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
    overflow-wrap: anywhere;
  }
  .folder {
    display: grid;
    gap: 4px;
    justify-items: start;
    min-width: 0;
  }
  .moved {
    margin: 0;
  }
  .error {
    margin: 0;
    color: var(--bad-ink);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* only a really narrow card puts the buttons under the note, lined up with its name */
  @container main (max-width: 600px) {
    .row.note {
      grid-template-columns: 30px minmax(0, 1fr);
    }
    .buttons {
      grid-column: 2 / -1;
      flex-wrap: wrap;
      justify-content: flex-start;
    }
  }
</style>
