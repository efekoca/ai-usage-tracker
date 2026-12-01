import type { PromptShare, SubagentCache, Tokens, Totals } from './api'
import { fmtDec, fmtInt, fmtMoney, fmtPct, t } from './i18n.svelte'

const MIN_AFTER = 5
const GAP_PTS = 5

const prompt = (k: Tokens) => k.input + k.cache_read + k.cache_write
const hit = (k: Tokens) => (prompt(k) > 0 ? (k.cache_read / prompt(k)) * 100 : null)
const shareHit = (s: PromptShare) => (s.prompt > 0 ? (s.cache_read / s.prompt) * 100 : null)
const reuse = (x: Totals) => (x.cache_write_with_reads > 0 ? x.cache_read_with_writes / x.cache_write_with_reads : null)
const oneHour = (k: Tokens) => (k.cache_write > 0 ? (k.cache_write_1h / k.cache_write) * 100 : null)
const priced = (x: Totals) => x.events > 0 && x.unpriced_events < x.events

export type SubagentFinding = { tone: 'good' | 'warn' | 'info'; text: string }

/** Findings derived from subagent vs main-conversation cache metrics. */
export function subagentFindings(data: SubagentCache | null): SubagentFinding[] {
  if (!data || data.subagents.events <= 0) return []
  const out: SubagentFinding[] = []
  const mainHit = hit(data.main.tokens)
  const subHit = hit(data.subagents.tokens)
  const writeCost = data.main.cost.cache_write + data.subagents.cost.cache_write
  const writeShare = writeCost > 0 ? (data.subagents.cost.cache_write / writeCost) * 100 : null
  const perRun = data.runs > 0 ? data.subagents.events / data.runs : null

  const after = shareHit(data.main_after_run)
  const other = shareHit(data.main_other)
  if (data.main_after_run.requests < MIN_AFTER || after === null || other === null) {
    out.push({ tone: 'info', text: t('subcache.f.mainFew', { n: fmtInt(data.main_after_run.requests), min: MIN_AFTER }) })
  } else {
    const args = { after: fmtPct(after, 1), other: fmtPct(other, 1) }
    out.push(after < other - GAP_PTS ? { tone: 'warn', text: t('subcache.f.mainDrop', args) } : { tone: 'good', text: t('subcache.f.mainOk', args) })
  }
  if (subHit !== null && mainHit !== null) {
    const r = reuse(data.subagents)
    const both = { sub: fmtPct(subHit, 1), main: fmtPct(mainHit, 1) }
    if (Math.abs(subHit - mainHit) <= GAP_PTS) {
      out.push({ tone: 'good', text: t('subcache.f.subClose', both) })
    } else if (subHit > mainHit) {
      out.push({ tone: 'good', text: t('subcache.f.subHigher', both) })
    } else if (perRun !== null) {
      const args = { pts: fmtDec(mainHit - subHit, 1), req: fmtDec(perRun, 1), reuse: r === null ? '' : fmtDec(r, 1) }
      out.push({ tone: 'warn', text: t(r === null ? 'subcache.f.subLowerNoReuse' : 'subcache.f.subLower', args) })
    } else {
      out.push({ tone: 'warn', text: t('subcache.f.subLowerPlain', { pts: fmtDec(mainHit - subHit, 1), ...both }) })
    }
  }
  // an unpriced main conversation would make the subagents' share look like all of it
  if (writeShare !== null && priced(data.subagents) && (data.main.events === 0 || priced(data.main))) {
    out.push({ tone: 'info', text: t('subcache.f.writeShare', { pct: fmtPct(writeShare, 1), usd: fmtMoney(data.subagents.cost.cache_write) }) })
  }
  const subTtl = oneHour(data.subagents.tokens)
  const mainTtl = oneHour(data.main.tokens)
  if (subTtl !== null && mainTtl !== null && subTtl < 50 && mainTtl >= 50) out.push({ tone: 'info', text: t('subcache.f.ttl') })
  const warm = shareHit(data.first)
  if (warm !== null && data.first.requests > 0) out.push({ tone: 'info', text: t('subcache.f.warm', { pct: fmtPct(warm, 1) }) })
  return out
}
