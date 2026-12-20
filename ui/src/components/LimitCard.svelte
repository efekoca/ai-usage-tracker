<script lang="ts">
  import { accountOf, app, markTint, navigate, tint } from '../lib/store.svelte'
  import { api, type CaptureKind, type CaptureStatus, type LimitView } from '../lib/api'
  import { fmtCompact, fmtDec, fmtDuration, fmtLimit, fmtMoney, fmtPct, fmtWhen, has, limitName, limitShown, limitWindow, t, windowLabel } from '../lib/i18n.svelte'
  import { elapsedPct, kindAt, type LimitGroup } from '../lib/limitRows'
  import AccuracyBadge from './AccuracyBadge.svelte'
  import BrandIcon from './BrandIcon.svelte'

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
  const left = $derived(mode === 'remaining')
  const warnAt = $derived(app.settings?.widget.warn_at ?? 70)
  const highAt = $derived(app.settings?.widget.high_at ?? 90)
  const color = $derived(tint(group.provider))
  const ago = (ms: number | null) => (ms === null ? '' : fmtDuration(now - ms))
  // the tool's own color, if picked; warning levels keep theirs. 99.5 already prints as 100 %, so it counts as full
  const paint = (pct: number) => (pct >= 99.5 || pct >= highAt ? 'var(--critical)' : pct >= warnAt ? 'var(--serious)' : color)
  const newestObserved = $derived.by(() => {
    const times = group.rows.map((r) => r.observed_ms).filter((ms): ms is number => ms !== null)
    return times.length ? Math.max(...times) : null
  })

  /** A current window on its runway: what is used, where this pace ends at the reset, and how far the window has run. */
  function runway(l: LimitView) {
    const used = Math.max(0, Math.min(100, l.used_pct ?? 0))
    const f = l.forecast
    const full = used >= 99.5
    const fillsAt = !full && f?.kind === 'fills' ? f.fills_at_ms : null
    const atReset = !full && f?.kind === 'safe' && f.at_reset_pct !== null ? Math.max(used, Math.min(100, f.at_reset_pct)) : null
    const tight = atReset !== null && atReset >= highAt
    const end = fillsAt !== null ? 100 : (atReset ?? used)
    const ran = elapsedPct(l, now)
    const ahead =
      fillsAt !== null
        ? t('forecast.fills', { t: fmtWhen(fillsAt), d: fmtDuration((l.resets_at ?? 0) * 1000 - fillsAt) })
        : atReset !== null
          ? t('forecast.safe', { pct: fmtLimit(atReset, mode, true) })
          : !full && f?.kind === 'idle'
            ? t('forecast.idle')
            : !full && f?.kind === 'insufficient'
              ? t('forecast.insufficient')
              : ''
    return {
      used,
      full,
      bad: fillsAt !== null || tight,
      fills: fillsAt !== null,
      ahead,
      fillW: left ? 100 - used : used,
      projL: left ? 100 - end : used,
      projW: end - used,
      mark: ran === null ? null : left ? 100 - ran : ran,
      ran: ran === null ? '' : t(left ? 'limits.pace.remaining' : 'limits.pace.used', { time: fmtPct(left ? 100 - ran : ran), pct: fmtPct(limitShown(used, mode)) }),
    }
  }

  let open = $state(false)
  const details = (l: LimitView) => {
    const k = kindAt(l, now)
    const f = l.forecast
    return {
      rate: k === 'current' && (l.used_pct ?? 0) < 99.5 && f && (f.kind === 'safe' || f.kind === 'fills') ? f.rate_per_hour : null,
      behind: l.state === 'behind' && (k === 'outdated' || k === 'current'),
      source: has(`limits.source.${l.source}`) ? t(`limits.source.${l.source}`) : '',
      usage: l.local_usage && l.window_usage.events > 0 ? l.window_usage : null,
      projects: l.projects.length || l.unlogged_pct !== null,
    }
  }
  const more = $derived(group.rows.map((l) => ({ l, d: details(l) })).filter(({ d }) => d.rate !== null || d.behind || d.source || d.usage || d.projects))
  const id = $derived(`limit-more-${group.key.replace(/[^a-z0-9]/gi, '-')}`)
</script>

<section class="card limit">
  <header class="who">
    <BrandIcon provider={group.provider} size={14} color={markTint(group.provider)} />
    <span class="prov">{limitName(group.provider, group.limit_id)}</span>
    {#if acct}<span class="acct" title={acct}>{acct}</span>{/if}
    {#if group.plan}<span class="plan">{group.plan}</span>{/if}
    {#if acct && group.active}<span class="in-use">{t('accounts.inUse')}</span>{/if}
    <span class="spacer"></span>
    {#if newestObserved}<span class="seen">{t('limits.observed', { t: ago(newestObserved) })}</span>{/if}
    {#if more.length}
      <button type="button" class="txt" aria-expanded={open} aria-controls={id} onclick={() => (open = !open)}>{t('limits.details')}</button>
    {/if}
  </header>

  {#if group.rows.length === 0}
    <div class="wrow">
      <div class="wname"></div>
      <div class="lane">
        <div class="caption">
          <span class="note">{t('limits.row.first')}</span>
          <span class="spacer"></span>
          {#if kind}<button type="button" class="act" onclick={() => navigate(`sources:${kind}`, { from: true })}>{t('limits.row.source')}</button>{/if}
        </div>
      </div>
      <div class="side"></div>
    </div>
  {/if}

  {#each group.rows as l (l.window + l.source)}
    {@const k = kindAt(l, now)}
    {@const name = windowLabel(l.window)}
    {@const r = runway(l)}
    <div class="wrow {k}">
      <div class="wname">
        <span class="label">{name}</span>
        {#if k === 'current' && l.resets_at}
          <span class="sub num">{t('limits.resetsIn', { t: fmtDuration(l.resets_at * 1000 - now) })}</span>
          <span class="sub num">{fmtWhen(l.resets_at * 1000)}</span>
        {:else if k === 'current' && l.observed_ms}
          <span class="sub">{t('limits.observed', { t: ago(l.observed_ms) })}</span>
        {/if}
      </div>

      <div class="lane">
        <!-- only a value read now or estimated fills the bar; an older one shows hatched, and none shows no bar, so nothing unknown reads as 0 % -->
        {#if k === 'current' || k === 'estimate' || k === 'outdated'}
          <div class="runway" role="meter" aria-label={limitWindow(limitName(group.provider, group.limit_id, acct), l.window)} aria-valuemin="0" aria-valuemax="100" aria-valuenow={limitShown(r.used, mode)} aria-valuetext={fmtLimit(r.used, mode)}>
            <div class="track">
              <span class="fill" class:old={k === 'outdated'} style:width="{r.fillW}%" style:--fill={paint(r.used)}></span>
              {#if k === 'current' && r.projW > 0}
                <!-- shown as what is left, the pace eats into the fill instead of running past it -->
                <span class="proj" class:eat={left} style:left="{r.projL}%" style:width="{r.projW}%" style:--fill={r.bad ? 'var(--serious)' : paint(r.used)}></span>
              {/if}
            </div>
            {#if k === 'current' && r.fills}<span class="cap" class:start={left}></span>{/if}
            {#if k === 'current' && r.mark !== null}<span class="mark" style:left="{r.mark}%" title={r.ran || undefined}></span>{/if}
          </div>
        {/if}
        <div class="caption">
          {#if k === 'current'}
            <!-- a model's own week says what it counts in place of the pace, on a line of its own -->
            {#if has(`limits.note.${l.window}`)}
              <span class="own">{t(`limits.note.${l.window}`)}</span>
            {:else}
              {#if r.ran}<span class="num">{r.ran}</span>{/if}
              <span class="spacer"></span>
            {/if}
            {#if r.ahead}<span class="ahead num" class:bad={r.bad} title={t('forecast.help')}>{r.ahead}</span>{/if}
            <!-- a full window read before later use stays full, and turning the reading on still brings a newer value -->
            {#if l.state === 'behind' && readingOff}<button type="button" class="act" disabled={busy} onclick={turnOn}>{t('limits.row.turnOn')}</button>{/if}
          {:else if k === 'estimate'}
            <span>{t('limits.row.estimate')}</span>
            <span class="spacer"></span>
            <button type="button" class="act" onclick={() => navigate('limits:plans-estimates', { from: true })}>{t('limits.row.editEstimate')}</button>
          {:else if k === 'outdated'}
            <span>{l.usage_since.total_tokens > 0 ? t('limits.row.oldSince', { t: ago(l.observed_ms), tokens: fmtCompact(l.usage_since.total_tokens) }) : t('limits.observed', { t: ago(l.observed_ms) })}</span>
            <span class="spacer"></span>
            {#if readingOff}<button type="button" class="act" disabled={busy} onclick={turnOn}>{t('limits.row.turnOn')}</button>{/if}
          {:else}
            <span class="note">
              {#if k === 'locked'}{t('limits.row.locked')}{:else if k === 'unused'}{t('limits.row.unused')}{:else if l.observed_ms}{t(l.state === 'reset' ? 'limits.row.waitingAgo' : 'limits.row.noPctAgo', { t: ago(l.observed_ms) })}{:else}{t(l.state === 'reset' ? 'limits.row.waiting' : 'limits.row.noPct')}{/if}
            </span>
          {/if}
        </div>
      </div>

      <div class="side">
        {#if k === 'current'}
          <b class="val num" class:bad={r.bad} class:full={r.full} title={fmtLimit(r.used, mode)}>{fmtPct(limitShown(r.used, mode))}</b>
        {:else if k === 'estimate'}
          <b class="val num" title={fmtLimit(r.used, mode)}>≈ {fmtPct(limitShown(r.used, mode))}</b>
        {:else if k === 'outdated'}
          <b class="val num old" title="{fmtLimit(r.used, mode)}. {t('limits.state.behind.help')}">{fmtPct(limitShown(r.used, mode))}</b>
          <span class="old-label">{t('limits.row.old')}</span>
        {/if}
      </div>
    </div>
  {/each}

  {#if open && more.length}
    <div class="details" {id}>
      {#each more as { l, d } (l.window + l.source)}
        <div class="part">
          {#if more.length > 1}<div class="cap-label">{windowLabel(l.window)}</div>{/if}
          {#if d.rate !== null}
            <p class="line icon-text" title={t('forecast.help')}>{t('forecast.rate', { n: fmtDec(d.rate, 1) })} <AccuracyBadge kind="estimated" compact /></p>
          {/if}
          {#if d.behind}
            <p class="line">{l.provider === 'anthropic' ? t('limits.state.behind.claudeHint') : t('limits.state.behind.hint')}</p>
          {/if}
          {#if d.usage}
            <div class="usage">
              <div class="cap-label">{t('limits.windowUsage')}</div>
              <div class="nums">
                <span><b class="num">{fmtCompact(d.usage.total_tokens)}</b><span class="unit">{t('metric.tokens')}</span></span>
                <span><b class="num">{fmtMoney(d.usage.cost_usd)}</b><span class="unit">{t('metric.cost')}</span></span>
              </div>
            </div>
          {/if}
          {#if d.projects}
            <div class="projects">
              <div class="cap-label icon-text" title={t('limits.byProject.help')}>{t('limits.byProject')} <AccuracyBadge kind="estimated" compact /></div>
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
          {#if d.source}<div class="src">{t('limits.source.label', { s: d.source })}</div>{/if}
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .limit {
    display: flex;
    flex-direction: column;
    margin: 0;
    padding: 0;
    overflow: hidden;
  }
  .who {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    padding: 13px 18px 12px;
    border-bottom: 0.5px solid var(--hairline);
  }
  .prov {
    font-size: 14px;
    font-weight: 650;
    white-space: nowrap;
  }
  .acct {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 14px;
    color: var(--ink-2);
  }
  .plan {
    font-size: 12px;
    color: var(--ink-3);
    text-transform: capitalize;
  }
  .in-use {
    font-size: 12px;
    font-weight: 560;
    color: var(--accent-text);
  }
  .seen {
    font-size: 12px;
    color: var(--ink-3);
    white-space: nowrap;
  }
  .spacer {
    flex: 1;
  }
  .own {
    flex-basis: 100%;
  }
  .txt,
  .act {
    padding: 2px 0;
    border: 0;
    background: none;
    font: inherit;
    white-space: nowrap;
    text-decoration: underline;
    text-decoration-color: transparent;
    text-underline-offset: 3px;
    transition:
      color var(--dur) var(--ease),
      text-decoration-color var(--dur) var(--ease);
  }
  .txt {
    margin-left: 8px;
    font-size: 12.5px;
    font-weight: 520;
    color: var(--ink-2);
  }
  .txt:hover {
    color: var(--ink);
    text-decoration-color: var(--hairline-strong);
  }
  .act {
    font-size: 12px;
    font-weight: 600;
    color: var(--accent-text);
  }
  .act:hover {
    text-decoration-color: currentColor;
  }
  .act:disabled {
    opacity: 0.5;
  }
  .wrow {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px 28px;
    padding: 16px 18px;
  }
  .wrow + .wrow {
    border-top: 0.5px solid var(--hairline);
  }
  .wname {
    flex: 0 0 170px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .label {
    font-size: 13px;
    font-weight: 620;
  }
  .sub {
    font-size: 12px;
    color: var(--ink-3);
  }
  .lane {
    flex: 1 1 340px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .runway {
    position: relative;
    margin-top: 6px;
  }
  .track {
    position: relative;
    height: 10px;
    border-radius: 5px;
    background: var(--surface-hover);
    overflow: hidden;
  }
  .fill,
  .proj {
    position: absolute;
    top: 0;
    bottom: 0;
  }
  .fill {
    left: 0;
    border-radius: 5px;
    background: var(--fill, var(--accent));
    transition: width 600ms var(--ease);
  }
  .fill.old {
    background: repeating-linear-gradient(135deg, var(--ink-3) 0 3px, transparent 3px 6px);
    opacity: 0.6;
  }
  .estimate .fill {
    opacity: 0.7;
  }
  .proj {
    background: repeating-linear-gradient(135deg, var(--fill, var(--accent)) 0 3px, transparent 3px 6px);
    opacity: 0.75;
  }
  .proj.eat {
    border-radius: 0 5px 5px 0;
    background: repeating-linear-gradient(135deg, transparent 0 3px, var(--surface) 3px 6px);
    opacity: 0.8;
  }
  .cap {
    position: absolute;
    top: -4px;
    bottom: -4px;
    right: -1px;
    width: 3px;
    border-radius: 2px;
    background: var(--serious);
  }
  .cap.start {
    right: auto;
    left: -1px;
  }
  .mark {
    position: absolute;
    top: -6px;
    bottom: -6px;
    width: 2px;
    margin-left: -1px;
    border-radius: 1px;
    background: var(--ink);
    box-shadow: 0 0 0 2px var(--surface);
  }
  .caption {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 16px;
    font-size: 12px;
    color: var(--ink-3);
  }
  .note {
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .ahead {
    font-weight: 560;
    color: var(--ink-2);
  }
  .ahead.bad {
    color: var(--warn-ink);
  }
  .side {
    flex: 0 0 120px;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 5px;
    margin-left: auto;
  }
  .val {
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.025em;
    line-height: 1;
  }
  .val.old {
    color: var(--ink-3);
  }
  .val.bad {
    color: var(--warn-ink);
  }
  .val.full {
    color: var(--bad-ink);
  }
  .old-label {
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-3);
  }
  .details {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: 18px 28px;
    padding: 16px 18px 18px;
    border-top: 0.5px solid var(--hairline);
    background: var(--surface-2);
  }
  .part {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  .cap-label {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--ink-3);
  }
  .line {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--ink-2);
  }
  .usage {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .nums {
    display: flex;
    gap: 22px;
  }
  .nums > span {
    display: flex;
    flex-direction: column;
  }
  .nums b {
    font-size: 17px;
    font-weight: 680;
  }
  .unit {
    font-size: 11.5px;
    color: var(--ink-3);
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
    font-size: 12.5px;
  }
  .pname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .projects .bar {
    height: 4px;
    border-radius: 2px;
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
    color: var(--ink-3);
  }
</style>
