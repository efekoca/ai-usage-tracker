<script lang="ts">
  import type { PlanAdvice, PlansFile, WindowStats } from '../lib/api'
  import { api } from '../lib/api'
  import { markTint, providerAccount } from '../lib/store.svelte'
  import { fitsReason } from '../lib/plans'
  import { fmtDuration, fmtMoney, fmtPct, i18n, listText, t } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'
  import BrandIcon from './BrandIcon.svelte'

  let { advice, plans }: { advice: PlanAdvice[]; plans: PlansFile | null } = $props()

  const pct = (v: number | null) => (v === null ? '—' : fmtPct(v))
  const fmtNum = (x: number) => new Intl.NumberFormat(i18n.lang === 'tr' ? 'tr-TR' : 'en-US', { maximumFractionDigits: 2 }).format(x)
  // a number never wraps away from its unit
  const span = (minutes: number) => fmtDuration(minutes * 60000).replace(/(\d) /g, '$1 ')

  function row(a: PlanAdvice) {
    const list = plans?.providers[a.provider]?.plans ?? []
    const name = (id: string | null) => list.find((p) => p.id === id)?.name ?? id ?? ''
    const tone = a.kind === 'upgrade' || a.kind === 'at_top' ? 'warn' : a.kind === 'downgrade' ? 'save' : a.kind === 'fits' ? 'ok' : 'info'
    const title =
      a.kind === 'upgrade'
        ? t(a.strong ? 'advice.kind.upgradeStrong' : 'advice.kind.upgrade', { plan: name(a.suggested) })
        : a.kind === 'downgrade'
          ? t('advice.kind.downgrade', { plan: name(a.suggested) })
          : t(`advice.kind.${a.kind}`)
    const price =
      a.monthly_delta_usd === null || Math.abs(a.monthly_delta_usd) < 0.005
        ? ''
        : a.monthly_delta_usd > 0
          ? t('advice.priceLine.more', { usd: fmtMoney(a.monthly_delta_usd) })
          : t('advice.priceLine.less', { usd: fmtMoney(-a.monthly_delta_usd) })
    const why: string[] = []
    const from = name(a.plan)
    const to = name(a.suggested)
    switch (a.kind) {
      case 'upgrade':
        if (a.session_ratio) why.push(t('advice.why.ratio', { to, from, x: fmtNum(a.session_ratio) }))
        if (a.suggested_has_no_five_hour) why.push(t('advice.why.noFive', { to }))
        if (a.weekly.full > 0 && !a.suggested_has_no_five_hour && !a.session_ratio) why.push(t('advice.why.weeklyUnknown'))
        break
      case 'downgrade':
        why.push(t('advice.why.down', { peak: pct(a.five_hour.peak_complete), to, proj: pct(a.projected_five_hour), x: fmtNum(a.session_ratio ?? 1) }))
        why.push(t('advice.why.downWeek', { peak: pct(a.weekly.peak_complete), proj: pct(a.projected_weekly_if_same_ratio) }))
        break
      case 'fits': {
        const lower = list
          .filter((p) => p.ladder !== undefined && p.ladder < (list.find((x) => x.id === a.plan)?.ladder ?? -1))
          .sort((x, y) => (y.ladder ?? 0) - (x.ladder ?? 0))[0]
        if (!lower) break
        const reason = fitsReason(a)
        if (reason) why.push(t(`advice.why.${reason.key}`, { to: lower.name, proj: pct(reason.proj ?? null) }))
        break
      }
      case 'insufficient':
        why.push(t('advice.why.insufficient', { n: a.observed_days }))
        break
      case 'no_plan':
        why.push(t(a.account ? 'advice.why.noPlanAccount' : 'advice.why.noPlan'))
        break
      case 'not_applicable':
        why.push(t('advice.why.notApplicable'))
        break
    }
    return {
      a,
      key: a.provider + (a.account ?? ''),
      who: a.account ? providerAccount(a.provider, a.account) : t(`provider.${a.provider}`),
      plan: a.plan ? name(a.plan) : '',
      tone,
      icon: tone === 'warn' ? 'warning' : tone === 'info' ? 'info' : tone === 'save' ? 'down' : 'check',
      title,
      price,
      why: why.join(' '),
      source: list.find((p) => p.id === (a.suggested ?? a.plan))?.source ?? null,
      facts: a.kind !== 'no_plan' && a.kind !== 'not_applicable' && (a.five_hour.windows > 0 || a.weekly.windows > 0),
    }
  }

  const rows = $derived(advice.map(row))
  const daysShare = (a: PlanAdvice) => (a.days > 0 ? Math.min(100, (a.observed_days / a.days) * 100) : 0)
</script>

{#snippet limit(label: string, s: WindowStats, five: boolean, facts: boolean)}
  <div class="stat">
    <dt>{label}</dt>
    {#if facts && s.windows > 0}
      <dd class="val"><b class:full={s.full > 0}>{s.full}</b><span>{t('advice.stat.full', { n: s.windows })}</span></dd>
      {#if five && s.full_minutes > 0}
        <dd class="sub">{t('advice.stat.fullFor', { d: span(s.full_minutes) })}</dd>
      {:else if s.peak_seen !== null}
        <dd class="sub">{t('advice.stat.highest', { peak: fmtPct(s.peak_seen) })}</dd>
      {/if}
    {:else}
      <dd class="none">—</dd>
    {/if}
  </div>
{/snippet}

<div class="plan-advice">
  <div class="grid head" aria-hidden="true">
    <span>{t('advice.col.account')}</span>
    <span>{t('advice.col.advice')}</span>
    <span>{t('limits.window.five_hour')}</span>
    <span>{t('limits.window.seven_day')}</span>
    <span>{t('advice.col.days')}</span>
    <span></span>
  </div>
  <ul>
    {#each rows as r (r.key)}
      <li class="grid row {r.tone}" class:nofacts={!r.facts}>
        <div class="who">
          <span class="name"><span class="brand"><BrandIcon provider={r.a.provider} size={14} color={markTint(r.a.provider)} /></span><span>{r.who}</span></span>
          {#if r.plan}<span class="plan">{r.plan}</span>{/if}
          {#if r.a.detected}<span class="pill">{t('advice.detected')}</span>{/if}
        </div>
        <div class="rec">
          <div class="title"><span class="mark" aria-hidden="true"><Icon name={r.icon} size={16} /></span><h3>{r.title}</h3></div>
          {#if r.price || r.why}
            <p>{#if r.price}<span class="price">{r.price}</span>{#if r.why}{' '}{/if}{/if}{r.why}</p>
          {/if}
        </div>
        <dl>
          {@render limit(t('limits.window.five_hour'), r.a.five_hour, true, r.facts)}
          {@render limit(t('limits.window.seven_day'), r.a.weekly, false, r.facts)}
          <div class="stat">
            <dt>{t('advice.col.days')}</dt>
            {#if r.facts}
              <dd class="val"><b>{r.a.observed_days}</b><span>{t('advice.stat.of', { n: r.a.days })}</span></dd>
              <dd class="bar" aria-hidden="true"><span style:width="{daysShare(r.a)}%"></span></dd>
            {:else}
              <dd class="none">—</dd>
            {/if}
          </div>
        </dl>
        {#if r.source}
          {@const source = r.source}
          <div class="src">
            <button class="btn ghost small" aria-label={listText([t('advice.source'), r.who])} title={t('advice.source')} onclick={() => Promise.resolve(api.openUrl(source)).catch(() => {})}>
              <Icon name="external" size={13} /><span class="src-text">{t('advice.source')}</span>
            </button>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
</div>

<style>
  .plan-advice {
    container: advice / inline-size;
    margin-bottom: 16px;
    background: var(--surface);
    border: 0.5px solid var(--hairline);
    border-radius: var(--radius);
    box-shadow: var(--shadow);
    overflow: hidden;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .grid {
    display: grid;
    grid-template-columns: 156px minmax(0, 1fr) 112px 112px 104px 30px;
    column-gap: 18px;
  }
  .head {
    align-items: end;
    padding: 11px 18px 10px;
    border-bottom: 0.5px solid var(--hairline);
    font-size: 12px;
    line-height: 16px;
    color: var(--ink-3);
  }
  .row {
    align-items: start;
    padding: 16px 18px;
  }
  .row + .row {
    border-top: 0.5px solid var(--hairline);
  }
  .who {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    min-width: 0;
  }
  .name {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    max-width: 100%;
    font-size: 13px;
    line-height: 20px;
    font-weight: 600;
    color: var(--ink-2);
  }
  .brand {
    display: flex;
    flex: none;
    margin-top: 3px;
  }
  .name > span:last-child {
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--ink);
  }
  .plan {
    margin-top: 2px;
    padding-left: 20px;
    font-size: 12px;
    line-height: 16px;
    color: var(--ink-3);
  }
  .pill {
    display: inline-flex;
    align-items: center;
    height: 18px;
    margin: 6px 0 0 20px;
    padding: 0 6px;
    border-radius: 6px;
    background: var(--surface-hover);
    font-size: 11px;
    color: var(--ink-2);
    white-space: nowrap;
  }
  .rec {
    min-width: 0;
  }
  .title {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  .mark {
    display: flex;
    flex: none;
    margin-top: 2px;
    color: var(--ink-3);
  }
  .warn .mark {
    color: var(--warn-ink);
  }
  .ok .mark,
  .save .mark {
    color: var(--good-ink);
  }
  h3 {
    margin: 0;
    font-size: 14px;
    line-height: 20px;
    font-weight: 600;
  }
  p {
    margin: 3px 0 0 24px;
    font-size: 13px;
    line-height: 19px;
    color: var(--ink-2);
  }
  .price {
    color: var(--ink);
    font-variant-numeric: tabular-nums;
  }
  dl {
    grid-column: 3 / 6;
    display: grid;
    grid-template-columns: 112px 112px 104px;
    column-gap: 18px;
    margin: 0;
  }
  .stat {
    min-width: 0;
  }
  dt {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    white-space: nowrap;
  }
  dd {
    margin: 0;
  }
  .val {
    display: flex;
    align-items: baseline;
    gap: 5px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .val b {
    font-size: 17px;
    line-height: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .val b.full {
    color: var(--warn-ink);
  }
  .val span {
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .sub {
    margin-top: 3px;
    font-size: 12px;
    line-height: 16px;
    color: var(--ink-3);
    text-wrap: balance;
  }
  .none {
    font-size: 13px;
    line-height: 20px;
    color: var(--ink-3);
  }
  .bar {
    height: 4px;
    margin-top: 9px;
    border-radius: 2px;
    background: var(--cc-track);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--accent);
  }
  .src {
    grid-column: 6;
    margin-top: -5px;
  }
  .src .btn {
    justify-content: center;
    width: 30px;
    padding: 0;
    color: var(--ink-2);
  }
  .src .btn:hover {
    color: var(--ink);
  }
  .src-text {
    display: none;
  }

  /* below this the recommendation column gets too narrow to read, so each row stacks */
  @container advice (max-width: 920px) {
    .head {
      display: none;
    }
    .row {
      display: block;
    }
    .who {
      flex-direction: row;
      flex-wrap: wrap;
      align-items: center;
      gap: 6px;
      font-size: 12px;
      line-height: 16px;
      color: var(--ink-2);
    }
    .name {
      font-size: 12px;
      line-height: 16px;
    }
    .brand {
      margin-top: 1px;
    }
    .plan {
      margin: 0;
      padding: 0;
      color: var(--ink-2);
    }
    .pill {
      margin: 0;
    }
    .title {
      margin-top: 8px;
    }
    dl {
      grid-template-columns: repeat(3, minmax(0, 1fr));
      column-gap: 16px;
      margin: 12px 0 0 24px;
    }
    .nofacts dl {
      display: none;
    }
    dt {
      position: static;
      width: auto;
      height: auto;
      margin: 0 0 4px;
      overflow: visible;
      clip: auto;
      white-space: normal;
      font-size: 12px;
      line-height: 16px;
      color: var(--ink-3);
    }
    .src {
      margin: 8px 0 -6px 14px;
    }
    .src .btn {
      width: auto;
      padding: 0 10px;
    }
    .src-text {
      display: inline;
    }
  }
</style>
