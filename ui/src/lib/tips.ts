import type { Tip } from './api'
import { fmtCompact, fmtInt, fmtMoney, fmtPct, has, t, toolLabel } from './i18n.svelte'

export interface TipView {
  icon: string
  title: string
  body: string
  amount: string | null
  share: string | null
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
  }
}
