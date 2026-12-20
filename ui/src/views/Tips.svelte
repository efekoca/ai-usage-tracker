<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type AdviceKind, type LimitHistoryView, type PlansFile, type SubagentCache, type Tips } from '../lib/api'
  import { accountName, app, latest, navigate } from '../lib/store.svelte'
  import { fmtInt, fmtMoney, fmtPct, t } from '../lib/i18n.svelte'
  import { buildPlanItems, buildTipItems, summarizeTips } from '../lib/tips'
  import { subagentFindings } from '../lib/subagentFindings'
  import { scrollPageTo } from '../lib/scroll'
  import BrandIcon from '../components/BrandIcon.svelte'
  import EmptyState from '../components/EmptyState.svelte'
  import Explain from '../components/Explain.svelte'
  import Icon from '../components/Icon.svelte'

  let data = $state<Tips | null>(null)
  let history = $state<LimitHistoryView | null>(null)
  let plans = $state<PlansFile | null>(null)
  let subcache = $state<SubagentCache | null>(null)
  let failed = $state('')

  let openTips = $state<Record<string, boolean>>({})
  let openHow = $state<Record<string, boolean>>({})
  let openPlans = $state<Record<string, boolean>>({})
  let hoveredCost = $state<string | null>(null)
  let initializedFirst = $state('')

  onMount(() => {
    api.plans().then((p) => (plans = p)).catch(() => {})
  })
  $effect(() => {
    void app.tick
    const period = $state.snapshot(app.period)
    const filter = $state.snapshot(app.filter)
    return latest(
      () => api.tips(period, filter),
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
    const period = $state.snapshot(app.period)
    const filter = $state.snapshot(app.filter)
    return latest(
      () => api.subagentCache(period, filter),
      (d) => (subcache = d),
      () => (subcache = null),
    )
  })
  $effect(() => {
    void app.tick
    return latest(
      () => api.limitHistory(),
      (h) => (history = h),
      () => (history = null),
    )
  })

  const cacheFindings = $derived(subagentFindings(subcache))
  const findingIcon = { good: 'check', warn: 'warning', info: 'info' } as const

  // one account at its limits while another of the same provider has room
  const FULL: AdviceKind[] = ['upgrade', 'at_top']
  const ROOM: AdviceKind[] = ['fits', 'downgrade']
  const room = $derived.by(() => {
    const out: { provider: string; full: string; free: string }[] = []
    const advice = (history?.advice ?? []).filter((a) => a.account !== null)
    for (const p of new Set(advice.map((a) => a.provider))) {
      const names = (kinds: AdviceKind[]) =>
        advice
          .filter((a) => a.provider === p && kinds.includes(a.kind))
          .map((a) => accountName(a.account, p))
          .join(', ')
      const full = names(FULL)
      const free = names(ROOM)
      if (full && free) out.push({ provider: p, full, free })
    }
    return out
  })

  const items = $derived(data ? buildTipItems(data.tips) : [])
  const summary = $derived(data ? summarizeTips(data, items) : null)
  const costTips = $derived(items.filter((x) => x.extraUsd > 0))
  // the breakdown splits the findings' own amounts, as the bar does; the headline counts an overlap once
  const costSum = $derived(costTips.reduce((a, x) => a + x.extraUsd, 0))
  const planItems = $derived(buildPlanItems(history?.advice ?? [], plans))
  const allOpen = $derived(items.length > 0 && items.every((x) => !!openTips[x.id]))

  // Auto-open the top finding once when a non-empty dataset loads.
  $effect(() => {
    const first = items[0]?.id ?? ''
    if (first && first !== initializedFirst) {
      initializedFirst = first
      // a new order or period keeps what the user opened, when it is still there
      if (!items.some((x) => openTips[x.id])) openTips = { [first]: true }
    }
  })

  function toggleTip(id: string) {
    openTips = { ...openTips, [id]: !openTips[id] }
  }
  function toggleAllTips() {
    if (allOpen) {
      openTips = {}
      return
    }
    const next: Record<string, boolean> = {}
    for (const item of items) next[item.id] = true
    openTips = next
  }
  function focusTip(id: string) {
    openTips = { ...openTips, [id]: true }
    const el = document.getElementById(`tip-row-${id}`)
    if (!el) return
    scrollPageTo(() => document.getElementById(`tip-row-${id}`))
    el.querySelector<HTMLButtonElement>('.ledger-trigger')?.focus({ preventScroll: true })
  }
  function toggleHow(id: string) {
    openHow = { ...openHow, [id]: !openHow[id] }
  }
  function togglePlan(id: string) {
    openPlans = { ...openPlans, [id]: !openPlans[id] }
  }
</script>

<div class="tips-page">
  {#if failed}
    <div class="banner error" role="alert"><Icon name="warning" size={16} />{t('common.error', { e: failed })}</div>
  {:else if !data || !summary}
    <div class="skeleton" aria-busy="true" aria-label={t('common.loading')}>
      <div class="card sk-summary">
        <div class="sk-col">
          <div class="sk-bar w55"></div>
          <div class="sk-bar w40 lg"></div>
          <div class="sk-bar w70"></div>
        </div>
        <div class="sk-col">
          <div class="sk-bar w45"></div>
          <div class="sk-bar w25 lg"></div>
        </div>
        <div class="sk-col">
          <div class="sk-bar w50"></div>
          <div class="sk-bar w35 lg"></div>
          <div class="sk-bar w60"></div>
        </div>
      </div>
      <div class="card sk-list">
        <div class="sk-bar w25"></div>
        <div class="sk-row"></div>
        <div class="sk-row"></div>
        <div class="sk-row"></div>
      </div>
    </div>
  {:else if items.length === 0 && summary.requests === 0}
    <!-- nothing to look at is not a clean result -->
    <EmptyState icon="tips" />
  {:else if items.length === 0}
    <section class="card healthy">
      <div class="healthy-main">
        <span class="healthy-mark" aria-hidden="true"><Icon name="check" size={18} /></span>
        <div class="healthy-copy">
          <h2>{t('tips.empty')}</h2>
          <p class="prose muted small">{t('tips.checked')}</p>
        </div>
      </div>
      <div class="healthy-foot small subtle">
        <span class="num">{t('tips.basis', { requests: fmtInt(summary.requests), calls: fmtInt(summary.toolCalls) })}</span>
        <Explain>
          <p>{t('tips.lead')}</p>
          <p>{t('tips.checked')}</p>
        </Explain>
      </div>
    </section>
  {:else}
    <section class="card summary" aria-label={t('tips.findings')}>
      <div class="summary-grid">
        {#if summary.extraUsd > 0}
          <div class="metric lead">
            <div class="m-label">
              <span>{t('tips.avoidable')}</span>
              <Explain text={t('tips.avoidableHelp')} />
            </div>
            <div class="m-value num">{fmtMoney(summary.extraUsd)}</div>
            <div class="m-sub subtle small num">{t('tips.share', { pct: fmtPct(summary.extraPct, 1) })}</div>
          </div>

          <div class="metric">
            <div class="m-label">{t('tips.findingCount')}</div>
            <div class="m-value num">{fmtInt(summary.count)}</div>
            <div class="m-sub subtle small">{t('tips.cat.cost')}: <span class="num">{fmtInt(summary.costCount)}</span></div>
          </div>
        {:else}
          <div class="metric lead">
            <div class="m-label">{t('tips.findingCount')}</div>
            <div class="m-value num">{fmtInt(summary.count)}</div>
            <div class="m-sub subtle small">{t('tips.noExtra')}</div>
          </div>

          <div class="metric">
            <div class="m-label">
              <span>{t('tips.avoidable')}</span>
              <Explain text={t('tips.avoidableHelp')} />
            </div>
            <div class="m-value num">{fmtMoney(0)}</div>
            <div class="m-sub subtle small">{t('tips.allClear')}</div>
          </div>
        {/if}

        <div class="metric">
          <div class="m-label">
            <span>{t('tips.checkedSample')}</span>
            <Explain>
              <p>{t('tips.lead')}</p>
              <p>{t('tips.checked')}</p>
            </Explain>
          </div>
          <div class="m-value num">{fmtInt(summary.requests)}</div>
          <div class="m-sub subtle small num">{t('tips.examinedCalls', { n: fmtInt(summary.toolCalls) })}</div>
        </div>
      </div>

      {#if costTips.length > 0 && summary.extraUsd > 0}
        <div class="cost-mix" aria-label={t('tips.avoidableBreakdown')}>
          <div class="mixbar">
            {#each costTips as c (c.id)}
              <button
                type="button"
                class="mix-seg"
                class:dim={hoveredCost !== null && hoveredCost !== c.id}
                style="flex:{c.extraUsd};background:{c.tint}"
                aria-label="{c.title}: {c.primaryMetric}"
                onmouseenter={() => (hoveredCost = c.id)}
                onmouseleave={() => (hoveredCost = null)}
                onfocus={() => (hoveredCost = c.id)}
                onblur={() => (hoveredCost = null)}
                onclick={() => focusTip(c.id)}
              ></button>
            {/each}
          </div>
          <div class="mix-legend">
            {#each costTips as c (c.id)}
              <button
                type="button"
                class="legend-item pressable"
                class:active={hoveredCost === c.id}
                class:dim={hoveredCost !== null && hoveredCost !== c.id}
                onmouseenter={() => (hoveredCost = c.id)}
                onmouseleave={() => (hoveredCost = null)}
                onfocus={() => (hoveredCost = c.id)}
                onblur={() => (hoveredCost = null)}
                onclick={() => focusTip(c.id)}
              >
                <i class="swatch" style="background:{c.tint}" aria-hidden="true"></i>
                <span class="leg-title">{c.title}</span>
                <b class="num">{c.primaryMetric}</b>
                <span class="subtle num">{fmtPct((c.extraUsd / costSum) * 100, 0)}</span>
              </button>
            {/each}
          </div>
        </div>
      {/if}
    </section>

    <section class="card ledger">
      <div class="sec-head">
        <h2>{t('tips.findings')}</h2>
        <span class="spacer"></span>
        {#if items.length >= 2}
          <button type="button" class="btn ghost small pressable" onclick={toggleAllTips}>
            {t(allOpen ? 'tips.collapseAll' : 'tips.expandAll')}
          </button>
        {/if}
      </div>

      <div class="ledger-list">
        {#each items as item (item.id)}
          {@const open = !!openTips[item.id]}
          {@const howOpen = !!openHow[item.id]}
          <article id="tip-row-{item.id}" class="ledger-item" class:open>
            <button
              type="button"
              class="ledger-trigger"
              aria-expanded={open}
              onclick={() => toggleTip(item.id)}
            >
              <span class="mark" style="--tint:{item.tint}" aria-hidden="true">
                <Icon name={item.icon} size={16} />
              </span>
              <span class="title-col">
                <span class="row-title">{item.title}</span>
                <span class="row-cat subtle small">{item.categoryLabel}</span>
              </span>
              <span class="impact-nums">
                <b class="num">{item.primaryMetric}</b>
                {#if item.secondaryMetric}
                  <span class="subtle small num">{item.secondaryMetric}</span>
                {/if}
              </span>
              <span class="chev" class:rotated={open} aria-hidden="true">
                <Icon name="chevron" size={15} />
              </span>
            </button>

            <div class="collapse" class:open aria-hidden={!open} inert={!open}>
              <div class="collapse-inner">
                <div class="ledger-body">
                  <dl class="facts-ribbon">
                    {#each item.facts as f (f.label)}
                      <div class="fact-item">
                        <dt>{f.label}</dt>
                        <dd class="num">{f.value}</dd>
                      </div>
                    {/each}
                  </dl>

                  <p class="prose muted">{item.body}</p>

                  {#if item.pairs?.length}
                    <div class="pairs-scroll">
                      <table class="pairs">
                        <thead>
                          <tr>
                            <th scope="col">{t('tips.pair.model')}</th>
                            <th scope="col">{t('tips.pair.alt')}</th>
                            <th scope="col" class="num">{t('tips.pair.conversations')}</th>
                            <th scope="col" class="num">{t('tips.pair.now')}</th>
                            <th scope="col" class="num">{t('tips.pair.altCost')}</th>
                            <th scope="col" class="num">{t('tips.pair.diff')}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {#each item.pairs as p (p.model + p.alt)}
                            <tr>
                              <th scope="row">{p.model}</th>
                              <td>{p.alt}</td>
                              <td class="num">{p.conversations}</td>
                              <td class="num">{p.now}</td>
                              <td class="num">{p.altCost}</td>
                              <td class="num diff">{p.diff}</td>
                            </tr>
                          {/each}
                        </tbody>
                      </table>
                    </div>
                  {/if}

                  <div class="action-panel">
                    <span class="action-icon" aria-hidden="true"><Icon name="tips" size={15} /></span>
                    <div class="action-content">
                      <div class="action-label">{t('tips.what')}</div>
                      <p class="prose">{item.what}</p>
                    </div>
                    {#if item.link}
                      <div class="action-cta">
                        <button
                          type="button"
                          class="btn small nav-btn pressable"
                          onclick={() => navigate(item.link!.target, { from: true })}
                        >
                          <span>{item.link.label}</span>
                          <span class="nav-arrow" aria-hidden="true"><Icon name="chevron" size={13} /></span>
                        </button>
                      </div>
                    {/if}
                  </div>

                  <div class="how-section">
                    <button
                      type="button"
                      class="how-toggle pressable"
                      aria-expanded={howOpen}
                      onclick={() => toggleHow(item.id)}
                    >
                      <Icon name="info" size={13} />
                      <span>{t('tips.how')}</span>
                      <span class="mini-chev" class:rotated={howOpen} aria-hidden="true">
                        <Icon name="chevron" size={12} />
                      </span>
                    </button>
                    <div class="collapse fast" class:open={howOpen} aria-hidden={!howOpen} inert={!howOpen}>
                      <div class="collapse-inner">
                        <p class="how-prose subtle small">{item.how}</p>
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </article>
        {/each}
      </div>
    </section>
  {/if}

  {#if planItems.length > 0}
    <section class="card plans">
      <div class="sec-head">
        <h2>{t('advice.title')}</h2>
        <span class="subtle small">{t('limits.advice.basis', { n: 28 })}</span>
        <span class="spacer"></span>
        <button type="button" class="btn ghost small nav-btn pressable" onclick={() => navigate('limits:history', { from: true })}>
          <span>{t('advice.open')}</span>
          <span class="nav-arrow" aria-hidden="true"><Icon name="chevron" size={13} /></span>
        </button>
      </div>

      <div class="plan-list">
        {#each planItems as p (p.id)}
          {@const open = !!openPlans[p.id]}
          <article class="plan-row {p.tone}" class:open>
            <button
              type="button"
              class="plan-trigger"
              aria-expanded={open}
              onclick={() => togglePlan(p.id)}
            >
              <span class="plan-id">
                <span class="plan-mark" aria-hidden="true"><Icon name={p.icon} size={15} /></span>
                <span class="plan-titles">
                  <span class="who">
                    <BrandIcon provider={p.provider} size={13} color={p.providerColor} />
                    <span>{p.who}</span>
                    {#if p.planName}<span class="pill">{p.planName}</span>{/if}
                    {#if p.detected}<span class="pill subtle">{t('advice.detected')}</span>{/if}
                  </span>
                  <span class="plan-heading">{p.title}</span>
                  {#if p.price}<span class="subtle small">{p.price}</span>{/if}
                </span>
              </span>

              {#if p.hasFacts}
                <span class="plan-meters">
                  {#if p.fivePeak !== null}
                    <span class="meter">
                      <span class="meter-head small">
                        <span class="subtle">{t('tips.fact.fiveHour')}</span>
                        <span class="num spaced">
                          <span>{fmtPct(p.fivePeak, 0)}</span>
                          {#if p.fiveFull > 0}<span class="warn-txt">{t('tips.fact.fullCount', { n: p.fiveFull })}</span>{/if}
                        </span>
                      </span>
                      <span class="meter-track">
                        <span
                          class="meter-fill"
                          class:full={p.fivePeak >= 95}
                          style="width:{Math.min(100, Math.max(3, p.fivePeak))}%"
                        ></span>
                      </span>
                    </span>
                  {/if}
                  {#if p.weekPeak !== null}
                    <span class="meter">
                      <span class="meter-head small">
                        <span class="subtle">{t('tips.fact.weekly')}</span>
                        <span class="num spaced">
                          <span>{fmtPct(p.weekPeak, 0)}</span>
                          {#if p.weekFull > 0}<span class="warn-txt">{t('tips.fact.fullCount', { n: p.weekFull })}</span>{/if}
                        </span>
                      </span>
                      <span class="meter-track">
                        <span
                          class="meter-fill"
                          class:full={p.weekPeak >= 95}
                          style="width:{Math.min(100, Math.max(3, p.weekPeak))}%"
                        ></span>
                      </span>
                    </span>
                  {/if}
                </span>
              {:else}
                <span class="subtle small num plan-obs">{p.observedLabel}</span>
              {/if}

              <span class="chev" class:rotated={open} aria-hidden="true">
                <Icon name="chevron" size={15} />
              </span>
            </button>

            <div class="collapse" class:open aria-hidden={!open} inert={!open}>
              <div class="collapse-inner">
                <div class="plan-detail">
                  {#if p.fiveLine || p.weekLine}
                    <ul class="plan-facts small num">
                      {#if p.fiveLine}<li>{p.fiveLine}</li>{/if}
                      {#if p.weekLine}<li>{p.weekLine}</li>{/if}
                      <li class="subtle">{t('advice.fact.days', { n: p.advice.observed_days, of: p.advice.days })}</li>
                    </ul>
                  {/if}
                  {#each p.why as w (w)}
                    <p class="prose small muted">{w}</p>
                  {/each}
                  {#if p.source || p.advice.kind === 'no_plan'}
                    <div class="plan-links">
                      {#if p.source}
                        <button type="button" class="inline-link pressable" onclick={() => Promise.resolve(api.openUrl(p.source!)).catch(() => {})}>
                          <Icon name="external" size={13} />
                          <span>{t('advice.source')}</span>
                        </button>
                      {/if}
                      {#if p.advice.kind === 'no_plan'}
                        <button type="button" class="btn small nav-btn pressable" onclick={() => navigate('limits:plans', { from: true })}>
                          <span>{t('nav.limits')}</span>
                          <span class="nav-arrow" aria-hidden="true"><Icon name="chevron" size={13} /></span>
                        </button>
                      {/if}
                    </div>
                  {/if}
                </div>
              </div>
            </div>
          </article>
        {/each}
      </div>

      {#each room as r (r.provider)}
        <div class="room-strip small">
          <Icon name="info" size={14} />
          <span>{t('advice.room', { full: r.full, free: r.free })}</span>
        </div>
      {/each}
    </section>
  {/if}

  {#if cacheFindings.length > 0}
    <section class="card sub-findings">
      <div class="sec-head">
        <h2>{t('subcache.title')}</h2>
        <span class="subtle small">{t('tips.subagentCount', { n: cacheFindings.length })}</span>
        <span class="spacer"></span>
        <button type="button" class="btn ghost small nav-btn pressable" onclick={() => navigate('efficiency:cache', { from: true })}>
          <span>{t('overview.openCache')}</span>
          <span class="nav-arrow" aria-hidden="true"><Icon name="chevron" size={13} /></span>
        </button>
      </div>
      <ul class="findings">
        {#each cacheFindings as f (f.text)}
          <li class={f.tone}>
            <span class="badge" aria-hidden="true"><Icon name={findingIcon[f.tone]} size={13} /></span>
            <span class="finding-text">{f.text}</span>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</div>

<style>
  .tips-page {
    --ease-out: cubic-bezier(0.23, 1, 0.32, 1);
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .prose {
    margin: 0;
    line-height: 1.58;
    text-wrap: pretty;
  }

  .pressable {
    transition: transform 130ms var(--ease-out), background-color 150ms var(--ease-out), border-color 150ms var(--ease-out), color 150ms var(--ease-out), opacity 150ms ease;
  }
  .pressable:active {
    transform: scale(0.97);
  }
  .nav-btn .nav-arrow {
    display: inline-grid;
    place-items: center;
    transition: transform 150ms var(--ease-out);
  }
  @media (hover: hover) and (pointer: fine) {
    .nav-btn:hover .nav-arrow {
      transform: translateX(2px);
    }
  }

  /* Summary strip */
  .summary {
    padding: 18px 20px;
  }
  .summary-grid {
    display: grid;
    grid-template-columns: 1.25fr 0.75fr 1fr;
    gap: 20px;
  }
  .metric {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .metric + .metric {
    border-left: 0.5px solid var(--hairline);
    padding-left: 20px;
  }
  /* narrow: the leading figure takes the width, the two others share the row under it */
  @container main (max-width: 680px) {
    .summary-grid {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 14px 20px;
    }
    .metric.lead {
      grid-column: 1 / -1;
      padding-bottom: 14px;
      border-bottom: 0.5px solid var(--hairline);
    }
    .metric + .metric {
      border-left: 0;
      padding-left: 0;
    }
    .metric:nth-child(3) {
      border-left: 0.5px solid var(--hairline);
      padding-left: 20px;
    }
  }
  .m-label {
    font-size: 12px;
    font-weight: 500;
    color: var(--ink-2);
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .m-value {
    font-size: 24px;
    font-weight: 650;
    letter-spacing: -0.024em;
    line-height: 1.15;
  }
  .metric.lead .m-value {
    font-size: 28px;
    letter-spacing: -0.028em;
  }
  .m-sub {
    line-height: 1.35;
  }

  .cost-mix {
    margin-top: 16px;
    padding-top: 14px;
    border-top: 0.5px solid var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .mixbar {
    display: flex;
    height: 7px;
    border-radius: 99px;
    overflow: hidden;
    gap: 2px;
    background: var(--surface-2);
  }
  .mix-seg {
    border: 0;
    padding: 0;
    min-width: 8px;
    height: 100%;
    transition: opacity 150ms ease, filter 150ms ease;
  }
  .mix-seg.dim {
    opacity: 0.32;
  }
  @media (hover: hover) and (pointer: fine) {
    .mix-seg:hover {
      filter: brightness(1.08);
    }
  }
  .mix-legend {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
  }
  .legend-item {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 0;
    background: transparent;
    padding: 2px 0;
    border-radius: 6px;
    font-size: 12px;
    color: var(--ink-2);
  }
  .legend-item.dim {
    opacity: 0.42;
  }
  .legend-item.active {
    color: var(--ink);
  }
  .legend-item b {
    color: var(--ink);
    font-weight: 600;
  }
  .leg-title {
    white-space: nowrap;
  }
  @media (hover: hover) and (pointer: fine) {
    .legend-item:hover {
      color: var(--ink);
    }
  }

  /* Shared card header */
  .sec-head {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 12px;
  }
  .sec-head h2 {
    margin: 0;
    text-wrap: balance;
  }

  /* Findings ledger */
  .ledger {
    padding: 0;
    overflow: hidden;
  }
  .ledger .sec-head,
  .plans .sec-head {
    padding: 16px 20px 12px;
    margin: 0;
  }
  .ledger-list {
    display: flex;
    flex-direction: column;
  }
  .ledger-item {
    border-top: 0.5px solid var(--hairline);
  }
  .ledger-trigger {
    width: 100%;
    margin: 0;
    padding: 14px 20px;
    border: 0;
    border-radius: 0;
    background: transparent;
    display: grid;
    grid-template-columns: 32px minmax(0, 1fr) auto 24px;
    align-items: center;
    gap: 12px;
    text-align: left;
    transition: background-color 150ms var(--ease-out);
  }
  .ledger-trigger:focus-visible,
  .plan-trigger:focus-visible {
    outline-offset: -2px;
    border-radius: 0;
  }
  @media (hover: hover) and (pointer: fine) {
    .ledger-item:not(.open) .ledger-trigger:hover {
      background: color-mix(in srgb, var(--ink) 2.5%, transparent);
    }
    .ledger-trigger:hover .chev {
      background: var(--surface-hover);
      color: var(--ink);
    }
  }
  .ledger-item:not(.open) .ledger-trigger:active {
    background: color-mix(in srgb, var(--ink) 4.5%, transparent);
  }
  .ledger-item.open .ledger-trigger:active .chev {
    transform: rotate(90deg) scale(0.92);
  }
  .mark {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--tint) 12%, var(--surface-2));
    color: var(--tint);
  }
  .title-col {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .row-title {
    font-size: 14.5px;
    font-weight: 600;
    color: var(--ink);
    line-height: 1.32;
    letter-spacing: -0.01em;
    text-wrap: balance;
  }
  .impact-nums {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    text-align: right;
    line-height: 1.25;
    flex: none;
  }
  .impact-nums b {
    font-size: 15.5px;
    font-weight: 650;
    letter-spacing: -0.015em;
  }
  .chev {
    display: inline-grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 7px;
    color: var(--ink-3);
    transition: transform 190ms var(--ease-out), background-color 150ms var(--ease-out), color 150ms var(--ease-out);
  }
  .chev.rotated {
    transform: rotate(90deg);
    color: var(--ink-2);
  }

  /* Interruptible asymmetric disclosure: snappy close, smooth open */
  .collapse {
    display: grid;
    grid-template-rows: 0fr;
    opacity: 0;
    transition: grid-template-rows 160ms var(--ease-out), opacity 130ms ease;
  }
  .collapse.open {
    grid-template-rows: 1fr;
    opacity: 1;
    transition: grid-template-rows 210ms var(--ease-out), opacity 180ms var(--ease-out);
  }
  .collapse.fast {
    transition-duration: 140ms;
  }
  .collapse.fast.open {
    transition-duration: 180ms;
  }
  .collapse-inner {
    overflow: hidden;
  }
  .collapse-inner > * {
    transform: translateY(-4px);
    transition: transform 190ms var(--ease-out);
  }
  .collapse.open .collapse-inner > * {
    transform: translateY(0);
  }

  .ledger-body {
    padding: 4px 20px 20px 64px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  @container main (max-width: 640px) {
    .ledger-body {
      padding-left: 20px;
    }
  }

  /* Flat hairline-only metrics ribbon (no nested box) */
  .facts-ribbon {
    margin: 0;
    padding: 10px 0;
    border-top: 0.5px solid var(--hairline);
    border-bottom: 0.5px solid var(--hairline);
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
    gap: 12px 0;
  }
  .fact-item {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0 14px;
    min-width: 0;
  }
  .fact-item:first-child {
    padding-left: 0;
  }
  .fact-item + .fact-item {
    border-left: 0.5px solid var(--hairline);
  }
  @container main (max-width: 540px) {
    .facts-ribbon {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 12px;
    }
    .fact-item,
    .fact-item:first-child {
      padding: 0;
      border-left: 0;
    }
  }
  .fact-item dt {
    font-size: 11.5px;
    color: var(--ink-3);
    font-weight: 500;
  }
  .fact-item dd {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .pairs-scroll {
    overflow-x: auto;
  }
  .pairs {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  .pairs th,
  .pairs td {
    padding: 8px 0 8px 16px;
    text-align: left;
    white-space: nowrap;
  }
  .pairs :is(th, td):first-child {
    padding-left: 0;
  }
  .pairs thead th {
    padding-top: 0;
    font-size: 12px;
    font-weight: 500;
    color: var(--ink-3);
  }
  .pairs tbody th {
    font-weight: 500;
    color: var(--ink);
  }
  .pairs tbody :is(th, td) {
    border-top: 0.5px solid var(--hairline);
  }
  .pairs .num {
    text-align: right;
  }
  .pairs .diff {
    font-weight: 600;
    color: var(--ink);
  }

  /* Single deliberate focal surface inside the expanded finding */
  .action-panel {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 16px;
    border-radius: 11px;
    background: color-mix(in srgb, var(--accent) 4.5%, var(--surface-2));
    border: 0.5px solid color-mix(in srgb, var(--accent) 18%, var(--hairline));
  }
  .action-icon {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--accent) 14%, var(--surface));
    color: var(--accent-text);
    flex: none;
    align-self: flex-start;
    margin-top: 1px;
  }
  .action-content {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    flex: 1;
  }
  .action-label {
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
  }
  .action-content p {
    font-size: 13.5px;
  }
  .action-cta {
    display: flex;
    flex: none;
  }
  @container main (max-width: 720px) {
    .action-panel {
      flex-wrap: wrap;
      align-items: flex-start;
    }
    .action-cta {
      width: 100%;
      padding-left: 40px;
    }
  }
  @container main (max-width: 520px) {
    .action-cta {
      padding-left: 0;
    }
  }

  .how-section {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .how-toggle {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 0;
    background: transparent;
    padding: 4px 0;
    border-radius: 6px;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ink-3);
  }
  @media (hover: hover) and (pointer: fine) {
    .how-toggle:hover {
      color: var(--ink);
    }
  }
  .mini-chev {
    display: inline-grid;
    place-items: center;
    transition: transform 160ms var(--ease-out);
  }
  .mini-chev.rotated {
    transform: rotate(90deg);
  }
  .how-prose {
    margin: 4px 0 0;
    line-height: 1.55;
    text-wrap: pretty;
  }

  /* Healthy empty state */
  .healthy {
    padding: 20px 22px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .healthy-main {
    display: flex;
    align-items: flex-start;
    gap: 14px;
  }
  .healthy-mark {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--good) 12%, var(--surface-2));
    color: var(--good-ink);
    flex: none;
  }
  .healthy-copy {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .healthy-copy h2 {
    font-size: 15.5px;
    text-wrap: balance;
  }
  .healthy-foot {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-top: 12px;
    border-top: 0.5px solid var(--hairline);
  }

  /* Plan fit ledger */
  .plans {
    padding: 0;
    overflow: hidden;
  }
  .plan-list {
    display: flex;
    flex-direction: column;
  }
  .plan-row {
    border-top: 0.5px solid var(--hairline);
  }
  .plan-trigger {
    width: 100%;
    margin: 0;
    padding: 14px 20px;
    border: 0;
    border-radius: 0;
    background: transparent;
    display: grid;
    grid-template-columns: minmax(220px, 1.25fr) minmax(190px, 1fr) 24px;
    align-items: center;
    gap: 16px;
    text-align: left;
    transition: background-color 150ms var(--ease-out);
  }
  @media (hover: hover) and (pointer: fine) {
    .plan-row:not(.open) .plan-trigger:hover {
      background: color-mix(in srgb, var(--ink) 2.5%, transparent);
    }
    .plan-trigger:hover .chev {
      background: var(--surface-hover);
      color: var(--ink);
    }
  }
  .plan-row:not(.open) .plan-trigger:active {
    background: color-mix(in srgb, var(--ink) 4.5%, transparent);
  }
  .plan-row.open .plan-trigger:active .chev {
    transform: rotate(90deg) scale(0.92);
  }
  @container main (max-width: 760px) {
    .plan-trigger {
      grid-template-columns: minmax(0, 1fr) 24px;
      gap: 10px 12px;
    }
    .plan-id {
      grid-column: 1;
      grid-row: 1;
    }
    .plan-trigger .chev {
      grid-column: 2;
      grid-row: 1;
      align-self: center;
    }
    .plan-meters,
    .plan-obs {
      grid-column: 1 / -1;
      grid-row: 2;
      padding-left: 44px;
    }
  }
  @container main (max-width: 520px) {
    .plan-meters,
    .plan-obs {
      padding-left: 0;
    }
  }
  .plan-id {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    min-width: 0;
  }
  .plan-mark {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 9px;
    flex: none;
    background: var(--surface-2);
    color: var(--ink-2);
  }
  .plan-row.warn .plan-mark {
    background: color-mix(in srgb, var(--critical) 11%, var(--surface-2));
    color: var(--bad-ink);
  }
  .plan-row.ok .plan-mark,
  .plan-row.save .plan-mark {
    background: color-mix(in srgb, var(--good) 11%, var(--surface-2));
    color: var(--good-ink);
  }
  .plan-titles {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .plan-heading {
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
    line-height: 1.35;
    text-wrap: balance;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 12px;
    color: var(--ink-2);
  }
  .pill {
    font-size: 11px;
    padding: 1px 7px;
    border-radius: 6px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
  }
  .plan-meters {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .plan-obs {
    justify-self: end;
  }
  .meter {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .meter-head {
    display: flex;
    justify-content: space-between;
    gap: 8px;
  }
  .warn-txt {
    color: var(--bad-ink);
    font-weight: 550;
  }
  .meter-track {
    height: 5px;
    border-radius: 99px;
    background: var(--surface-2);
    overflow: hidden;
  }
  .meter-fill {
    display: block;
    height: 100%;
    border-radius: 99px;
    background: var(--s3);
  }
  .meter-fill.full {
    background: var(--serious);
  }
  .plan-detail {
    margin: 2px 20px 0 64px;
    padding: 14px 0 20px;
    border-top: 0.5px solid var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  @container main (max-width: 520px) {
    .plan-detail {
      margin-left: 20px;
    }
  }
  .plan-facts {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .plan-links {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    padding-top: 2px;
  }
  .inline-link {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 0;
    background: transparent;
    padding: 4px 0;
    border-radius: 6px;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ink-2);
  }
  @media (hover: hover) and (pointer: fine) {
    .inline-link:hover {
      color: var(--ink);
    }
  }
  .room-strip {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 10px 12px;
    margin: 4px 20px 16px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--accent) 5%, var(--surface-2));
    border: 0.5px solid color-mix(in srgb, var(--accent) 18%, var(--hairline));
    color: var(--ink-2);
    line-height: 1.5;
  }
  .room-strip :global(svg) {
    color: var(--accent-text);
    margin-top: 2px;
  }

  /* Subagent cache findings */
  .sub-findings {
    padding: 18px 20px 10px;
  }
  .findings {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  .findings li {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 11px 0;
    border-top: 0.5px solid var(--hairline);
    font-size: 13px;
    line-height: 1.55;
  }
  .finding-text {
    flex: 1;
    min-width: 0;
    text-wrap: pretty;
  }
  .findings .badge {
    display: inline-grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    flex: none;
    background: var(--surface-2);
    color: var(--ink-2);
    margin-top: 1px;
  }
  .findings li.good .badge {
    background: color-mix(in srgb, var(--good) 12%, var(--surface-2));
    color: var(--good-ink);
  }
  .findings li.warn .badge {
    background: color-mix(in srgb, var(--serious) 14%, var(--surface-2));
    color: var(--warn-ink);
  }

  /* Proportional loading skeleton */
  .skeleton {
    display: flex;
    flex-direction: column;
    gap: 20px;
  }
  .sk-summary {
    display: grid;
    grid-template-columns: 1.25fr 0.75fr 1fr;
    gap: 20px;
  }
  .sk-col {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .sk-list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .sk-bar,
  .sk-row {
    border-radius: 8px;
    background: var(--surface-2);
    height: 12px;
    animation: pulse 1.4s ease-in-out infinite;
  }
  .sk-bar.w25 {
    width: 25%;
  }
  .sk-bar.w35 {
    width: 35%;
  }
  .sk-bar.w40 {
    width: 40%;
  }
  .sk-bar.w45 {
    width: 45%;
  }
  .sk-bar.w50 {
    width: 50%;
  }
  .sk-bar.w55 {
    width: 55%;
  }
  .sk-bar.w60 {
    width: 60%;
  }
  .sk-bar.w70 {
    width: 70%;
  }
  .sk-bar.lg {
    height: 28px;
  }
  .sk-row {
    height: 52px;
  }
  @keyframes pulse {
    0%,
    100% {
      opacity: 0.55;
    }
    50% {
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .collapse-inner > * {
      transform: none;
    }
    .sk-bar,
    .sk-row {
      animation: none;
    }
  }
</style>
