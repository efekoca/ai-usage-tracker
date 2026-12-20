<script lang="ts" module>
  import { api } from '../lib/api'

  // Antigravity's app or IDE has data on this computer, whatever the period, filter or archive shows: looked up
  // only where the notice could show, again after new data once the last look is half a minute old
  let agOnDisk: { at: number; found: Promise<boolean> } | null = null
  function antigravityOnDisk(): Promise<boolean> {
    if (agOnDisk && Date.now() - agOnDisk.at < 30_000) return agOnDisk.found
    const look: { at: number; found: Promise<boolean> } = { at: Date.now(), found: Promise.resolve(false) }
    look.found = Promise.resolve()
      .then(() => api.detectSources())
      .then(
        (list) => list.some((s) => s.id === 'antigravity' && s.found && s.file_count > 0),
        () => {
          if (agOnDisk === look) agOnDisk = null
          return false
        },
      )
    agOnDisk = look
    return look.found
  }
</script>

<script lang="ts">
  import { app, latest, navigate } from '../lib/store.svelte'
  import { type CaptureStatus, type Provider } from '../lib/api'
  import { errorCode, formatCaptureError } from '../lib/captureError'
  import { onSubscription } from '../lib/plans'
  import { t } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'
  import SignInSteps from './SignInSteps.svelte'

  /** The providers a notice speaks for, so the page leaves out what they already say, and the capture status it read. */
  let { covered = $bindable([]), st = $bindable(null) }: { covered?: Provider[]; st?: CaptureStatus | null } = $props()

  let open = $state<string | null>(null)

  $effect(() => {
    void app.tick
    return latest(
      () => api.captureStatus(),
      (s) => (st = s),
      () => {},
    )
  })

  const sources = $derived(app.settings?.enabled_sources ?? [])
  const live = (provider: string) => app.limits.some((l) => l.provider === provider && l.source !== 'user_threshold')
  // as LIVE_READING_MS: an older reading, even of a week still running, does not hide a sign-out
  const arriving = (provider: string) =>
    app.limits.some((l) => l.provider === provider && l.active && l.source !== 'user_threshold' && l.observed_ms !== null && Date.now() - l.observed_ms < 15 * 60_000)
  // a CLI that is installed and switched on but signed out reads no limits
  const signedOut = $derived(
    !st
      ? []
      : [
          {
            kind: 'claude' as const,
            on:
              st.claude_poll &&
              st.claude_candidates_found &&
              !!st.claude.last_error &&
              errorCode(st.claude.last_error) === 'claude_no_plan_limits' &&
              onSubscription(app.settings, app.accounts, 'anthropic') &&
              sources.some((s) => ['claude_code', 'cowork', 'claude_desktop'].includes(s)) &&
              !arriving('anthropic'),
            binary: st.claude.binary,
          },
          {
            kind: 'codex' as const,
            on:
              st.codex_poll &&
              st.codex_candidates_found &&
              !!st.codex.last_error &&
              ['codex_not_signed_in', 'codex_no_plan_limits'].includes(errorCode(st.codex.last_error)) &&
              onSubscription(app.settings, app.accounts, 'openai') &&
              sources.includes('codex') &&
              !arriving('openai'),
            binary: st.codex.binary,
          },
          {
            kind: 'antigravity' as const,
            on:
              st.antigravity_poll &&
              st.antigravity_candidates_found &&
              !!st.antigravity.last_error &&
              errorCode(st.antigravity.last_error) === 'agy_not_signed_in' &&
              onSubscription(app.settings, app.accounts, 'google') &&
              sources.includes('antigravity') &&
              !arriving('google'),
            binary: st.antigravity.binary,
          },
        ].filter((x) => x.on),
  )
  const agyNotEligible = $derived(
    st &&
      st.antigravity_poll &&
      st.antigravity_candidates_found &&
      st.antigravity.last_error &&
      errorCode(st.antigravity.last_error) === 'agy_not_eligible' &&
      onSubscription(app.settings, app.accounts, 'google') &&
      sources.includes('antigravity') &&
      !arriving('google')
      ? { err: formatCaptureError(st.antigravity.last_error), binary: st.antigravity.binary }
      : null,
  )
  // Antigravity is in use (app or IDE) but only the agy CLI can read its limits
  const agInReport = $derived((app.report?.by_tool ?? []).some((g) => g.key === 'antigravity'))
  const agMissing = $derived(!!st && st.antigravity_poll && !st.antigravity_candidates_found && sources.includes('antigravity') && !live('google'))
  let agFound = $state(false)
  $effect(() => {
    void app.tick
    if (!agMissing || agInReport) return
    let alive = true
    antigravityOnDisk().then((v) => alive && (agFound = v))
    return () => (alive = false)
  })
  const agy = $derived(agMissing && (agInReport || agFound))
  const OF = { claude: 'anthropic', codex: 'openai', antigravity: 'google' } as const
  $effect(() => {
    covered = [...new Set([...signedOut.map((s) => OF[s.kind]), ...(agy || agyNotEligible ? (['google'] as const) : [])])]
  })
</script>

{#if signedOut.length}
  <div class="banner warn col" role="status">
    {#each signedOut as s (s.kind)}
      <div class="line">
        <span class="icon-text"><Icon name="warning" size={16} /><span>{t(`limits.signIn.${s.kind}`)}</span></span>
        <button class="btn small" aria-expanded={open === s.kind} onclick={() => (open = open === s.kind ? null : s.kind)}>{t('limits.signIn.how')}</button>
      </div>
      {#if open === s.kind}<SignInSteps kind={s.kind} binary={s.binary} />{/if}
    {/each}
  </div>
{/if}
{#if agyNotEligible}
  <div class="banner warn col" role="status">
    <div class="line">
      <span class="icon-text"><Icon name="warning" size={16} /><span>{agyNotEligible.err.summary}</span></span>
      <span class="actions">
        {#if agyNotEligible.err.link}
          <button class="btn small" onclick={() => Promise.resolve(api.openUrl(agyNotEligible.err.link!)).catch(() => {})}><Icon name="external" size={13} />{agyNotEligible.err.linkLabel ?? t('cap.err.verifyAccount')}</button>
        {/if}
        <button class="btn small ghost" aria-expanded={open === 'agy_not_eligible'} onclick={() => (open = open === 'agy_not_eligible' ? null : 'agy_not_eligible')}>{t('limits.signIn.how')}</button>
      </span>
    </div>
    {#if open === 'agy_not_eligible'}<SignInSteps kind="antigravity" binary={agyNotEligible.binary} />{/if}
  </div>
{/if}
{#if agy}
  <div class="banner" role="status">
    <span class="icon-text"><Icon name="info" size={16} /><span>{t('limits.agyMissing')}</span></span>
    <button class="btn small" onclick={() => navigate('sources:antigravity', { from: true })}>{t('limits.agyMissing.action')}</button>
  </div>
{/if}

<style>
  .banner {
    align-items: center;
    margin-bottom: 16px;
  }
  .banner.col {
    flex-direction: column;
    align-items: stretch;
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
  }
  .actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
