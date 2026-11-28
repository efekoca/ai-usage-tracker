<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type AdviceKind, type LimitHistoryView, type PlansFile, type SubagentCache, type Tips } from '../lib/api'
  import { accountName, app, latest, navigate } from '../lib/store.svelte'
  import { fmtInt, t } from '../lib/i18n.svelte'
  import { formatTip } from '../lib/tips'
  import { subagentFindings } from '../lib/subagentFindings'
  import Explain from '../components/Explain.svelte'
  import Icon from '../components/Icon.svelte'
  import PlanAdvice from '../components/PlanAdvice.svelte'

  let data = $state<Tips | null>(null)
  let history = $state<LimitHistoryView | null>(null)
  let plans = $state<PlansFile | null>(null)
  let subcache = $state<SubagentCache | null>(null)
  let failed = $state('')
  onMount(() => {
    api.plans().then((p) => (plans = p)).catch(() => {})
  })
  $effect(() => {
    void app.tick
    return latest(
      () => api.tips($state.snapshot(app.period), $state.snapshot(app.filter)),
      (d) => {
        data = d
        failed = ''
      },
      (e) => {
        data = null
        failed = String(e)
      },
    )
  })
  $effect(() => {
    void app.tick
    return latest(
      () => api.subagentCache($state.snapshot(app.period), $state.snapshot(app.filter)),
      (d) => (subcache = d),
      () => (subcache = null),
    )
  })
  const cacheFindings = $derived(subagentFindings(subcache))
  const findingIcon = { good: 'check', warn: 'warning', info: 'info' } as const
  $effect(() => {
    void app.tick
    return latest(
      () => api.limitHistory(),
      (h) => (history = h),
      () => (history = null),
    )
  })

  // one account at its limits while another of the same provider has room
  const FULL: AdviceKind[] = ['upgrade', 'at_top']
  const ROOM: AdviceKind[] = ['fits', 'downgrade']
  const room = $derived.by(() => {
    const out: { provider: string; full: string; free: string }[] = []
    const advice = (history?.advice ?? []).filter((a) => a.account !== null)
    for (const p of new Set(advice.map((a) => a.provider))) {
      const names = (kinds: AdviceKind[]) => advice.filter((a) => a.provider === p && kinds.includes(a.kind)).map((a) => accountName(a.account, p)).join(', ')
      const full = names(FULL)
      const free = names(ROOM)
      if (full && free) out.push({ provider: p, full, free })
    }
    return out
  })
</script>

{#if history && history.advice.length}
  <h2 class="section">{t('advice.title')}{' '}<span class="subtle small basis">{t('limits.advice.basis', { n: 28 })}</span></h2>
  <div class="advice-grid">
    {#each history.advice as a (a.provider + (a.account ?? ''))}
      <PlanAdvice advice={a} {plans} compact />
    {/each}
  </div>
  {#each room as r (r.provider)}
    <p class="room small"><Icon name="info" size={14} />{t('advice.room', { full: r.full, free: r.free })}</p>
  {/each}
{/if}

{#if failed}
  <div class="banner error"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
{:else if !data}
  <p class="muted">{t('common.loading')}</p>
{:else}
  <h2 class="section">
    {t('tips.findings')}
    <Explain>
      <p>{t('tips.lead')}</p>
      <p>{t('tips.checked')}</p>
    </Explain>
  </h2>
  {#if data.tips.length === 0}
    <div class="card empty">
      <Icon name="check" size={18} />
      <div>
        <p>{t('tips.empty')}</p>
        <p class="subtle small">{t('tips.checked')}</p>
      </div>
    </div>
  {:else}
    <div class="tips">
      {#each data.tips as tip, i (tip.kind + i)}
        {@const x = formatTip(tip)}
        <article class="card tip">
          <div class="head">
            <span class="mark" aria-hidden="true"><Icon name={x.icon} size={16} /></span>
            <h3>{x.title}</h3>
            {#if x.amount}
              <span class="amount">
                <b class="num">{x.amount}</b>
                {#if x.share}<span class="subtle small">{t('tips.share', { pct: x.share })}</span>{/if}
              </span>
            {/if}
          </div>
          <p class="body">{x.body}</p>
          <div class="what">
            <div class="label">{t('tips.what')}</div>
            <p>{t(`tip.${tip.kind}.what`)}</p>
          </div>
          <details>
            <summary>{t('tips.how')}</summary>
            <p class="subtle small">{t(`tip.${tip.kind}.how`)}</p>
          </details>
        </article>
      {/each}
    </div>
  {/if}
  <p class="subtle small basis">{t('tips.basis', { requests: fmtInt(data.requests), calls: fmtInt(data.tool_calls) })}</p>
{/if}

{#if cacheFindings.length}
  <section class="card sub-findings">
    <div class="sf-head">
      <h2>{t('subcache.findings')}</h2>
      <button class="btn ghost small" onclick={() => navigate('efficiency:cache', { from: true })}>{t('overview.openCache')}</button>
    </div>
    <ul class="findings">
      {#each cacheFindings as f (f.text)}
        <li class={f.tone}><span class="badge"><Icon name={findingIcon[f.tone]} size={14} /></span><span>{f.text}</span></li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .sub-findings {
    margin-top: 18px;
  }
  .sf-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 12px;
  }
  .sf-head h2 {
    margin: 0;
  }
  .findings {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 10px;
    font-size: 13px;
    line-height: 1.5;
  }
  .findings li {
    display: flex;
    align-items: flex-start;
    gap: 9px;
  }
  .findings .badge {
    display: inline-grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    flex: none;
    background: var(--surface-hover);
    color: var(--ink-2);
  }
  .findings li.good .badge {
    color: var(--good-ink);
  }
  .findings li.warn .badge {
    color: var(--serious);
  }
  .section {
    display: flex;
    align-items: baseline;
    gap: 10px;
    margin: 8px 0 10px;
  }
  .section .basis {
    margin: 0;
    font-weight: 400;
  }
  .advice-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(360px, 100%), 1fr));
    gap: 16px;
    margin-bottom: 20px;
  }
  .room {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: -8px 0 20px;
    color: var(--ink-2);
    line-height: 1.5;
  }
  .room :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .tips {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(420px, 100%), 1fr));
    gap: 16px;
  }
  .tip {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: flex-start;
    gap: 12px;
  }
  .mark {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 9px;
    flex: none;
    background: var(--surface-hover);
    color: var(--ink-2);
  }
  h3 {
    flex: 1;
    margin: 4px 0 0;
    font-size: 15px;
    font-weight: 600;
    line-height: 1.35;
  }
  .amount {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    text-align: right;
  }
  .amount b {
    font-size: 18px;
    font-weight: 650;
  }
  .num {
    font-variant-numeric: tabular-nums;
  }
  .body {
    margin: 0;
    line-height: 1.5;
  }
  .what {
    border-left: 2px solid var(--accent);
    padding: 2px 0 2px 12px;
  }
  .what .label {
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
  }
  .what p {
    margin: 2px 0 0;
    font-size: 13px;
    line-height: 1.5;
  }
  details summary {
    cursor: pointer;
    font-size: 12px;
    color: var(--ink-2);
  }
  details p {
    margin: 6px 0 0;
    line-height: 1.5;
  }
  .empty {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    color: var(--good-ink);
  }
  .empty p {
    margin: 0 0 4px;
    color: var(--ink);
  }
  .empty .subtle {
    color: var(--ink-3);
  }
  .basis {
    margin-top: 14px;
    max-width: 760px;
  }
</style>
