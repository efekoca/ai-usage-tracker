<script lang="ts">
  import type { Provider, WidgetData, WidgetItemKind, WidgetPeriod, WidgetSettings } from '../lib/api'
  import { fmtCompact, fmtDec, fmtDuration, fmtMoney, fmtPct, fmtSpan, fmtTime, has, limitShown, lower, t, toolLabel, type LimitMode } from '../lib/i18n.svelte'
  import { nameAccount, toolColor } from '../lib/store.svelte'
  import { poolRank } from '../lib/pools'
  import { elapsedPct } from '../lib/limitRows'
  import { page } from '../lib/page.svelte'
  import BrandIcon from './BrandIcon.svelte'
  import Icon from './Icon.svelte'
  import CachePie from './CachePie.svelte'
  import { cacheTone, clip, mmss } from '../lib/caches'

  let {
    data,
    ws,
    mode = 'used',
    colors = {},
    tintIcons = false,
    accountNames = {},
    root = $bindable(),
  }: {
    data: WidgetData | null
    ws: WidgetSettings
    mode?: LimitMode
    colors?: Partial<Record<Provider, string>>
    tintIcons?: boolean
    accountNames?: Record<string, string>
    root?: HTMLElement
  } = $props()

  const on = (k: WidgetItemKind) => ws.items.some((i) => i.kind === k && i.enabled)
  const order = $derived(ws.items.filter((i) => i.enabled).map((i) => i.kind))
  const limitKinds: WidgetItemKind[] = ['limit_five_hour', 'limit_seven_day', 'limit_seven_day_fable']
  const showOpencode = $derived(on('opencode') && !!data?.opencode)
  const statKinds = $derived(order.filter((k) => !limitKinds.includes(k) && k !== 'opencode'))
  const limitOrder = $derived(order.filter((k) => limitKinds.includes(k)))
  const rowKinds = $derived(order.filter((k) => (k === limitOrder[0] && providers.length > 0) || (k === 'opencode' && showOpencode)))

  const period = $derived(data ? data[ws.primary_period] : null)
  const rankOf = (p: Provider) => {
    const i = (ws.provider_order ?? []).indexOf(p)
    return i < 0 ? 99 : i
  }
  const providers = $derived(
    (data?.providers ?? []).filter((p) => ws.providers.length === 0 || ws.providers.includes(p)).sort((a, b) => rankOf(a) - rankOf(b)) as Provider[],
  )
  // each provider's account in use, then its other accounts the user chose
  const inUse = (p: Provider) => data?.limits.find((l) => l.provider === p && l.active)?.account ?? null
  const othersOf = (p: Provider) => (ws.accounts ?? []).filter((id) => id !== inUse(p) && (data?.accounts ?? []).some((a) => a.provider === p && a.id === id))
  // rows are named by account only where a provider shows more than one
  const accountTag = (p: Provider, id: string | null) =>
    !othersOf(p).length ? '' : id === null ? t('accounts.unknown') : nameAccount(id, p, data?.accounts ?? [], accountNames, true)
  // a provider with several pools (Antigravity) gets a row per pool when all are shown
  const entries = $derived(
    providers.flatMap((p) => {
      const one = (pool: string | null, account: string | null = null) => ({ p, pool, account })
      if (p === 'openai' || p === 'anthropic') return [one(null), ...othersOf(p).map((id) => one(null, id))]
      if (p !== 'google' || ws.antigravity_pool === 'fullest' || !ws.antigravity_pool) return [one(null)]
      if (ws.antigravity_pool !== 'all') return [one(ws.antigravity_pool)]
      const pools = [...new Set((data?.limits ?? []).filter((l) => l.provider === p && l.limit_id).map((l) => l.limit_id))]
      if (!pools.length) return [one(null)]
      return pools.sort((a, b) => (a === 'gemini' ? -1 : b === 'gemini' ? 1 : a.localeCompare(b))).map((pool) => one(pool))
    }),
  )
  const periodLabel = $derived(t(`widget.period.${ws.primary_period}`))

  function limit(p: Provider, w: string, pool: string | null, account: string | null) {
    // with several pools (Antigravity) the fullest current one is shown, as in the tray
    const mine = (x: { active: boolean; account: string | null }) => (account === null ? x.active : x.account === account)
    const l = (data?.limits ?? []).filter((x) => x.provider === p && x.window === w && (pool === null || x.limit_id === pool) && mine(x)).sort((a, b) => poolRank(b) - poolRank(a))[0]
    if (!l) return null
    // a full week leaves none of the five hours, whatever their own percentage says
    const locked = l.blocked && l.state !== 'reset' && l.state !== 'stale'
    const known = !locked && l.state === 'fresh' && l.used_pct !== null
    // 'behind': the current value is unknown, so only the last reading is shown
    const last = !locked && l.state === 'behind' && l.used_pct !== null ? { pct: limitShown(l.used_pct, mode), ago: l.observed_ms ? fmtDuration(now - l.observed_ms) : '' } : null
    const pct = known ? Math.max(0, Math.min(100, l.used_pct as number)) : null
    // a window that has reset keeps its past reset time
    const resets = !locked && l.resets_at !== null && l.resets_at * 1000 > now ? l.resets_at : null
    const ran = known ? elapsedPct(l, now) : null
    const mark = ran === null ? null : limitShown(ran, mode)
    return { pct, val: pct === null ? null : limitShown(pct, mode), mark, last, locked, resets, estimated: l.accuracy === 'estimated', captured: l.accuracy === 'captured' }
  }
  const USUAL_WINDOWS = ['five_hour', 'seven_day']
  const PLAN_FALLBACK = ['one_day', 'thirty_day']
  // When a plan has neither 5-hour nor 7-day limits (e.g. Codex free's 30-day window), show its
  // own window(s) whenever a standard limit row is enabled, matching `tileWindows` in the panel.
  function windowsFor(p: Provider, pool: string | null, account: string | null, kinds: WidgetItemKind[]) {
    const wanted = kinds.map((k) => k.slice('limit_'.length))
    const rows = wanted.map((w) => ({ w, l: limit(p, w, pool, account) })).filter((x) => x.l !== null) as { w: string; l: NonNullable<ReturnType<typeof limit>> }[]
    if (rows.length || !wanted.some((w) => USUAL_WINDOWS.includes(w)) || USUAL_WINDOWS.some((w) => limit(p, w, pool, account) !== null)) return rows
    return PLAN_FALLBACK.map((w) => ({ w, l: limit(p, w, pool, account) })).filter((x) => x.l !== null) as { w: string; l: NonNullable<ReturnType<typeof limit>> }[]
  }
  // a tool's own color only for the calm range; warnings keep their colors
  const level = (pct: number, p: Provider) => (pct >= ws.high_at ? 'var(--critical)' : pct >= ws.warn_at ? 'var(--serious)' : colors?.[p] || 'var(--w-accent)')
  const winShort = (w: string) =>
    w === 'five_hour'
      ? t('widget.5h')
      : w === 'seven_day_fable'
        ? t('widget.fable')
        : w === 'one_day'
          ? t('panel.window.one_day')
          : w === 'thirty_day'
            ? t('panel.window.thirty_day')
            : t('widget.week')

  let now = $state(Date.now())
  $effect(() => {
    if (!page.visible) return
    now = Date.now()
    const id = setInterval(() => (now = Date.now()), 30_000)
    return () => clearInterval(id)
  })
  // the cache countdown ticks by the second, and only while there is one on screen
  let tick = $state(Date.now())
  $effect(() => {
    if (!data?.cache || !page.visible) return
    tick = Date.now()
    const id = setInterval(() => (tick = Date.now()), 1000)
    return () => clearInterval(id)
  })
  const cacheLeft = $derived(data?.cache ? Math.max(0, data.cache.expires_ms - tick) : 0)

  const R = 15
  const C = 2 * Math.PI * R
  // models without a price add nothing, so such a sum is only a lower bound
  const money = (unpriced: boolean | undefined, usd: number) => (unpriced ? `≥ ${fmtMoney(usd)}` : fmtMoney(usd))
  const partial = (p: WidgetPeriod | null) => (p?.has_unpriced ? t('widget.unpriced') : undefined)
  const primaryValue = $derived(period ? (ws.primary_metric === 'tokens' ? fmtCompact(period.tokens) : money(period.has_unpriced, period.cost_usd)) : '–')
  const opencode = $derived.by(() => {
    const u = period?.tools.find((x) => x.tool === 'opencode')
    if (!period) return null
    const tokens = fmtCompact(u?.tokens ?? 0)
    const cost = money(u?.has_unpriced, u?.cost_usd ?? 0)
    return ws.primary_metric === 'tokens' ? { main: tokens, rest: cost } : { main: cost, rest: `${tokens} ${lower(t('metric.tokens'))}` }
  })
  const secondaryValue = $derived(period ? (ws.primary_metric === 'tokens' ? money(period.has_unpriced, period.cost_usd) : fmtCompact(period.tokens) + ' ' + lower(t('metric.tokens'))) : '')
</script>

{#snippet stat(kind: WidgetItemKind)}
  {#if kind === 'primary'}
    <div class="primary">
      {#if ws.show_labels}<span class="label">{periodLabel}</span>{/if}
      <span class="big num" title={ws.primary_metric === 'cost' ? partial(period) : undefined}>{primaryValue}</span>
    </div>
  {:else if kind === 'cost'}
    <span class="secondary num" title={ws.primary_metric === 'tokens' ? partial(period) : undefined}>{secondaryValue}</span>
  {:else if kind === 'tools' && period}
    <div class="tools">
      {#each period.tools as tl (tl.tool)}
        <span class="tool"><i style="background:{toolColor[tl.tool]}"></i>{#if ws.show_labels}<span class="tn">{toolLabel(tl.tool)}</span>{/if}<b class="num" title={ws.primary_metric === 'cost' && tl.has_unpriced ? t('widget.unpriced') : undefined}>{ws.primary_metric === 'tokens' ? fmtCompact(tl.tokens) : money(tl.has_unpriced, tl.cost_usd)}</b></span>
      {/each}
    </div>
  {:else if kind === 'week_tokens' && data}
    <span class="mini">{#if ws.show_labels}<span class="ml">{t('widget.period.days7')}</span>{/if}<b class="num">{fmtCompact(data.days7.tokens)}</b></span>
  {:else if kind === 'week_cost' && data}
    <span class="mini">{#if ws.show_labels}<span class="ml">{t('widget.period.days7')}</span>{/if}<b class="num" title={partial(data.days7)}>{money(data.days7.has_unpriced, data.days7.cost_usd)}</b></span>
  {:else if kind === 'month_cost' && data}
    <span class="mini">{#if ws.show_labels}<span class="ml">{t('widget.period.month1')}</span>{/if}<b class="num" title={partial(data.month1)}>{money(data.month1.has_unpriced, data.month1.cost_usd)}</b></span>
  {:else if kind === 'updated' && data}
    <span class="updated">{t('widget.updated', { t: fmtTime(data.updated_ms) })}</span>
  {/if}
{/snippet}

{#snippet name(p: Provider, pool: string | null, account: string | null)}
  {@const tag = accountTag(p, account ?? inUse(p))}
  {@const short = tag || (pool && has(`widget.pool.${p}.${pool}`) ? t(`widget.pool.${p}.${pool}`) : '')}
  {@const title = tag ? `${t(`provider.${p}`)} · ${tag}` : short ? `${t(`provider.${p}`)} · ${t(`limits.pool.${p}.${pool}`)}` : t(`provider.${p}`)}
  {#if ws.show_labels}
    <!-- a pool row names its pool where the others name the mode, so it is no wider -->
    <span class="pn" title={short ? title : undefined}>{#if ws.show_icons}<BrandIcon provider={p} color={tintIcons ? colors?.[p] : null} always />{/if}{t(`provider.${p}`)} <span class="mode">{short || t(`widget.mode.${mode}`)}</span></span>
  {:else if ws.show_icons}
    <span class="pn"><BrandIcon provider={p} color={tintIcons ? colors?.[p] : null} label={title} always /></span>
  {/if}
{/snippet}

{#snippet opencodeRow()}
  {@const name = toolLabel('opencode')}
  {#if opencode}
    {#if ws.limit_style === 'ring'}
      <div class="ring" role="img" aria-label="{name} {periodLabel}: {opencode.main}, {opencode.rest}">
        <span class="mark">
          <svg viewBox="0 0 40 40" aria-hidden="true"><circle cx="20" cy="20" r={R} class="track" /></svg>
          <BrandIcon provider="opencode" size={13} always />
        </span>
        <div class="rl">
          {#if ws.show_labels}<span class="pn">{name} <span class="mode">{lower(periodLabel)}</span></span>{/if}
          <span class="sub"><b class="num strong">{opencode.main}</b> · {opencode.rest}</span>
        </div>
      </div>
    {:else if ws.limit_style === 'bar'}
      <div class="barrow">
        {#if ws.show_labels}
          <span class="pn">{#if ws.show_icons}<BrandIcon provider="opencode" always />{/if}{name} <span class="mode">{lower(periodLabel)}</span></span>
        {:else if ws.show_icons}
          <span class="pn"><BrandIcon provider="opencode" label={name} always /></span>
        {/if}
        <div class="bh">
          <span class="sub">{opencode.rest}</span>
          <span class="pv num">{opencode.main}</span>
        </div>
      </div>
    {:else}
      <span class="textlimit">
        {#if ws.show_labels}
          <span class="pn">{#if ws.show_icons}<BrandIcon provider="opencode" always />{/if}{name}</span>
        {:else if ws.show_icons}
          <span class="pn"><BrandIcon provider="opencode" label={name} always /></span>
        {/if}
        <b class="num">{opencode.main}</b>
      </span>
    {/if}
  {/if}
{/snippet}

{#snippet rows(kind: WidgetItemKind)}
  {#if kind === 'opencode'}
    {@render opencodeRow()}
  {:else}
    {#each entries as e (`${e.p}:${e.pool}:${e.account}`)}{@render providerLimits(e.p, e.pool, e.account, limitOrder)}{/each}
  {/if}
{/snippet}

{#snippet cache()}
  {@const c = data?.cache}
  {#if c}
    {@const tone = cacheTone(c, cacheLeft)}
    <span class="cache" title={t('widget.cache.help')}>
      <CachePie frac={cacheLeft / c.ttl_ms} {tone} size={11} />
      <!-- cut as the menu bar cuts it, so a long project name does not widen the widget -->
      <span class="who" title={c.project && clip(c.project, 16) !== c.project ? c.project : undefined}>{c.project ? clip(c.project, 16) : t('widget.cache')}</span>
      <b class="left {tone}">{mmss(cacheLeft)}</b>
      {#if c.more}<span class="more" title={t('widget.cache.more', { n: c.more })}>+{c.more}</span>{/if}
    </span>
  {/if}
{/snippet}

{#snippet providerLimits(p: Provider, pool: string | null, account: string | null, kinds: WidgetItemKind[])}
  {@const rows = windowsFor(p, pool, account, kinds)}
  {@const tag = accountTag(p, account ?? inUse(p))}
  {#if rows.length}
    {@const lead = rows[0]}
    {#if ws.limit_style === 'ring'}
      <div class="ring" role="img" aria-label="{t(`provider.${p}`)}{tag ? ` ${tag}` : pool && has(`widget.pool.${p}.${pool}`) ? ` ${t(`widget.pool.${p}.${pool}`)}` : ''} {rows.map((r) => `${winShort(r.w)} ${r.l.locked ? t('panel.short.locked') : r.l.val !== null ? fmtPct(r.l.val) : r.l.last ? t('widget.lastReading', { pct: fmtPct(r.l.last.pct), t: r.l.last.ago }) : '—'}`).join(', ')}">
        <svg viewBox="0 0 40 40" aria-hidden="true">
          <circle cx="20" cy="20" r={R} class="track" />
          {#if lead.l.pct !== null}
            <circle cx="20" cy="20" r={R} class="arc" stroke={level(lead.l.pct, p)} stroke-dasharray="{((lead.l.val ?? 0) / 100) * C} {C}" transform="rotate(-90 20 20)" />
          {/if}
          {#if lead.l.locked}
            <g class="lock" transform="translate(14 13)"><rect x="0.75" y="5.5" width="10.5" height="8" rx="2" /><path d="M3.25 5.5V4a2.75 2.75 0 0 1 5.5 0v1.5" /></g>
          {:else}
            <text x="20" y="20" dy="0.35em" text-anchor="middle">{lead.l.val !== null ? fmtDec(lead.l.val) : lead.l.last ? '?' : '–'}</text>
          {/if}
        </svg>
        <div class="rl">
          {@render name(p, pool, account)}
          <span class="sub">
            {winShort(lead.w)}{lead.l.estimated ? ' ≈' : ''}{lead.l.locked ? ` · ${t('panel.short.locked')}` : lead.l.last ? ` · ${t('widget.lastShort', { pct: fmtPct(lead.l.last.pct) })}` : ws.show_reset_time && lead.l.resets ? ` · ${fmtSpan(lead.l.resets * 1000 - now)}` : ''}
            {#each rows.slice(1) as r (r.w)}
              · {winShort(r.w)} <b class="num" style="color:{r.l.pct !== null && r.l.pct >= ws.warn_at ? level(r.l.pct, p) : 'inherit'}">{r.l.locked ? t('panel.short.locked') : r.l.val !== null ? fmtPct(r.l.val) : r.l.last ? '?' : '—'}</b>
            {/each}
          </span>
        </div>
      </div>
    {:else if ws.limit_style === 'bar'}
      <div class="barrow">
        {@render name(p, pool, account)}
        {#each rows as r (r.w)}
          <div class="bh">
            <span class="sub">{winShort(r.w)}{ws.show_reset_time && r.l.resets ? ` · ${fmtSpan(r.l.resets * 1000 - now)}` : ''}</span>
            <span class="pv num">{#if r.l.locked}<Icon name="lock" size={12} />{:else}{r.l.val !== null ? fmtPct(r.l.val) : r.l.last ? '?' : '—'}{r.l.estimated ? ' ≈' : ''}{/if}</span>
          </div>
          <div class="bt-wrap">
            <div class="bt"><span style="width:{r.l.val ?? 0}%;background:{r.l.pct !== null ? level(r.l.pct, p) : 'transparent'}"></span></div>
            {#if r.l.mark !== null}<span class="bm" style:left="{r.l.mark}%"></span>{/if}
          </div>
        {/each}
      </div>
    {:else}
      <span class="textlimit">
        {@render name(p, pool, account)}
        {#each rows as r, i (r.w)}
          {#if i > 0}<span class="sub">·</span>{/if}
          <span class="sub">{winShort(r.w)}</span>
          <b class="num" style="color:{r.l.pct !== null && r.l.pct >= ws.warn_at ? level(r.l.pct, p) : 'inherit'}">{r.l.locked ? t('panel.short.locked') : r.l.val !== null ? fmtPct(r.l.val) : r.l.last ? '?' : '—'}</b>
        {/each}
      </span>
    {/if}
  {/if}
{/snippet}

<div
  bind:this={root}
  class="w {ws.layout}"
  class:bordered={ws.border}
  class:shadowed={ws.shadow}
  class:proportional={!ws.tabular_nums}
  style="zoom:{ws.scale};--alpha:{Math.round(ws.opacity * 100)}%;--radius:{ws.corner_radius}px;--ts:{ws.text_scale};--ns:{ws.number_scale};--nw:{ws.number_weight};{ws.font_family ? `--wfont:'${ws.font_family}', var(--font);` : ''}{ws.accent ? `--w-accent:${ws.accent};` : ''}"
>
  {#if !data}
    <span class="sub">…</span>
  <!-- nothing is read at all; a pick of providers that are no longer read still shows the figures -->
  {:else if (data.providers ?? []).length === 0 && !showOpencode}
    <span class="sub">{t('widget.noSources')}</span>
  {:else if ws.layout === 'line'}
    {#each order as kind (kind)}
      {#if rowKinds.includes(kind)}
        {@render rows(kind)}
      {:else if !limitKinds.includes(kind) && kind !== 'opencode'}
        {@render stat(kind)}
      {/if}
    {/each}
    {#if cacheLeft > 0}{@render cache()}{/if}
  {:else}
    {#if statKinds.length || cacheLeft > 0}
      <div class="col stats">
        {#each statKinds as kind (kind)}{@render stat(kind)}{/each}
        {#if cacheLeft > 0}{@render cache()}{/if}
      </div>
    {/if}
    {#if rowKinds.length}
      <div class="col limits" class:barstyle={ws.limit_style === 'bar'}>
        {#each rowKinds as kind (kind)}{@render rows(kind)}{/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .w {
    --w-accent: var(--accent);
    display: inline-flex;
    gap: 16px;
    padding: 12px 14px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--surface) var(--alpha), transparent);
    color: var(--ink);
    font-family: var(--wfont, var(--font));
    -webkit-user-select: none;
    user-select: none;
    box-sizing: border-box;
    white-space: nowrap;
  }
  .w.proportional .num,
  .w.proportional text {
    font-variant-numeric: proportional-nums;
  }
  .w.bordered {
    border: 0.5px solid var(--hairline-strong);
  }
  .w.shadowed {
    /* room for the shadow inside the self-sized window */
    margin: 10px 14px 18px;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.12), 0 8px 24px rgba(0, 0, 0, 0.18);
  }
  .w.horizontal {
    flex-direction: row;
    align-items: center;
  }
  .w.vertical {
    flex-direction: column;
    align-items: stretch;
    gap: 12px;
  }
  .w.line {
    flex-direction: row;
    align-items: center;
    gap: 12px;
    padding: 7px 12px;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .limits {
    gap: 6px;
  }
  .limits.barstyle {
    gap: 8px;
    min-width: 150px;
  }
  .primary {
    display: flex;
    flex-direction: column;
  }
  .label,
  .ml {
    font-size: calc(11px * var(--ts));
    font-weight: 500;
    color: var(--ink-2);
  }
  .big {
    font-size: calc(26px * var(--ns));
    font-weight: var(--nw);
    letter-spacing: -0.03em;
    line-height: 1.1;
  }
  .line .big {
    font-size: calc(16px * var(--ns));
  }
  .line .primary {
    flex-direction: row;
    align-items: baseline;
    gap: 6px;
  }
  .secondary {
    font-size: calc(12.5px * var(--ts));
    color: var(--ink-2);
  }
  .mini {
    display: inline-flex;
    gap: 6px;
    align-items: baseline;
    font-size: calc(12px * var(--ts));
  }
  .tools {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .line .tools {
    flex-direction: row;
    gap: 10px;
  }
  .tool {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: calc(12px * var(--ts));
  }
  .tool i {
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .tn {
    color: var(--ink-2);
  }
  .updated {
    font-size: calc(10.5px * var(--ts));
    color: var(--ink-3);
  }
  .cache {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    font-size: calc(10.5px * var(--ts));
    color: var(--ink-2);
    font-variant-numeric: tabular-nums;
  }
  .cache .who {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cache .left {
    font-weight: 600;
    color: var(--ink);
  }
  .cache .left.soon {
    color: var(--warn-ink);
  }
  .cache .left.urgent {
    color: var(--bad-ink);
  }
  .cache .more {
    color: var(--ink-3);
  }
  .ring {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .ring svg {
    width: calc(34px * var(--ts));
    height: calc(34px * var(--ts));
    flex: none;
  }
  .track {
    fill: none;
    stroke: var(--surface-press);
    stroke-width: 4;
  }
  .arc {
    fill: none;
    stroke-width: 4;
    stroke-linecap: round;
    transition: stroke-dasharray 600ms var(--ease);
  }
  text {
    font-size: 10.5px;
    font-weight: var(--nw);
    fill: var(--ink);
  }
  .lock {
    fill: none;
    stroke: var(--ink-2);
    stroke-width: 1.5;
    stroke-linecap: round;
  }
  .mark {
    position: relative;
    display: grid;
    place-items: center;
    flex: none;
    width: calc(34px * var(--ts));
    height: calc(34px * var(--ts));
    color: var(--ink-2);
  }
  .mark svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .mark :global(.brand) {
    position: relative;
    width: calc(13px * var(--ts));
    height: calc(13px * var(--ts));
  }
  .strong {
    color: var(--ink);
    font-weight: var(--nw);
  }
  .rl {
    display: flex;
    flex-direction: column;
    line-height: 1.2;
  }
  .pn {
    font-size: calc(12px * var(--ts));
    font-weight: 600;
  }
  .pn :global(.brand) {
    width: 1.05em;
    height: 1.05em;
    margin-right: 0.35em;
  }
  .mode {
    font-weight: 400;
    color: var(--ink-3);
  }
  .sub {
    font-size: calc(10.5px * var(--ts));
    color: var(--ink-2);
    font-weight: 400;
  }
  .barrow {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .bh {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    align-items: baseline;
  }
  .pv {
    font-size: calc(12px * var(--ts));
    font-weight: var(--nw);
  }
  .bt-wrap {
    position: relative;
  }
  .bt {
    height: 5px;
    border-radius: 3px;
    background: var(--surface-press);
    overflow: hidden;
  }
  .bt span {
    display: block;
    height: 100%;
    border-radius: 3px;
    transition: width 600ms var(--ease);
  }
  .bm {
    position: absolute;
    top: -2px;
    bottom: -2px;
    width: 2px;
    margin-left: -1px;
    border-radius: 1px;
    background: var(--ink);
    box-shadow: 0 0 0 1px var(--surface);
    pointer-events: none;
  }
  .textlimit {
    display: inline-flex;
    gap: 4px;
    align-items: baseline;
    font-size: calc(12px * var(--ts));
  }
</style>
