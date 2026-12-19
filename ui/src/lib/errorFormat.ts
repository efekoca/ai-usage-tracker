import { has, t } from './i18n.svelte'

export interface FormattedError {
  /** Calm, localized one-line summary without raw URLs or sprawling paths. */
  summary: string
  /** Original raw technical message when detail was stripped, translated, or truncated; null when summary already says everything. */
  detail: string | null
}

const SUMMARY_MAX = 160
const LONG_PATH_MIN = 36

/** Splits `code:detail` on the first colon so URLs in `detail` stay intact. */
export function splitErrorCode(raw: string): [string, string] {
  const at = raw.indexOf(':')
  return at < 0 ? [raw, ''] : [raw.slice(0, at), raw.slice(at + 1)]
}

/** Shortens long prose at a sentence or word boundary when possible. */
export function shortenText(text: string, max: number): string {
  if (text.length <= max) return text
  const slice = text.slice(0, max)
  const sent = Math.max(slice.lastIndexOf('. '), slice.lastIndexOf('! '), slice.lastIndexOf('? '))
  if (sent >= Math.floor(max * 0.45)) return slice.slice(0, sent + 1).trimEnd()
  const space = slice.lastIndexOf(' ')
  const cut = space >= Math.floor(max * 0.6) ? slice.slice(0, space) : slice
  return `${cut.replace(/[,:;-]+$/, '').trimEnd()}…`
}

const UNIX_SEG = '(?:Application Support|Program Files(?: \\(x86\\))?|[\\w.@+-]+)'
const UNIX_PATH_RE = new RegExp(`(^|[\\s"'(\\[])(\\/(?:${UNIX_SEG}\\/){2,}${UNIX_SEG}\\/?)`, 'g')
const WIN_SEG = '(?:Program Files(?: \\(x86\\))?|[\\w.@+-]+)'
const WIN_PATH_RE = new RegExp(`(^|[\\s"'(\\[])([A-Za-z]:\\\\(?:${WIN_SEG}\\\\){2,}${WIN_SEG}\\\\?)`, 'g')

/** Strips raw URLs and compacts long filesystem paths so errors stay readable on one line. */
export function stripUrlsAndPaths(text: string): string {
  const noUrls = text
    .replace(/\bfor\s+url\s*\(\s*https?:\/\/[^)\s]+\s*\)/gi, '')
    .replace(/\(\s*https?:\/\/[^)\s]+\s*\)/gi, '')
    .replace(/(["'])https?:\/\/[^"'\s]+\1/gi, '')
    .replace(/https?:\/\/\S+/gi, '')

  const compactUnix = noUrls.replace(UNIX_PATH_RE, (full, lead: string, path: string) => {
    if (path.length < LONG_PATH_MIN) return full
    const parts = path.split('/').filter(Boolean)
    const leaf = parts.at(-1)
    return leaf ? `${lead}…/${leaf}` : full
  })

  const compactWin = compactUnix.replace(WIN_PATH_RE, (full, lead: string, path: string) => {
    if (path.length < LONG_PATH_MIN) return full
    const parts = path.split('\\').filter(Boolean)
    const leaf = parts.at(-1)
    return leaf ? `${lead}…\\${leaf}` : full
  })

  return compactWin
    .replace(/\(\s*\)/g, '')
    .replace(/\s+/g, ' ')
    .replace(/\s+([,.:;])/g, '$1')
    .replace(/:\s*$/, '')
    .trim()
}

/** Recognizes common Rust, reqwest, updater, JSON, and OS error messages. */
export function classifyRawError(raw: string): string | null {
  const http =
    raw.match(/HTTP status (?:client|server) error \((\d{3})(?:\s+[^)]*)?\)/i) ??
    raw.match(/\bHTTP\s+(\d{3})\b/i)
  if (http) {
    const code = Number(http[1])
    if (code === 429) return t('err.rateLimited')
    if (code >= 500 && code < 600) return t('err.serverError', { code: http[1] })
    if (code >= 400 && code < 500) return t('err.httpStatus', { code: http[1] })
  }

  if (/\b(?:operation\s+timed\s+out|request\s+timed\s+out|timed\s+out|deadline\s+has\s+elapsed|etimedout)\b/i.test(raw)) {
    return t('err.timeout')
  }

  if (
    /\b(?:invalid\s+peer\s+certificate|unknown\s+issuer|self[- ]signed|cert(?:ificate)?\s+verify|verify\s+certificate|certificate\s+(?:error|expired|invalid|not\s+valid|rejected|unknown)|tls\s+handshake|ssl\s+handshake|handshake\s+failure|rustls|tls\s+error|ssl\s+error)\b/i.test(
      raw,
    )
  ) {
    return t('err.tls')
  }

  if (
    /\b(?:dns\s+error|failed\s+to\s+lookup\s+address|no\s+such\s+host|name\s+or\s+service\s+not\s+known|nodename\s+nor\s+servname|temporary\s+failure\s+in\s+name\s+resolution|could\s+not\s+resolve\s+host|enotfound)\b/i.test(
      raw,
    )
  ) {
    return t('err.dns')
  }

  if (
    /error\s+sending\s+request\s+for\s+url\b|\b(?:connection\s+refused|connection\s+reset|network\s+is\s+unreachable|no\s+route\s+to\s+host|tcp\s+connect\s+error|client\s+error\s*\(connect\)|broken\s+pipe|econnrefused|econnreset|enetunreach|proxy\s+connect)\b/i.test(
      raw,
    )
  ) {
    return t('err.network')
  }

  if (/could\s+not\s+fetch\s+a\s+valid\s+release\s+json\s+from\s+the\s+remote/i.test(raw)) {
    return t('err.releaseUnavailable')
  }

  if (/\b(?:invalid\s+signature|signature\s+verification|failed\s+to\s+verify\s+signature|minisign)\b/i.test(raw)) {
    return t('err.invalidSignature')
  }

  if (
    /^price\s+list\s+too\s+large$/i.test(raw) ||
    /\b(?:expected\s+value\s+at\s+line|eof\s+while\s+parsing|trailing\s+characters\s+at\s+line|invalid\s+utf-?8|unsupported\s+pricing\s+schema)\b/i.test(raw)
  ) {
    return t('err.invalidResponse')
  }

  if (/\b(?:permission\s+denied|access\s+is\s+denied|eacces|eperm)\b/i.test(raw)) {
    return t('err.permissionDenied')
  }

  if (/\b(?:no\s+space\s+left\s+on\s+device|disk\s+full|enospc)\b/i.test(raw)) {
    return t('err.diskFull')
  }

  if (/\bread-only\s+file\s+system\b/i.test(raw)) {
    return t('err.readOnlyFs')
  }

  return null
}

/** Turns raw network, updater, pricing, filesystem, or IPC errors into a calm localized summary with optional technical details. */
export function formatError(rawInput: unknown): FormattedError {
  const raw = String(rawInput ?? '').trim()
  if (!raw) return { summary: t('err.generic'), detail: null }

  if (raw === 'update_install_manual') return { summary: t('settings.updates.manual'), detail: null }
  if (raw === 'updates_not_configured') return { summary: t('settings.updates.notConfigured'), detail: null }
  if (raw === 'no_update') return { summary: t('err.noUpdate'), detail: null }
  if (raw === 'no price list location') return { summary: t('err.noPriceSource'), detail: null }
  if (has(`settings.data.err.${raw}`)) return { summary: t(`settings.data.err.${raw}`), detail: null }

  const [code, rest] = splitErrorCode(raw)
  if (has(`cap.msg.${code}`)) {
    const cleanRest = stripUrlsAndPaths(rest)
    const needsClip = rest.length > 120 || rest.includes('\n') || cleanRest !== rest.trim()
    if (needsClip) {
      const shortRest = shortenText(cleanRest || t('err.generic'), 100)
      return { summary: t(`cap.msg.${code}`, { detail: shortRest }), detail: raw }
    }
    return { summary: t(`cap.msg.${code}`, { detail: rest }), detail: null }
  }

  const classified = classifyRawError(raw)
  if (classified) return { summary: classified, detail: raw }

  const cleaned = stripUrlsAndPaths(raw)
  const summary = cleaned ? shortenText(cleaned, SUMMARY_MAX) : t('err.generic')
  const clipped = summary !== raw
  return { summary, detail: clipped ? raw : null }
}
