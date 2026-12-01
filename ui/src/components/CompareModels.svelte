<script lang="ts">
  import { app, latest, providerColor } from '../lib/store.svelte'
  import { api, type ModelCompare, type Provider } from '../lib/api'
  import { fmtCompact, fmtInt, fmtMoney, fmtPct, t } from '../lib/i18n.svelte'
  import Select from './Select.svelte'
  import AccuracyBadge from './AccuracyBadge.svelte'
  import Icon from './Icon.svelte'
  import Explain from './Explain.svelte'

  let c = $state<ModelCompare | null>(null)
  let failed = $state('')
  $effect(() => {
    void app.tick
    return latest(
      () => api.compareModels($state.snapshot(app.period), $state.snapshot(app.filter)),
      (d) => {
        c = d
        failed = ''
      },
      (e) => {
        c = null
        failed = String(e)
      },
    )
  })

  let provider = $state<'all' | Provider>('all')
  const choices = $derived([{ value: 'all', label: t('compare.all') }, { value: 'anthropic', label: t('provider.anthropic') }, { value: 'openai', label: t('provider.openai') }, { value: 'google', label: t('provider.google') }])
  const used = $derived(new Set((c?.actual_by_model ?? []).map(([m]) => m)))
  const rows = $derived((c?.targets ?? []).filter((x) => provider === 'all' || x.provider === provider))
  const top = $derived(Math.max(1e-9, c?.actual_cost_usd ?? 0, ...rows.map((r) => r.cost_usd)))
  // the cheapest model in the list, only when it would really have cost less
  const best = $derived.by(() => {
    if (!c || !rows.length || c.actual_cost_usd <= 0) return null
    const r = rows.reduce((a, b) => (b.cost_usd < a.cost_usd ? b : a))
    const pct = (-r.delta_usd / c.actual_cost_usd) * 100
    return pct >= 0.5 ? { r, pct } : null
  })
</script>

<section class="card">
  <div class="head">
    <div class="with-help"><h2>{t('compare.title')}</h2><Explain text={t('compare.caveat')} /></div>
    <AccuracyBadge kind="estimated" compact />
    <span class="spacer"></span>
    <Select label="{t('compare.title')}: {t('history.filter.provider')}" prefix={t('history.filter.provider')} value={provider} onchange={(v) => (provider = v as typeof provider)} options={choices} />
  </div>
  <p class="subtle small lead">{t('compare.lead')}</p>

  {#if failed}
    <p class="muted small" role="alert">{t('common.error', { e: failed })}</p>
  {:else if !c}
    <p class="muted small">{t('common.loading')}</p>
  {:else if c.basis_events === 0}
    <p class="muted small">{t('compare.none')}</p>
  {:else}
    <div class="sum">
      <div class="fig">
        <span class="lab">{t('compare.actual')}</span>
        <b class="val">{fmtMoney(c.actual_cost_usd)}</b>
        <span class="sub">{t('compare.basis', { n: fmtInt(c.basis_events), t: fmtCompact(c.basis_tokens) })}</span>
      </div>
      {#if best}
        {@const line = t('compare.cheapestSub', { m: best.r.model, v: fmtPct(best.pct) })}
        <div class="fig">
          <span class="lab">{t('compare.cheapest')}</span>
          <b class="val">{fmtMoney(best.r.cost_usd)}</b>
          <span class="sub" title={line}>{line}</span>
        </div>
      {/if}
    </div>
    <!-- the column names, and the key to the line every bar carries -->
    <div class="list-head" aria-hidden="true">
      <span>{t('compare.model')}</span>
      <span class="key"><i class="mk"></i>{t('compare.actual')}</span>
      <span class="num">{t('metric.cost')}</span>
      <span class="num">{t('compare.diff')}</span>
    </div>
    <ul class="list" aria-label={t('compare.title')}>
      {#each rows as r (r.model)}
        {@const pct = c.actual_cost_usd > 0 ? (r.delta_usd / c.actual_cost_usd) * 100 : 0}
        {@const same = Math.abs(pct) < 0.5}
        <li class:mine={used.has(r.model)}>
          <span class="name">
            <i class="sw" style="background:{providerColor[r.provider]}"></i>
            <span class="mn" title={r.model}>{r.model}</span>
            {#if used.has(r.model)}<span class="tag">{t('compare.used')}</span>{/if}
          </span>
          <span class="bar" aria-hidden="true">
            <span class="fill" style="width:{(r.cost_usd / top) * 100}%;background:{providerColor[r.provider]}"></span>
            <span class="mark" style="left:{(c.actual_cost_usd / top) * 100}%"></span>
          </span>
          <span class="num cost">{fmtMoney(r.cost_usd)}</span>
          <span class="num delta" class:down={!same && r.delta_usd < 0} class:up={!same && r.delta_usd > 0}>
            {#if same}{t('compare.same')}
            {:else}
              <Icon name={r.delta_usd < 0 ? 'down' : 'up'} size={12} />
              {r.delta_usd < 0 ? t('compare.cheaper', { v: fmtPct(Math.abs(pct)) }) : t('compare.pricier', { v: fmtPct(pct) })}
            {/if}
          </span>
        </li>
      {/each}
    </ul>
    {#if c.excluded_events > 0}<p class="excluded">{t('compare.excluded', { n: fmtInt(c.excluded_events) })}</p>{/if}
  {/if}
</section>

<style>
  section {
    margin-bottom: 16px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .head :global(h2) {
    margin: 0;
  }
  .lead {
    margin: 8px 0 16px;
    max-width: 640px;
  }
  /* the same figures as the strips on the other pages, without a card of their own */
  .sum {
    display: flex;
    flex-wrap: wrap;
    row-gap: 14px;
    margin: 0 0 20px;
  }
  .fig {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    padding: 0 28px;
    border-left: 0.5px solid var(--hairline);
  }
  .fig:first-child {
    padding-left: 0;
    border-left: 0;
  }
  .lab,
  .sub {
    font-size: 12px;
    color: var(--ink-3);
  }
  .val {
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }
  .sub {
    max-width: 340px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .list-head {
    display: grid;
    grid-template-columns: minmax(170px, 1.2fr) 2fr 90px 130px;
    gap: 12px;
    align-items: center;
    padding: 0 0 6px;
    border-bottom: 0.5px solid var(--hairline);
    font-size: 11.5px;
    font-weight: 600;
    color: var(--ink-3);
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: grid;
    grid-template-columns: minmax(170px, 1.2fr) 2fr 90px 130px;
    gap: 12px;
    align-items: center;
    padding: 6px 0;
    border-bottom: 0.5px solid var(--hairline);
    font-size: 13px;
  }
  li.mine .name {
    font-weight: 600;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sw {
    width: 8px;
    height: 8px;
    border-radius: 2px;
    flex: none;
  }
  .tag {
    font-size: 10.5px;
    font-weight: 500;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--surface-press);
    color: var(--ink-2);
    flex: none;
  }
  .mn {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .bar {
    position: relative;
    height: 8px;
    border-radius: 4px;
    background: var(--surface-press);
  }
  .fill {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    border-radius: 4px;
    opacity: 0.85;
  }
  .mark {
    position: absolute;
    top: -3px;
    bottom: -3px;
    width: 2px;
    margin-left: -1px;
    background: var(--ink);
    border-radius: 1px;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .delta {
    display: inline-flex;
    justify-content: flex-end;
    align-items: center;
    gap: 4px;
    color: var(--ink-2);
  }
  .delta.down :global(svg) {
    color: var(--good-ink);
  }
  .delta.up :global(svg) {
    color: var(--warn-ink);
  }
  .excluded {
    margin: 10px 0 0;
    font-size: 12px;
    color: var(--ink-3);
  }
  .key {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .mk {
    display: inline-block;
    width: 2px;
    height: 12px;
    background: var(--ink);
    border-radius: 1px;
  }
  .spacer {
    flex: 1;
  }
  @container main (max-width: 1040px) {
    li,
    .list-head {
      grid-template-columns: minmax(150px, 1.3fr) minmax(40px, 1.5fr) 80px 110px;
      gap: 10px;
    }
  }
  /* narrow: the two figures stay side by side in two equal columns, and their lines wrap */
  @container main (max-width: 700px) {
    .sum {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .fig {
      padding: 0 0 0 16px;
    }
    .val {
      font-size: 22px;
    }
    .sub {
      white-space: normal;
    }
    li,
    .list-head {
      grid-template-columns: 1fr 80px;
    }
    .bar,
    .delta,
    .list-head .key,
    .list-head span:last-child {
      display: none;
    }
  }
</style>
