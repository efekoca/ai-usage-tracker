<script lang="ts">
  import { accountOf, app, markTint, navigate, tint } from '../lib/store.svelte'
  import { api, type CaptureKind, type CaptureStatus, type LimitView } from '../lib/api'
  import { fmtCompact, fmtDec, fmtDuration, fmtLimit, fmtMoney, fmtPct, fmtTime, fmtWhen, has, limitName, limitShown, t, windowLabel } from '../lib/i18n.svelte'
  import { rowKind, type LimitGroup } from '../lib/limitRows'
  import AccuracyBadge from './AccuracyBadge.svelte'
  import BrandIcon from './BrandIcon.svelte'
  import Icon from './Icon.svelte'

  let { group, capture = null, onchanged }: { group: LimitGroup; capture?: CaptureStatus | null; onchanged?: () => void } = $props()

  let now = $state(Date.now())
  $effect(() => {
    const id = setInterval(() => (now = Date.now()), 30_000)
    return () => clearInterval(id)
  })

  const KIND: Record<string, CaptureKind> = { anthropic: 'claude', openai: 'codex', google: 'antigravity' }
  const kind = $derived(KIND[group.provider])
  // the limit reading of the provider, switched on from here, reads only the account in use
  const readingOff = $derived(!!capture && !!kind && group.active && capture[`${kind}_poll` as 'claude_poll'] === false)
  let busy = $state(false)
  async function turnOn() {
    busy = true
    try {
      await api.setCapture(kind, true)
      onchanged?.()
    } catch {
      navigate(`sources:${kind}`, { from: true })
    } finally {
      busy = false
    }
  }

  const acct = $derived(group.rows.length ? accountOf(group.rows[0]) : '')
  const mode = $derived(app.settings?.limit_display ?? 'used')
  const warnAt = $derived(app.settings?.widget.warn_at ?? 70)
  const highAt = $derived(app.settings?.widget.high_at ?? 90)
  const color = $derived(tint(group.provider))
  // 99.5 already prints as 100 %, so it counts as full here too
  const level = (pct: number) => (pct >= 99.5 ? 'full' : pct >= highAt ? 'high' : pct >= warnAt ? 'warn' : 'ok')
  const ago = (ms: number | null) => (ms === null ? '' : fmtDuration(now - ms))
  const newestObserved = $derived.by(() => {
    const times = group.rows.map((r) => r.observed_ms).filter((ms): ms is number => ms !== null)
    return times.length ? Math.max(...times) : null
  })

  let open = $state(false)
  const details = (l: LimitView) => {
    const k = rowKind(l)
    const f = l.forecast
    return {
      forecast: k === 'current' && f && f.kind !== 'fills' && (l.used_pct ?? 0) < 99.5 ? f : null,
      behind: l.state === 'behind' && k === 'outdated',
      source: has(`limits.source.${l.source}`) ? t(`limits.source.${l.source}`) : '',
      usage: l.local_usage && l.window_usage.events > 0 ? l.window_usage : null,
      projects: l.projects.length || l.unlogged_pct !== null,
    }
  }
  const more = $derived(group.rows.map((l) => ({ l, d: details(l) })).filter(({ d }) => d.forecast || d.behind || d.source || d.usage || d.projects))
  const id = $derived(`limit-more-${group.key.replace(/[^a-z0-9]/gi, '-')}`)
</script>

<section class="card limit">
  <div class="who">
    <!-- brand names: uppercase with English rules so Antigravity does not become ANTİGRAVİTY in Turkish -->
    <span class="prov" lang="en"><BrandIcon provider={group.provider} size={13} color={markTint(group.provider)} />{limitName(group.provider, group.limit_id)}</span>
    {#if acct}<span class="acct" title={acct}>{acct}</span>{/if}
    {#if group.plan}<span class="pill">{group.plan}</span>{/if}
    {#if acct && group.active}<span class="pill in-use">{t('accounts.inUse')}</span>{/if}
    {#if newestObserved}<span class="spacer"></span><span class="when">{t('limits.observed', { t: ago(newestObserved) })}</span>{/if}
  </div>

  {#if group.rows.length === 0}
    <div class="wrow">
      <div class="top"><span class="val muted">{t('limits.row.first')}</span></div>
      {#if kind}<div class="acts"><button class="btn ghost small" onclick={() => navigate(`sources:${kind}`, { from: true })}>{t('limits.row.source')}</button></div>{/if}
    </div>
  {/if}

  {#each group.rows as l (l.window + l.source)}
    {@const k = rowKind(l)}
    {@const used = Math.max(0, Math.min(100, l.used_pct ?? 0))}
    {@const name = windowLabel(l.window)}
    <div class="wrow {k}">
      <div class="top">
        <span class="wname">{name}</span>
        {#if k === 'current' || k === 'estimate'}
          <b class="val num">{k === 'estimate' ? '≈ ' : ''}{fmtLimit(used, mode)}</b>
        {:else if k === 'outdated'}
          <span class="val num muted" title={t('limits.state.behind.help')}>{#if l.observed_ms}{t('limits.row.ago', { t: ago(l.observed_ms) })}{' '}{/if}{fmtLimit(used, mode)}</span>
        {:else if k === 'locked'}
          <span class="val muted icon-text"><Icon name="lock" size={13} />{t('limits.row.locked')}</span>
        {:else if k === 'unused'}
          <span class="val muted">{t('limits.row.unused')}</span>
        {:else}
          <span class="val muted">{l.state === 'reset' ? t('limits.row.waiting') : t('limits.row.noPct')}</span>
        {/if}
        <span class="spacer"></span>
        {#if k === 'current' && l.resets_at}
          <span class="when" title={fmtTime(l.resets_at * 1000)}>{t('limits.resetsIn', { t: fmtDuration(l.resets_at * 1000 - now) })}</span>
        {:else if (k === 'current' || k === 'waiting') && l.observed_ms}
          <span class="when">{t('limits.observed', { t: ago(l.observed_ms) })}</span>
        {:else if k === 'estimate'}
          <span class="when">{t('limits.row.estimate')}</span>
        {/if}
      </div>
      <!-- only a value read now or estimated fills the bar; an older one shows faded, and none shows no bar, so nothing unknown reads as 0 % -->
      {#if k === 'current' || k === 'estimate' || k === 'outdated'}
        <div class="track" role="meter" aria-label={name} aria-valuemin="0" aria-valuemax="100" aria-valuenow={limitShown(used, mode)} aria-valuetext={fmtLimit(used, mode)}>
          <span class="fill {k === 'outdated' ? 'old' : level(used)}" style:width="{limitShown(used, mode)}%" style:--fill={color}></span>
        </div>
      {/if}
      {#if k === 'current' && l.forecast?.kind === 'fills' && l.forecast.fills_at_ms && used < 99.5}
        <p class="fills icon-text" title={t('forecast.help')}>
          <Icon name="warning" size={13} />{t('forecast.fills', { t: fmtWhen(l.forecast.fills_at_ms), d: fmtDuration((l.resets_at ?? 0) * 1000 - l.forecast.fills_at_ms) })}
        </p>
      {/if}
      {#if (k === 'outdated' && readingOff) || k === 'estimate'}
        <div class="acts">
          {#if k === 'estimate'}
            <button class="btn ghost small" onclick={() => navigate('limits:plans-estimates', { from: true })}>{t('limits.row.editEstimate')}</button>
          {:else}
            <button class="btn small" disabled={busy} onclick={turnOn}>{t('limits.row.turnOn')}</button>
          {/if}
        </div>
      {/if}
    </div>
  {/each}

  {#if more.length}
    <button class="more" aria-expanded={open} aria-controls={id} onclick={() => (open = !open)}>
      {t('limits.details')}<span class="chev" class:up={open}><Icon name="chevron" size={11} /></span>
    </button>
    {#if open}
      <div class="details" {id}>
        {#each more as { l, d } (l.window + l.source)}
          <div class="part">
            {#if more.length > 1}<div class="cap">{windowLabel(l.window)}</div>{/if}
            {#if d.forecast}
              {@const f = d.forecast}
              <p class="line icon-text" title={t('forecast.help')}>
                <Icon name={f.kind === 'insufficient' ? 'clock' : 'chart'} size={13} />
                <span>
                  {#if f.kind === 'safe' && f.at_reset_pct !== null}{t('forecast.safe', { pct: fmtLimit(f.at_reset_pct, mode, true) })}{:else if f.kind === 'idle'}{t('forecast.idle')}{:else}{t('forecast.insufficient')}{/if}
                  {#if f.rate_per_hour !== null && f.kind === 'safe'}<span class="subtle trail">{t('forecast.rate', { n: fmtDec(f.rate_per_hour, 1) })}</span>{/if}
                </span>
                <AccuracyBadge kind="estimated" compact />
              </p>
            {/if}
            {#if d.behind}
              <p class="line subtle">
                {l.usage_since.total_tokens > 0 ? `${t('limits.state.behind.since', { n: fmtCompact(l.usage_since.total_tokens) })} ` : ''}{l.provider === 'anthropic' ? t('limits.state.behind.claudeHint') : t('limits.state.behind.hint')}
              </p>
            {/if}
            {#if d.usage}
              <div class="usage">
                <div class="small muted">{t('limits.windowUsage')}</div>
                <div class="nums">
                  <b class="num">{fmtCompact(d.usage.total_tokens)}</b><span class="muted small">{t('metric.tokens')}</span>
                  <span class="spacer"></span>
                  <b class="num">{fmtMoney(d.usage.cost_usd)}</b><span class="muted small">{t('metric.cost')}</span>
                </div>
              </div>
            {/if}
            {#if d.projects}
              <div class="projects">
                <div class="small muted icon-text" title={t('limits.byProject.help')}>{t('limits.byProject')} <AccuracyBadge kind="estimated" compact /></div>
                <ul>
                  {#each l.projects.slice(0, 6) as p (p.unknown_account ? -2 : (p.project_id ?? -1))}
                    <li>
                      <span class="pname">{p.unknown_account ? t('accounts.unknown') : p.project_id === null ? t('projects.noProject') : p.hidden ? `${t('projects.hidden')} #${p.project_id}` : p.name}</span>
                      <span class="bar" aria-hidden="true"><span style="width:{p.share * 100}%"></span></span>
                      <span class="num small">{p.estimated_pct !== null ? `≈ ${fmtPct(p.estimated_pct, 1)}` : `${fmtPct(p.share * 100)}`}</span>
                    </li>
                  {/each}
                  {#if l.unlogged_pct !== null && l.used_pct}
                    <li title={t('limits.unlogged.help')}>
                      <span class="pname muted">{t('limits.unlogged')}</span>
                      <span class="bar" aria-hidden="true"><span style="width:{(l.unlogged_pct / l.used_pct) * 100}%"></span></span>
                      <span class="num small">≈ {fmtPct(l.unlogged_pct, 1)}</span>
                    </li>
                  {/if}
                </ul>
              </div>
            {/if}
            {#if d.source}<div class="src subtle">{d.source}</div>{/if}
          </div>
        {/each}
      </div>
    {/if}
  {/if}
</section>

<style>
  .limit {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin: 0;
  }
  .who {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 8px;
    align-items: center;
  }
  .prov {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    white-space: nowrap;
  }
  .pill {
    font-size: 11px;
    padding: 1px 7px;
    border-radius: 6px;
    background: var(--surface-hover);
    color: var(--ink-2);
    text-transform: capitalize;
  }
  .acct {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-weight: 600;
  }
  .pill.in-use {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--ink);
    text-transform: none;
  }
  .wrow {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .top {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 4px 10px;
  }
  .wname {
    font-weight: 600;
  }
  .val {
    font-size: 15px;
  }
  b.val {
    font-weight: 650;
  }
  .val.muted {
    font-size: 13px;
  }
  .when {
    font-size: 12px;
    color: var(--ink-3);
    white-space: nowrap;
  }
  .spacer {
    flex: 1;
  }
  .track {
    height: 8px;
    border-radius: 4px;
    background: var(--surface-hover);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    border-radius: 4px;
    /* the tool's own color, if picked; warning levels keep theirs */
    background: var(--fill, var(--accent));
    transition: width 600ms var(--ease);
  }
  .fill.warn {
    background: var(--serious);
  }
  .fill.high,
  .fill.full {
    background: var(--critical);
  }
  .fill.old {
    background: var(--ink-3);
    opacity: 0.45;
  }
  .estimate .fill {
    opacity: 0.7;
  }
  .fills {
    margin: 0;
    font-size: 12px;
    color: var(--ink);
  }
  .fills :global(svg) {
    color: var(--serious);
  }
  .acts {
    display: flex;
    gap: 8px;
  }
  .more {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink-2);
    font: inherit;
    font-size: 12.5px;
    font-weight: 500;
    cursor: pointer;
  }
  .more:hover {
    color: var(--ink);
  }
  .chev {
    display: inline-flex;
    transform: rotate(90deg);
    transition: transform var(--dur) var(--ease);
  }
  .chev.up {
    transform: rotate(-90deg);
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding-top: 12px;
    border-top: 0.5px solid var(--hairline);
  }
  .part {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .cap {
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.02em;
    text-transform: uppercase;
    color: var(--ink-3);
  }
  .line {
    margin: 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--ink-2);
  }
  .nums {
    display: flex;
    gap: 6px;
    align-items: baseline;
  }
  .projects ul {
    list-style: none;
    padding: 0;
    margin: 8px 0 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .projects li {
    display: grid;
    grid-template-columns: 1fr 80px 64px;
    gap: 10px;
    align-items: center;
    font-size: 13px;
  }
  .pname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .projects .bar {
    height: 5px;
    border-radius: 3px;
    background: var(--surface-hover);
    overflow: hidden;
  }
  .projects .bar span {
    display: block;
    height: 100%;
    background: var(--ink-3);
  }
  .projects .num {
    text-align: right;
  }
  .src {
    font-size: 11.5px;
  }
</style>
