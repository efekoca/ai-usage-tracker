<script lang="ts">
  import { onMount } from 'svelte'
  import { app, markTint, saveSettings } from '../lib/store.svelte'
  import { api, type CaptureKind, type CaptureStatus } from '../lib/api'
  import { backToSwitch } from '../lib/focus'
  import { fmtDuration, fmtInt, has, listText, t } from '../lib/i18n.svelte'
  import { errorCode, formatCaptureError, splitErrorCode, type CaptureErrorView } from '../lib/captureError'
  import { formatError, type FormattedError } from '../lib/errorFormat'
  import Toggle from './Toggle.svelte'
  import Select from './Select.svelte'
  import Icon from './Icon.svelte'
  import BrandIcon from './BrandIcon.svelte'
  import Explain from './Explain.svelte'
  import SignInSteps from './SignInSteps.svelte'
  import ConsentPanel from './ConsentPanel.svelte'
  import ErrorDetails from './ErrorDetails.svelte'

  let st = $state<CaptureStatus | null>(null)
  let busy = $state<string | null>(null)
  let asking = $state<'statusline' | 'otel' | null>(null)
  let opener: HTMLElement | null = null
  let note = $state<Record<string, { ok: true; text: string } | { ok: false; err: CaptureErrorView }>>({})
  let detailOpen = $state<Record<string, boolean>>({})
  let now = $state(Date.now())
  let loadFailed = $state('')

  // the interval, data changes and toggles all load; only the newest answer is shown
  let gen = 0
  async function load() {
    const mine = ++gen
    try {
      const s = await api.captureStatus()
      if (mine === gen) {
        st = s
        loadFailed = ''
        now = Date.now()
      }
    } catch (e) {
      // the next tick tries again; until the first answer the reason shows in place of the list
      if (mine === gen) loadFailed = String(e)
    }
  }
  // the effect reads once on opening and on each data change; the interval keeps the times fresh
  onMount(() => {
    const id = setInterval(load, 10_000)
    return () => clearInterval(id)
  })
  $effect(() => {
    void app.tick
    load()
  })

  function explainOk(raw: string): string {
    const [code, detail] = splitErrorCode(raw)
    return has(`cap.msg.${code}`) ? t(`cap.msg.${code}`, { detail }) : t('settings.data.done')
  }

  async function applyToggle(kind: CaptureKind, on: boolean) {
    busy = kind
    try {
      const r = await api.setCapture(kind, on)
      note[kind] = { ok: true, text: explainOk(r) }
      if (asking === kind) asking = null
    } catch (e) {
      note[kind] = { ok: false, err: formatCaptureError(String(e)) }
    } finally {
      busy = null
      await load()
    }
  }
  // statusline and otel edit Claude Code's settings file, so turning them on asks first
  function toggle(kind: CaptureKind, on: boolean) {
    if (on && (kind === 'statusline' || kind === 'otel')) {
      delete note[kind]
      // this method's own switch: a click does not focus a button in every web view, and the methods share one card
      opener = document.getElementById(`sources-${kind}`)?.querySelector<HTMLElement>('button[role=switch]') ?? null
      asking = kind
      return
    }
    if (!on && asking === kind) asking = null
    applyToggle(kind, on)
  }
  async function install(kind: 'claude' | 'codex' | 'antigravity') {
    busy = kind
    try {
      note[kind] = { ok: true, text: explainOk(await api.installCli(kind)) }
    } catch (e) {
      note[kind] = { ok: false, err: formatCaptureError(String(e)) }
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
  let everyError = $state<Record<string, FormattedError>>({})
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
      const f = formatCaptureError(String(e))
      everyError[kind] = { summary: f.summary, detail: f.detail }
    }
  }
  const loadErr = $derived(loadFailed ? formatCaptureError(loadFailed) : null)
  const GUIDES = {
    claude: 'https://code.claude.com/docs/en/setup',
    codex: 'https://learn.chatgpt.com/docs/codex/cli',
    antigravity: 'https://antigravity.google/docs/getting-started?tab=cli',
  }
  // a Codex with an API key has no limits until it signs in with ChatGPT
  const SIGN_IN = { claude: ['claude_no_plan_limits'], codex: ['codex_not_signed_in', 'codex_no_plan_limits'], antigravity: ['agy_not_signed_in'] } as const
  const signIn = (kind: string) =>
    !!st &&
    (kind === 'claude' || kind === 'codex' || kind === 'antigravity') &&
    !missing(kind) &&
    !!st[kind].last_error &&
    (SIGN_IN[kind] as readonly string[]).includes(errorCode(st[kind].last_error))
  const missing = (kind: string) =>
    !!st && ((kind === 'claude' && !st.claude_candidates_found) || (kind === 'codex' && !st.codex_candidates_found) || (kind === 'antigravity' && !st.antigravity_candidates_found))
  const ago = (ms: number | null | undefined) => (ms ? t('cap.ago', { t: fmtDuration(now - ms) }) : t('cap.never'))
  function activeError(kind: CaptureKind, on: boolean): CaptureErrorView | null {
    if (!st || busy === kind) return null
    if (kind === 'claude' || kind === 'codex' || kind === 'antigravity') {
      return on && !missing(kind) && st[kind].last_error ? formatCaptureError(st[kind].last_error) : null
    }
    return kind === 'otel' && st.otel_error ? formatCaptureError(st.otel_error) : null
  }
</script>

{#snippet installRow(kind: 'claude' | 'codex' | 'antigravity')}
  <span class="install">
    <button class="btn small primary" disabled={busy !== null} onclick={() => install(kind)}><Icon name="download" size={13} />{t(`cap.${kind}.install`)}</button>
    <button class="btn small ghost" onclick={() => Promise.resolve(api.openUrl(GUIDES[kind])).catch(() => {})}><Icon name="external" size={13} />{t('cap.install.guide')}</button>
  </span>
{/snippet}

{#snippet errorCallout(id: string, err: CaptureErrorView)}
  <div class="err-box small" role="alert">
    <span class="err-icon" aria-hidden="true"><Icon name="warning" size={15} /></span>
    <div class="err-body">
      <p class="err-text">{err.summary}</p>
      {#if err.link || err.detail}
        <div class="err-actions">
          {#if err.link}
            <button class="btn small" onclick={() => Promise.resolve(api.openUrl(err.link!)).catch(() => {})}><Icon name="external" size={13} />{err.linkLabel ?? t('cap.err.openLink')}</button>
          {/if}
          {#if err.detail}
            <button class="btn small ghost" aria-expanded={!!detailOpen[id]} onclick={() => (detailOpen[id] = !detailOpen[id])}>
              {t(detailOpen[id] ? 'cap.err.hideDetails' : 'cap.err.details')}
            </button>
          {/if}
        </div>
        {#if err.detail && detailOpen[id]}
          <pre class="err-detail">{err.detail}</pre>
        {/if}
      {/if}
    </div>
  </div>
{/snippet}

<section class="card cap-card">
  <div class="head">
    <h2>{t('cap.title')} <Explain text={t('cap.lead.more')} /></h2>
  </div>
  <p class="subtle small lead">{t('cap.lead')}</p>

  {#if st}
    <div class="methods">
      {#each [['claude', st.claude_poll], ['codex', st.codex_poll], ['antigravity', st.antigravity_poll], ['statusline', st.statusline], ['otel', st.otel]] as const as [kind, on] (kind)}
        {@const err = activeError(kind, on)}
        <div class="method" class:dim={!on} id="sources-{kind}">
          <div class="top">
            <span class="tile" aria-hidden="true">
              {#if kind === 'claude'}<BrandIcon provider="anthropic" size={17} color={markTint('anthropic')} always />
              {:else if kind === 'codex'}<BrandIcon provider="openai" size={17} color={markTint('openai')} always />
              {:else if kind === 'antigravity'}<BrandIcon provider="google" size={17} color={markTint('google')} always />
              {:else if kind === 'statusline'}<Icon name="terminal" size={16} />
              {:else}<Icon name="captured" size={16} />{/if}
            </span>
            <div class="txt">
              <div class="title-line">
                <span class="with-help">
                  <b>{t(`cap.${kind}.name`)}</b>
                  <Explain wide label={t('sources.details')}>
                    <p>{t(`cap.${kind}.what`)}</p>
                    <p class="pop-meta">
                      <b>{t('cap.changes')}:</b>
                      {#if kind === 'codex' || kind === 'claude' || kind === 'antigravity'}{t(`cap.${kind}.changes`)}
                      {:else}{t(`cap.${kind}.changes`)} <code>{st.settings_file}</code>{/if}
                    </p>
                    <p class="pop-note">{t(`cap.${kind}.note`)}</p>
                  </Explain>
                </span>
                {#if busy === kind}
                  <span class="status-inline small"><span class="spin" aria-hidden="true"></span> {t(missing(kind) ? `cap.${kind}.installing` : 'cap.working')}</span>
                {:else if kind === 'claude' || kind === 'codex' || kind === 'antigravity'}
                  {#if missing(kind)}<span class="badge off">{t(`cap.${kind}.notInstalled`)}</span>
                  {:else if err}<span class="badge warn"><Icon name="warning" size={12} /><span>{err.badge}</span></span>
                  {:else if on}<span class="badge ok">{t('cap.codex.ok', { t: ago(st[kind].last_ok_ms) })}</span>
                  {:else}<span class="badge off">{t('common.off')}</span>{/if}
                {:else if kind === 'statusline'}
                  {#if on}<span class="badge ok">{t('cap.statusline.ok', { t: ago(st.statusline_last_ms) })}{#if st.statusline_chained}{' '}{t('cap.statusline.chained')}{/if}</span>
                  {:else}<span class="badge off">{t('common.off')}</span>{/if}
                {:else}
                  {#if on && st.otel_listening}<span class="badge ok">{t('cap.otel.ok', { port: st.otel_port, n: fmtInt(st.otel_events), t: ago(st.otel_last_ms) })}</span>
                  {:else if err}<span class="badge warn"><Icon name="warning" size={12} /><span>{err.badge}</span></span>
                  {:else if on}<span class="badge warn"><Icon name="warning" size={12} /><span>{t('cap.otel.notListening')}</span></span>
                  {:else}<span class="badge off">{t('common.off')}</span>{/if}
                {/if}
              </div>
              {#if busy !== kind && ((kind === 'claude' && !st.claude_candidates_found) || (kind === 'codex' && !st.codex_candidates_found) || (kind === 'antigravity' && !st.antigravity_candidates_found))}
                {@render installRow(kind)}
              {/if}
            </div>
            <div class="right-ctrl">
              {#if on && (kind === 'claude' || kind === 'codex' || kind === 'antigravity')}
                <div class="interval">
                  <Select label={listText([t(`cap.${kind}.name`), t('cap.interval')])} value={String(every(kind))} options={steps(kind)} onchange={(v) => setEvery(kind, Number(v))} />
                </div>
              {/if}
              <Toggle checked={on} label={t(`cap.${kind}.name`)} disabled={busy !== null} onchange={(v) => toggle(kind, v)} />
            </div>
          </div>

          {#if err}
            {@render errorCallout(kind, err)}
          {/if}

          {#if on && kind === 'claude'}
            <p class="sub-hint subtle small">{t('cap.claude.idle')}</p>
          {/if}
          {#if everyError[kind]}
            <div class="sub-hint">
              <ErrorDetails summary={everyError[kind].summary} detail={everyError[kind].detail} role="alert" />
            </div>
          {/if}

          {#if kind === 'statusline' && on && app.settings}
            <div class="sub-box small">
              <span class="subtle">{t('cap.statusline.cost.help')}</span>
              <Toggle
                small
                checked={app.settings.statusline_cost}
                label={t('cap.statusline.cost')}
                onchange={(v) =>
                  saveSettings({ statusline_cost: v }).then(
                    () => {
                      delete everyError.statusline
                    },
                    (e) => {
                      everyError.statusline = formatError(e)
                    },
                  )}
              />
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
                busy={busy !== null}
                error={note[kind] && !note[kind].ok ? note[kind].err.summary : ''}
                errorDetail={note[kind] && !note[kind].ok ? note[kind].err.detail : null}
                errorLink={note[kind] && !note[kind].ok ? note[kind].err.link : null}
                errorLinkLabel={note[kind] && !note[kind].ok ? note[kind].err.linkLabel : null}
                oncancel={(e) => backToSwitch(e, () => ((asking = null), delete note[kind]), () => asking !== kind, opener)}
                onconfirm={(e) => backToSwitch(e, () => applyToggle(kind, true), () => asking !== kind, opener)}
              />
            </div>
          {/if}
          {#if on && busy !== kind && signIn(kind) && (kind === 'claude' || kind === 'codex' || kind === 'antigravity')}
            <div class="sub-indent"><SignInSteps {kind} binary={st[kind].binary} /></div>
          {/if}
          {#if note[kind] && asking !== kind}
            {#if note[kind].ok}
              <p class="note small" role="status">{note[kind].text}</p>
            {:else if !err || note[kind].err.summary !== err.summary}
              {@render errorCallout(`${kind}:note`, note[kind].err)}
            {/if}
          {/if}
        </div>
      {/each}
    </div>
  {:else if loadErr}
    <div class="load-err">
      <ErrorDetails summary={loadErr.summary} detail={loadErr.detail} link={loadErr.link} linkLabel={loadErr.linkLabel} variant="callout" role="alert" />
    </div>
  {:else}
    <p class="muted small">{t('common.loading')}</p>
  {/if}
</section>

<style>
  .cap-card {
    padding: 18px 20px 8px;
    margin-bottom: 16px;
  }
  .head h2 {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .lead {
    margin: 6px 0 12px;
  }
  .methods {
    display: flex;
    flex-direction: column;
  }
  .method {
    padding: 13px 0;
    border-top: 0.5px solid var(--hairline);
  }
  .top {
    display: flex;
    gap: 14px;
    align-items: center;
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
  .method.dim .tile {
    color: var(--ink-3);
  }
  .txt {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  .title-line {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .title-line b {
    font-size: 14px;
    font-weight: 600;
  }
  .right-ctrl {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .status-inline {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--ink-2);
  }
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 8px;
    border-radius: 6px;
    font-size: 11.5px;
    font-weight: 500;
    background: var(--surface-2);
    color: var(--ink-2);
    max-width: 100%;
  }
  .badge.ok {
    background: color-mix(in srgb, var(--good-ink) 14%, transparent);
    color: var(--good-ink);
  }
  .badge.warn {
    background: color-mix(in srgb, var(--serious) 15%, transparent);
    color: var(--warn-ink);
  }
  .badge.off {
    color: var(--ink-3);
  }
  .err-box {
    margin: 10px 0 0 50px;
    padding: 10px 12px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--serious) 10%, transparent);
    border: 0.5px solid color-mix(in srgb, var(--serious) 28%, transparent);
    display: flex;
    align-items: flex-start;
    gap: 9px;
  }
  .err-icon {
    flex: none;
    color: var(--warn-ink);
    margin-top: 2px;
    display: grid;
  }
  .err-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .err-text {
    margin: 0;
    line-height: 1.45;
    color: var(--ink);
    overflow-wrap: anywhere;
  }
  .err-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }
  .err-detail {
    margin: 0;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink-2);
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 11px;
    line-height: 1.45;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 150px;
    overflow: auto;
  }
  .install {
    flex-basis: 100%;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 4px;
  }
  .sub-hint {
    margin: 6px 0 0 50px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .load-err {
    margin: 4px 0 12px;
    min-width: 0;
  }
  .sub-box {
    margin: 10px 0 0 50px;
    padding: 9px 12px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .sub-indent {
    margin-left: 50px;
  }
  .consent-wrap {
    margin-top: 12px;
  }
  .note {
    margin: 8px 0 0 50px;
    color: var(--good-ink);
  }
  .pop-meta {
    margin-top: 6px;
    color: var(--ink-2);
  }
  .pop-meta b {
    font-weight: 600;
    color: var(--ink);
  }
  .pop-note {
    margin-top: 6px;
    color: var(--ink-3);
  }
  code {
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 11px;
    word-break: break-all;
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
  /* the switch stays beside the name; only when there is no room does it move under the text, lined up with it */
  @container main (max-width: 460px) {
    .top {
      flex-wrap: wrap;
    }
    .right-ctrl {
      width: 100%;
      padding-left: 50px;
    }
  }
</style>
