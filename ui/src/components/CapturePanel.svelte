<script lang="ts">
  import { onMount } from 'svelte'
  import { app, saveSettings } from '../lib/store.svelte'
  import { api, type CaptureKind, type CaptureStatus } from '../lib/api'
  import { backToSwitch } from '../lib/focus'
  import { fmtDuration, fmtInt, listText, t } from '../lib/i18n.svelte'
  import Toggle from './Toggle.svelte'
  import Select from './Select.svelte'
  import Icon from './Icon.svelte'
  import Explain from './Explain.svelte'
  import SignInSteps from './SignInSteps.svelte'
  import ConsentPanel from './ConsentPanel.svelte'

  let st = $state<CaptureStatus | null>(null)
  let busy = $state<string | null>(null)
  let asking = $state<'statusline' | 'otel' | null>(null)
  let opener: HTMLElement | null = null
  let note = $state<Record<string, { ok: boolean; text: string }>>({})
  let now = $state(Date.now())

  // the interval, data changes and toggles all load; only the newest answer is shown
  let gen = 0
  async function load() {
    const mine = ++gen
    try {
      const s = await api.captureStatus()
      if (mine === gen) {
        st = s
        now = Date.now()
      }
    } catch {
      /* the next tick tries again */
    }
  }
  onMount(() => {
    load()
    const id = setInterval(load, 10_000)
    return () => clearInterval(id)
  })
  $effect(() => {
    void app.tick
    load()
  })

  function explain(kind: string, raw: string, ok: boolean): string {
    const [code, ...rest] = raw.split(':')
    const key = `cap.msg.${code}`
    const s = t(key, { detail: rest.join(':') })
    return s === key ? (ok ? t('settings.data.done') : raw) : s
  }

  async function applyToggle(kind: CaptureKind, on: boolean) {
    busy = kind
    try {
      const r = await api.setCapture(kind, on)
      note[kind] = { ok: true, text: explain(kind, r, true) }
      if (asking === kind) asking = null
    } catch (e) {
      note[kind] = { ok: false, text: explain(kind, String(e), false) }
    } finally {
      busy = null
      await load()
    }
  }
  // statusline and otel edit Claude Code's settings file, so turning them on asks first
  function toggle(kind: CaptureKind, on: boolean) {
    if (on && (kind === 'statusline' || kind === 'otel')) {
      delete note[kind]
      opener = document.activeElement instanceof HTMLElement ? document.activeElement : null
      asking = kind
      return
    }
    if (!on && asking === kind) asking = null
    applyToggle(kind, on)
  }
  async function install(kind: 'claude' | 'codex' | 'antigravity') {
    busy = kind
    try {
      note[kind] = { ok: true, text: explain(kind, await api.installCli(kind), true) }
    } catch (e) {
      note[kind] = { ok: false, text: explain(kind, String(e), false) }
    } finally {
      busy = null
      await load()
    }
  }
  // Claude's usage service answers at most every 5 minutes
  const STEPS = { claude: [5, 10, 15, 30, 60], codex: [1, 2, 5, 10, 15, 30, 60], antigravity: [1, 2, 5, 10, 15, 30, 60] }
  const every = (kind: 'claude' | 'codex' | 'antigravity') => app.settings?.capture[`${kind}_poll_minutes`] ?? 5
  function steps(kind: 'claude' | 'codex' | 'antigravity') {
    const list = STEPS[kind].includes(every(kind)) ? STEPS[kind] : [...STEPS[kind], every(kind)].sort((a, b) => a - b)
    return list.map((n) => ({ value: String(n), label: t('cap.every', { n }) }))
  }
  // per reader, only the newest choice's answer counts, and it touches only that reader's interval,
  // since another reader's newer choice may be saved before this answer arrives; a failed save
  // redraws the list so it shows the interval still in use
  let unsaved = $state(0)
  let everyError = $state<Record<string, string>>({})
  const asked: Record<string, number> = {}
  async function setEvery(kind: 'claude' | 'codex' | 'antigravity', minutes: number) {
    const mine = (asked[kind] = (asked[kind] ?? 0) + 1)
    try {
      const s = await api.setReadInterval(kind, minutes)
      if (mine !== asked[kind]) return
      const key = `${kind}_poll_minutes` as const
      if (app.settings) app.settings = { ...app.settings, capture: { ...app.settings.capture, [key]: s.capture[key] } }
      delete everyError[kind]
    } catch (e) {
      if (mine !== asked[kind]) return
      everyError[kind] = explain(kind, String(e), false)
      unsaved++
    }
  }
  const GUIDES = {
    claude: 'https://code.claude.com/docs/en/setup',
    codex: 'https://learn.chatgpt.com/docs/codex/cli',
    antigravity: 'https://antigravity.google/docs/getting-started?tab=cli',
  }
  // a Codex with an API key has no limits until it signs in with ChatGPT
  const SIGN_IN = { claude: ['claude_no_plan_limits'], codex: ['codex_not_signed_in', 'codex_no_plan_limits'], antigravity: ['agy_not_signed_in'] } as const
  const signIn = (kind: string) =>
    !!st && (kind === 'claude' || kind === 'codex' || kind === 'antigravity') && !missing(kind) && (SIGN_IN[kind] as readonly (string | null)[]).includes(st[kind].last_error)
  const missing = (kind: string) =>
    !!st && ((kind === 'claude' && !st.claude_candidates_found) || (kind === 'codex' && !st.codex_candidates_found) || (kind === 'antigravity' && !st.antigravity_candidates_found))
  const ago = (ms: number | null | undefined) => (ms ? t('cap.ago', { t: fmtDuration(now - ms) }) : t('cap.never'))
</script>

{#snippet installRow(kind: 'claude' | 'codex' | 'antigravity')}
  <span class="install">
    <button class="btn small primary" disabled={busy !== null} onclick={() => install(kind)}><Icon name="download" size={13} />{t(`cap.${kind}.install`)}</button>
    <button class="btn small ghost" onclick={() => api.openUrl(GUIDES[kind])}><Icon name="external" size={13} />{t('cap.install.guide')}</button>
  </span>
{/snippet}

<section class="card">
  <div class="head">
    <h2>{t('cap.title')} <Explain text={t('cap.lead.more')} /></h2>
  </div>
  <p class="subtle small lead">{t('cap.lead')}</p>

  {#if st}
    {#each [['claude', st.claude_poll], ['codex', st.codex_poll], ['antigravity', st.antigravity_poll], ['statusline', st.statusline], ['otel', st.otel]] as const as [kind, on] (kind)}
      <div class="method" class:on id="sources-{kind}">
        <div class="top">
          <div class="txt">
            <b>{t(`cap.${kind}.name`)}</b>
            <span class="status small">
              {#if busy === kind}
                <span class="spin" aria-hidden="true"></span> {t(missing(kind) ? `cap.${kind}.installing` : 'cap.working')}
              {:else if kind === 'claude'}
                {#if !st.claude_candidates_found}<span class="muted">{t('cap.claude.notInstalled')}</span>{@render installRow('claude')}
                {:else if on && st.claude.last_error}<Icon name="warning" size={13} /> <span class="msg">{explain('claude', st.claude.last_error, false)}</span>
                {:else if on}<Icon name="check" size={13} /> {t('cap.codex.ok', { t: ago(st.claude.last_ok_ms) })}
                {:else}<span class="subtle">{t('common.off')}</span>{/if}
              {:else if kind === 'codex'}
                {#if !st.codex_candidates_found}<span class="muted">{t('cap.codex.notInstalled')}</span>{@render installRow('codex')}
                {:else if on && st.codex.last_error}<Icon name="warning" size={13} /> <span class="msg">{explain('codex', st.codex.last_error, false)}</span>
                {:else if on}<Icon name="check" size={13} /> {t('cap.codex.ok', { t: ago(st.codex.last_ok_ms) })}
                {:else}<span class="subtle">{t('common.off')}</span>{/if}
              {:else if kind === 'antigravity'}
                {#if !st.antigravity_candidates_found}<span class="muted">{t('cap.antigravity.notInstalled')}</span>{@render installRow('antigravity')}
                {:else if on && st.antigravity.last_error}<Icon name="warning" size={13} /> <span class="msg">{explain('antigravity', st.antigravity.last_error, false)}</span>
                {:else if on}<Icon name="check" size={13} /> {t('cap.codex.ok', { t: ago(st.antigravity.last_ok_ms) })}
                {:else}<span class="subtle">{t('common.off')}</span>{/if}
              {:else if kind === 'statusline'}
                {#if on}<Icon name="check" size={13} /> {t('cap.statusline.ok', { t: ago(st.statusline_last_ms) })}{#if st.statusline_chained}{' '}<span class="trail">{t('cap.statusline.chained')}</span>{/if}
                {:else}<span class="subtle">{t('common.off')}</span>{/if}
              {:else}
                {#if on && st.otel_listening}<Icon name="check" size={13} /> {t('cap.otel.ok', { port: st.otel_port, n: fmtInt(st.otel_events), t: ago(st.otel_last_ms) })}
                {:else if on || st.otel_error}<Icon name="warning" size={13} /> <span class="msg">{st.otel_error ? explain('otel', st.otel_error, false) : t('cap.otel.notListening')}</span>
                {:else}<span class="subtle">{t('common.off')}</span>{/if}
              {/if}
            </span>
          </div>
          <Toggle checked={on} label={t(`cap.${kind}.name`)} disabled={busy !== null} onchange={(v) => toggle(kind, v)} />
        </div>

        {#if on && (kind === 'claude' || kind === 'codex' || kind === 'antigravity')}
          <div class="ctrl small">
            <span class="subtle">{t('cap.interval')}</span>
            {#key unsaved}
              <Select label={listText([t(`cap.${kind}.name`), t('cap.interval')])} value={String(every(kind))} options={steps(kind)} onchange={(v) => setEvery(kind, Number(v))} />
            {/key}
            {#if kind === 'claude'}<span class="subtle">{t('cap.claude.idle')}</span>{/if}
            {#if everyError[kind]}<Icon name="warning" size={13} /> <span class="msg">{everyError[kind]}</span>{/if}
          </div>
        {/if}

        {#if kind === 'statusline' && on && app.settings}
          <div class="ctrl small">
            <Toggle small checked={app.settings.statusline_cost} label={t('cap.statusline.cost')} onchange={(v) => saveSettings({ statusline_cost: v })} />
            <span class="subtle">{t('cap.statusline.cost.help')}</span>
          </div>
        {/if}

        {#if asking === kind && (kind === 'statusline' || kind === 'otel')}
          <div class="consent-wrap">
            <ConsentPanel
              title={t(`cap.${kind}.ask.title`)}
              when={t(`cap.${kind}.ask.when`)}
              scope={t(`cap.${kind}.ask.scope`)}
              files={t(`cap.${kind}.changes`)}
              paths={st.settings_file ? [st.settings_file] : []}
              requests={t(`cap.${kind}.ask.requests`)}
              off={t(`cap.${kind}.ask.off`)}
              okLabel={t('refresh.consent.ok')}
              busy={busy === kind}
              error={note[kind] && !note[kind].ok ? note[kind].text : ''}
              oncancel={(e) => backToSwitch(e, () => ((asking = null), delete note[kind]), () => asking !== kind, opener)}
              onconfirm={(e) => backToSwitch(e, () => applyToggle(kind, true), () => asking !== kind, opener)}
            />
          </div>
        {/if}
        {#if on && busy !== kind && signIn(kind) && (kind === 'claude' || kind === 'codex' || kind === 'antigravity')}
          <SignInSteps {kind} binary={st[kind].binary} />
        {/if}
        {#if note[kind] && asking !== kind}
          <p class="note small" class:bad={!note[kind].ok}>{note[kind].text}</p>
        {/if}

        <details class="method-details">
          <summary>{t('sources.details')}</summary>
          <div class="details-body">
            <p class="subtle small">{t(`cap.${kind}.what`)}</p>
            <dl>
              <dt>{t('cap.changes')}</dt>
              <dd>
                {#if kind === 'codex' || kind === 'claude' || kind === 'antigravity'}{t(`cap.${kind}.changes`)}
                {:else}{t(`cap.${kind}.changes`)} <code>{st.settings_file}</code>{/if}
              </dd>
            </dl>
            <p class="subtle small risk icon-text"><Icon name="info" size={12} /> {t(`cap.${kind}.note`)}</p>
          </div>
        </details>
      </div>
    {/each}
  {/if}
</section>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .lead {
    margin: 6px 0 12px;
    max-width: 760px;
  }
  .method {
    border: 0.5px solid var(--hairline);
    border-radius: 12px;
    padding: 12px 16px;
    margin-top: 10px;
    background: var(--surface);
    transition: border-color var(--dur) var(--ease);
  }
  .method.on {
    border-color: color-mix(in srgb, var(--accent) 45%, var(--hairline));
  }
  .top {
    display: flex;
    gap: 16px;
    align-items: flex-start;
  }
  .txt {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .status {
    color: var(--ink-2);
    display: flex;
    align-items: flex-start;
    gap: 5px;
    flex-wrap: wrap;
  }
  .status > :global(svg) {
    height: 1lh;
  }
  .status > .spin {
    align-self: center;
  }
  .ctrl {
    margin-top: 10px;
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .method-details {
    margin-top: 8px;
  }
  .method-details summary {
    cursor: pointer;
    font-size: 12px;
    color: var(--ink-3);
    user-select: none;
    list-style: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .method-details summary::-webkit-details-marker {
    display: none;
  }
  .method-details summary::before {
    content: '▸';
    font-size: 10px;
    transition: transform var(--dur) var(--ease);
  }
  .method-details[open] summary::before {
    transform: rotate(90deg);
  }
  .method-details summary:hover {
    color: var(--ink-2);
  }
  .details-body {
    margin-top: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  dl {
    display: grid;
    grid-template-columns: 110px 1fr;
    gap: 4px 12px;
    margin: 0;
    font-size: 12.5px;
  }
  dt {
    color: var(--ink-3);
  }
  dd {
    margin: 0;
    color: var(--ink-2);
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }
  .install {
    flex-basis: 100%;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 6px;
  }
  .msg {
    flex: 1 1 0;
    min-width: 0;
  }
  code {
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 11.5px;
    word-break: break-all;
  }
  .consent-wrap {
    margin-top: 12px;
  }
  .note {
    margin-top: 10px;
    color: var(--good-ink);
  }
  .note.bad {
    color: var(--bad-ink);
  }
  .risk {
    display: flex;
    gap: 5px;
    align-items: flex-start;
  }
  .spin {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    border: 2px solid var(--hairline-strong);
    border-top-color: var(--accent);
    animation: sp 0.8s linear infinite;
  }
  @keyframes sp {
    to {
      transform: rotate(360deg);
    }
  }
</style>
