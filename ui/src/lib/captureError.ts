import { has, t } from './i18n.svelte'
import { classifyRawError, shortenText, splitErrorCode, stripUrlsAndPaths } from './errorFormat'

export { splitErrorCode }

export interface CaptureErrorView {
  /** Short 1-3 word status badge for the row header. */
  badge: string
  /** Clean explanation shown in the callout below the row header. */
  summary: string
  /** Raw technical message shown only when expanded, when the summary hid detail. */
  detail: string | null
  /** Trusted https:// action link extracted from the error, if any. */
  link: string | null
  /** Button label for `link`. */
  linkLabel: string | null
}

const SIGN_IN_CODES = new Set(['claude_no_plan_limits', 'codex_not_signed_in', 'agy_not_signed_in'])
const NO_LIMITS_CODES = new Set(['codex_no_plan_limits', 'claude_own_key', 'agy_no_usage', 'claude_limits_unreadable'])
const TRUSTED_HOSTS = new Set([
  'accounts.google.com',
  'antigravity.google',
  'developers.google.com',
  'claude.ai',
  'console.anthropic.com',
  'chatgpt.com',
  'auth.openai.com',
  'platform.openai.com',
])
const SUMMARY_MAX = 160

/** True only for real account eligibility/verification failures, not transient network errors. */
function isEligibilityText(raw: string): boolean {
  const low = raw.toLowerCase()
  return (
    low.includes('not eligible for antigravity') ||
    low.includes('verify your account') ||
    (low.includes('eligibility check failed') && firstTrustedUrl(raw, new Set(['accounts.google.com'])) !== null)
  )
}

/** Recognizes both coded and legacy raw eligibility errors. */
export function errorCode(raw: string): string {
  const [code] = splitErrorCode(raw.trim())
  if (has(`cap.msg.${code}`)) return code
  if (isEligibilityText(raw)) return 'agy_not_eligible'
  return code
}

function trustedUrl(candidate: string, allowedHosts: ReadonlySet<string> = TRUSTED_HOSTS): string | null {
  try {
    const u = new URL(candidate.trim())
    return u.protocol === 'https:' && allowedHosts.has(u.hostname.toLowerCase()) ? u.toString() : null
  } catch {
    return null
  }
}

function extractUrls(text: string): string[] {
  return [...text.matchAll(/https?:\/\/[^\s<>"']+/gi)].map((m) => m[0].replace(/[.,);\]>]+$/, ''))
}

function firstTrustedUrl(text: string, allowedHosts: ReadonlySet<string> = TRUSTED_HOSTS): string | null {
  for (const url of extractUrls(text)) {
    const ok = trustedUrl(url, allowedHosts)
    if (ok) return ok
  }
  return null
}

/** Turns a known code or noisy multi-line CLI error into a calm badge + readable summary. */
export function formatCaptureError(rawInput: string): CaptureErrorView {
  const raw = rawInput.trim()
  const [code, rest] = splitErrorCode(raw)

  if (code === 'agy_not_eligible') {
    const link = trustedUrl(rest, new Set(['accounts.google.com']))
    return {
      badge: t('cap.err.notEligible'),
      summary: t('cap.msg.agy_not_eligible'),
      detail: null,
      link,
      linkLabel: link ? t('cap.err.verifyAccount') : null,
    }
  }

  if (has(`cap.msg.${code}`)) {
    const badge = SIGN_IN_CODES.has(code) ? t('cap.err.signIn') : NO_LIMITS_CODES.has(code) ? t('cap.err.noLimits') : t('cap.err.failed')
    const cleanRest = stripUrlsAndPaths(rest)
    const needsClip = rest.length > 120 || rest.includes('\n') || cleanRest !== rest.trim()
    return {
      badge,
      summary: t(`cap.msg.${code}`, { detail: needsClip ? shortenText(cleanRest || t('err.generic'), 100) : rest }),
      detail: needsClip ? raw : null,
      link: null,
      linkLabel: null,
    }
  }

  if (isEligibilityText(raw)) {
    const link = firstTrustedUrl(raw, new Set(['accounts.google.com']))
    return {
      badge: t('cap.err.notEligible'),
      summary: t('cap.msg.agy_not_eligible'),
      detail: null,
      link,
      linkLabel: link ? t('cap.err.verifyAccount') : null,
    }
  }

  let m: RegExpMatchArray | null
  if ((m = raw.match(/^(agy|codex|claude) did not answer in time$/i))) {
    return { badge: t('cap.err.timeout'), summary: t('cap.msg.cli_timeout', { cli: m[1].toLowerCase() }), detail: null, link: null, linkLabel: null }
  }
  if ((m = raw.match(/^(agy|codex|claude) (?:stopped before answering|closed its input(?::\s*(.*))?)$/i))) {
    const reason = m[2]?.trim() || null
    return { badge: t('cap.err.failed'), summary: t('cap.msg.cli_stopped', { cli: m[1].toLowerCase() }), detail: reason, link: null, linkLabel: null }
  }
  if ((m = raw.match(/^cannot start (agy|codex|claude)(?::\s*(.*))?$/i))) {
    const reason = m[2]?.trim() || null
    return { badge: t('cap.err.failed'), summary: t('cap.msg.cli_start_failed', { cli: m[1].toLowerCase() }), detail: reason, link: null, linkLabel: null }
  }

  const link = firstTrustedUrl(raw)
  const classified = classifyRawError(raw)
  if (classified) {
    return {
      badge: t('cap.err.failed'),
      summary: classified,
      detail: raw,
      link,
      linkLabel: link ? t('cap.err.openLink') : null,
    }
  }

  const hadUrl = /https?:\/\//i.test(raw)
  const stripped = raw.replace(/^(?:agy|codex|claude)\s+reported\s+/i, '').trim()
  // Drop raw URLs and any trailing "open in your browser to continue:" lead-in before them.
  const withoutUrls = stripUrlsAndPaths(
    stripped.replace(/(?:please\s+)?[^.\n]*?\b(?:browser|link|url)\b[^.\n]*?:\s*https?:\/\/\S+/gi, ''),
  )
  const summary = withoutUrls ? shortenText(withoutUrls, SUMMARY_MAX) : t('cap.err.readFailed')
  const clipped = summary !== raw && (hadUrl || raw.includes('\n') || summary.endsWith('…') || stripped !== raw || summary !== withoutUrls || withoutUrls !== stripped)

  return {
    badge: t('cap.err.failed'),
    summary,
    detail: clipped ? raw : null,
    link,
    linkLabel: link ? t('cap.err.openLink') : null,
  }
}
