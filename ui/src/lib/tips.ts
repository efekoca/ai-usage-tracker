import type { PlanAdvice, PlansFile, Tip, Tips } from './api'
import { fmtCompact, fmtDuration, fmtInt, fmtMoney, fmtPct, has, i18n, t, toolLabel } from './i18n.svelte'
import { shortModel } from './caches'
import { fitsReason } from './plans'
import { markTint, providerAccount } from './store.svelte'

export interface TipView {
  icon: string
  title: string
  body: string
  amount: string | null
  share: string | null
}

export type TipCategory = 'cost' | 'context' | 'reliability'

export interface TipFact {
  label: string
  value: string
}

export interface TipPair {
  model: string
  alt: string
  conversations: string
  now: string
  altCost: string
  diff: string
}

export interface TipItem {
  id: string
  tip: Tip
  icon: string
  title: string
  body: string
  what: string
  how: string
  category: TipCategory
  categoryLabel: string
  primaryMetric: string
  secondaryMetric: string | null
  extraUsd: number
  tint: string
  facts: TipFact[]
  link: { target: string; label: string } | null
  pairs?: TipPair[]
}

export interface TipsSummary {
  extraUsd: number
  extraPct: number
  count: number
  costCount: number
  requests: number
  toolCalls: number
  costUsd: number
}

export interface PlanItem {
  id: string
  advice: PlanAdvice
  provider: PlanAdvice['provider']
  providerColor: string | null
  who: string
  planName: string
  detected: boolean
  tone: 'warn' | 'save' | 'ok' | 'info'
  icon: string
  title: string
  price: string
  source: string | null
  hasFacts: boolean
  fivePeak: number | null
  fiveFull: number
  fiveLine: string | null
  weekPeak: number | null
  weekFull: number
  weekLine: string | null
  observedLabel: string
  why: string[]
}

function toolName(tool: string, name: string) {
  const mcp = name.match(/^mcp__(.+?)__(.+)$/)
  if (mcp) return `${mcp[2]} (MCP: ${mcp[1].replaceAll('_', ' ')})`
  return has(`tools.${tool}.${name}`) ? t(`tools.${tool}.${name}`) : name
}

export function formatTip(tip: Tip): TipView {
  const k = `tip.${tip.kind}`
  switch (tip.kind) {
    case 'cache_rebuild':
      return { icon: 'cache', title: t(`${k}.title`), body: t(`${k}.body`, { n: fmtInt(tip.requests), sessions: fmtInt(tip.sessions), tokens: fmtCompact(tip.tokens), usd: fmtMoney(tip.extra_usd) }), amount: fmtMoney(tip.extra_usd), share: fmtPct(tip.cost_share_pct, 1) }
    case 'long_context':
      return { icon: 'context', title: t(`${k}.title`), body: t(`${k}.body`, { n: fmtInt(tip.requests), usd: fmtMoney(tip.extra_usd), models: tip.models.join(', ') }), amount: fmtMoney(tip.extra_usd), share: fmtPct(tip.cost_share_pct, 1) }
    case 'fast_mode':
    case 'residency':
      return { icon: 'clock', title: t(`${k}.title`), body: t(`${k}.body`, { n: fmtInt(tip.requests), usd: fmtMoney(tip.extra_usd) }), amount: fmtMoney(tip.extra_usd), share: fmtPct(tip.cost_share_pct, 1) }
    case 'large_contexts':
      return {
        icon: 'context',
        title: t(`${k}.title`),
        body: t(`${k}.body`, { n: fmtInt(tip.requests), threshold: fmtCompact(tip.threshold), rp: fmtPct(tip.requests_pct, 0), cp: fmtPct(tip.cost_share_pct, 0), usd: fmtMoney(tip.cost_usd) }),
        amount: null,
        share: null,
      }
    case 'tool_errors': {
      const known = tip.known ?? (tip.rate_pct > 0 ? Math.round((tip.failed * 100) / tip.rate_pct) : tip.calls)
      const unknown = Math.max(0, tip.calls - known)
      return {
        icon: 'warning',
        title: t(`${k}.title`, { tool: toolLabel(tip.tool), name: toolName(tip.tool, tip.name) }),
        body:
          t(`${k}.body`, { known: fmtInt(known), rate: fmtPct(tip.rate_pct, 0), failed: fmtInt(tip.failed) }) +
          (unknown > 0 ? ' ' + t(`${k}.unknown`, { n: fmtInt(unknown) }) : ''),
        amount: null,
        share: null,
      }
    }
    case 'smaller_model':
      return {
        icon: 'smaller',
        title: t(`${k}.title`),
        body: t(`${k}.body`, { n: fmtInt(tip.conversations), of: fmtInt(tip.of), req: fmtInt(tip.max_requests), calls: fmtInt(tip.max_calls), usd: fmtMoney(tip.cost_usd), alt: fmtMoney(tip.alt_usd) }),
        amount: fmtMoney(tip.extra_usd),
        share: fmtPct(tip.cost_share_pct, 1),
      }
  }
}

/** A finding's id from what it is about, so the open one stays open when the period or the order changes. */
function tipId(tip: Tip): string {
  return tip.kind === 'tool_errors' ? `${tip.kind}-${tip.tool}-${tip.name}` : tip.kind
}

export function buildTipItems(tips: Tip[]): TipItem[] {
  return tips.map((tip) => {
    const base = formatTip(tip)
    const what = t(`tip.${tip.kind}.what`)
    const how = t(`tip.${tip.kind}.how`)
    switch (tip.kind) {
      case 'cache_rebuild':
        return {
          id: tipId(tip),
          tip,
          icon: base.icon,
          title: base.title,
          body: base.body,
          what,
          how,
          category: 'cost',
          categoryLabel: t('tips.cat.cost'),
          primaryMetric: `+${fmtMoney(tip.extra_usd)}`,
          secondaryMetric: t('tips.share', { pct: fmtPct(tip.cost_share_pct, 1) }),
          extraUsd: tip.extra_usd,
          tint: 'var(--s2)',
          facts: [
            { label: t('tips.fact.requests'), value: fmtInt(tip.requests) },
            { label: t('tips.fact.sessions'), value: fmtInt(tip.sessions) },
            { label: t('tips.fact.rewritten'), value: fmtCompact(tip.tokens) },
            { label: t('tips.fact.costShare'), value: fmtPct(tip.cost_share_pct, 1) },
          ],
          link: { target: 'efficiency:cache', label: t('tips.openCache') },
        }
      case 'long_context':
        return {
          id: tipId(tip),
          tip,
          icon: base.icon,
          title: base.title,
          body: base.body,
          what,
          how,
          category: 'cost',
          categoryLabel: t('tips.cat.cost'),
          primaryMetric: `+${fmtMoney(tip.extra_usd)}`,
          secondaryMetric: t('tips.share', { pct: fmtPct(tip.cost_share_pct, 1) }),
          extraUsd: tip.extra_usd,
          tint: 'var(--s4)',
          facts: [
            { label: t('tips.fact.requests'), value: fmtInt(tip.requests) },
            { label: t('tips.fact.costShare'), value: fmtPct(tip.cost_share_pct, 1) },
            { label: t('tips.fact.models'), value: tip.models.join(', ') },
          ],
          link: { target: 'efficiency:context', label: t('tips.openContext') },
        }
      case 'fast_mode':
      case 'residency':
        return {
          id: tipId(tip),
          tip,
          icon: base.icon,
          title: base.title,
          body: base.body,
          what,
          how,
          category: 'cost',
          categoryLabel: t('tips.cat.cost'),
          primaryMetric: `+${fmtMoney(tip.extra_usd)}`,
          secondaryMetric: t('tips.share', { pct: fmtPct(tip.cost_share_pct, 1) }),
          extraUsd: tip.extra_usd,
          tint: 'var(--s4)',
          facts: [
            { label: t('tips.fact.requests'), value: fmtInt(tip.requests) },
            { label: t('tips.fact.costShare'), value: fmtPct(tip.cost_share_pct, 1) },
          ],
          link: { target: 'usage:models', label: t('tips.openModels') },
        }
      case 'large_contexts':
        return {
          id: tipId(tip),
          tip,
          icon: base.icon,
          title: base.title,
          body: base.body,
          what,
          how,
          category: 'context',
          categoryLabel: t('tips.cat.context'),
          primaryMetric: fmtPct(tip.cost_share_pct, 0),
          secondaryMetric: fmtMoney(tip.cost_usd),
          extraUsd: 0,
          tint: 'var(--s1)',
          facts: [
            { label: t('tips.fact.cost'), value: fmtMoney(tip.cost_usd) },
            { label: t('tips.fact.costShare'), value: fmtPct(tip.cost_share_pct, 0) },
            { label: t('tips.fact.requests'), value: `${fmtInt(tip.requests)} (${fmtPct(tip.requests_pct, 0)})` },
            { label: t('tips.fact.threshold'), value: `>${fmtCompact(tip.threshold)}` },
          ],
          link: { target: 'efficiency:context', label: t('tips.openContext') },
        }
      case 'tool_errors': {
        const known = tip.known ?? (tip.rate_pct > 0 ? Math.round((tip.failed * 100) / tip.rate_pct) : tip.calls)
        return {
          id: tipId(tip),
          tip,
          icon: base.icon,
          title: base.title,
          body: base.body,
          what,
          how,
          category: 'reliability',
          categoryLabel: t('tips.cat.reliability'),
          primaryMetric: fmtPct(tip.rate_pct, 0),
          secondaryMetric: `${fmtInt(tip.failed)} / ${fmtInt(known)}`,
          extraUsd: 0,
          tint: 'var(--s8)',
          facts: [
            { label: t('tips.fact.errorRate'), value: fmtPct(tip.rate_pct, 0) },
            { label: t('tips.fact.failed'), value: fmtInt(tip.failed) },
            { label: t('tips.fact.known'), value: fmtInt(known) },
          ],
          link: { target: 'sessions:list', label: t('tips.openSessions') },
        }
      }
      case 'smaller_model': {
        // the advice names the model that would have saved the most
        const top = tip.pairs[0]
        return {
          id: tipId(tip),
          tip,
          icon: base.icon,
          title: base.title,
          body: base.body,
          what: top ? t(`tip.${tip.kind}.what`, { model: shortModel(top.alt), cmd: /^claude-([a-z]+)/.exec(top.alt)?.[1] ?? top.alt }) : '',
          how: t(`tip.${tip.kind}.how`, { req: fmtInt(tip.max_requests), calls: fmtInt(tip.max_calls) }),
          category: 'cost',
          categoryLabel: t('tips.cat.cost'),
          primaryMetric: `+${fmtMoney(tip.extra_usd)}`,
          secondaryMetric: t('tips.share', { pct: fmtPct(tip.cost_share_pct, 1) }),
          extraUsd: tip.extra_usd,
          tint: 'var(--s7)',
          facts: [
            { label: t('tips.fact.quick'), value: `${fmtInt(tip.conversations)} / ${fmtInt(tip.of)}` },
            { label: t('tips.fact.turns'), value: fmtInt(tip.turns) },
            { label: t('tips.fact.costShare'), value: fmtPct(tip.cost_share_pct, 1) },
          ],
          link: { target: 'sessions:turns', label: t('tips.openTurns') },
          pairs: tip.pairs.map((p) => ({
            model: shortModel(p.model),
            alt: shortModel(p.alt),
            conversations: fmtInt(p.conversations),
            now: fmtMoney(p.cost_usd),
            altCost: fmtMoney(p.alt_usd),
            diff: `+${fmtMoney(p.cost_usd - p.alt_usd)}`,
          })),
        }
      }
    }
  })
}

export function summarizeTips(data: Tips, items: TipItem[]): TipsSummary {
  // the core's own total counts a request with two surcharges once; adding the findings would count it twice
  const extraUsd = data.avoidable_usd ?? items.reduce((sum, item) => sum + item.extraUsd, 0)
  const extraPct = data.cost_usd > 0 ? (extraUsd / data.cost_usd) * 100 : 0
  return {
    extraUsd,
    extraPct,
    count: items.length,
    costCount: items.filter((item) => item.extraUsd > 0).length,
    requests: data.requests,
    toolCalls: data.tool_calls,
    costUsd: data.cost_usd,
  }
}

function fmtNum(x: number) {
  return new Intl.NumberFormat(i18n.lang === 'tr' ? 'tr-TR' : 'en-US', { maximumFractionDigits: 2 }).format(x)
}

export function buildPlanItems(adviceList: PlanAdvice[], plans: PlansFile | null): PlanItem[] {
  return adviceList.map((a) => {
    const list = plans?.providers[a.provider]?.plans ?? []
    const name = (id: string | null) => list.find((p) => p.id === id)?.name ?? id ?? ''
    const pct = (v: number | null) => (v === null ? '—' : fmtPct(v))
    const tone: PlanItem['tone'] =
      a.kind === 'upgrade' || a.kind === 'at_top' ? 'warn' : a.kind === 'downgrade' ? 'save' : a.kind === 'fits' ? 'ok' : 'info'
    const icon = tone === 'warn' ? 'warning' : tone === 'ok' ? 'check' : tone === 'save' ? 'down' : 'info'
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
          ? t('advice.price.more', { usd: fmtMoney(a.monthly_delta_usd) })
          : t('advice.price.less', { usd: fmtMoney(-a.monthly_delta_usd) })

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
        const r = fitsReason(a)
        if (r) why.push(t(`advice.why.${r.key}`, r.proj === undefined ? {} : { to: lower.name, proj: pct(r.proj) }))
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

    const hasFacts = a.kind !== 'no_plan' && a.kind !== 'not_applicable' && (a.five_hour.windows > 0 || a.weekly.windows > 0)
    const fiveLine =
      hasFacts && a.five_hour.windows > 0
        ? t('advice.fact.five', { n: a.five_hour.windows, full: a.five_hour.full, peak: pct(a.five_hour.peak_seen) }) +
          (a.five_hour.full_minutes > 0 ? t('advice.fact.fiveFull', { d: fmtDuration(a.five_hour.full_minutes * 60000) }) : '')
        : null
    const weekLine =
      hasFacts && a.weekly.windows > 0
        ? t('advice.fact.week', { n: a.weekly.windows, full: a.weekly.full, peak: pct(a.weekly.peak_seen) })
        : null

    return {
      id: a.provider + (a.account ?? ''),
      advice: a,
      provider: a.provider,
      providerColor: markTint(a.provider),
      who: a.account ? providerAccount(a.provider, a.account) : t(`provider.${a.provider}`),
      planName: a.plan ? name(a.plan) : '',
      detected: a.detected,
      tone,
      icon,
      title,
      price,
      source: list.find((p) => p.id === (a.suggested ?? a.plan))?.source ?? null,
      hasFacts,
      fivePeak: a.five_hour.windows > 0 ? a.five_hour.peak_seen : null,
      fiveFull: a.five_hour.full,
      fiveLine,
      weekPeak: a.weekly.windows > 0 ? a.weekly.peak_seen : null,
      weekFull: a.weekly.full,
      weekLine,
      observedLabel: t('tips.fact.observed', { n: a.observed_days, of: a.days }),
      why,
    }
  })
}
