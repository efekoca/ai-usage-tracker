import { afterEach, describe, expect, it } from 'vitest'
import { formatError, stripUrlsAndPaths } from './errorFormat'
import { i18n } from './i18n.svelte'

afterEach(() => {
  i18n.lang = 'en'
})

describe('formatError', () => {
  it('turns raw reqwest send-request URL errors into calm localized summaries with collapsible detail', () => {
    const raw = 'error sending request for url (https://github.com/efekoca/ai-usage-tracker/releases/latest/download/latest.json)'
    const en = formatError(raw)
    expect(en.summary).toBe('No connection to the server. Check your internet connection and try again.')
    expect(en.summary).not.toContain('https://')
    expect(en.detail).toBe(raw)

    i18n.lang = 'tr'
    const tr = formatError(raw)
    expect(tr.summary).toBe('Sunucuya bağlanılamadı. İnternet bağlantınızı kontrol edip tekrar deneyin.')
    expect(tr.summary).not.toContain('https://')
    expect(tr.detail).toBe(raw)
  })

  it('classifies HTTP 4xx, 429, and 5xx errors without leaking URLs', () => {
    const notFound = 'HTTP status client error (404 Not Found) for url (https://raw.githubusercontent.com/efekoca/ai-usage-tracker/main/config/pricing.json)'
    expect(formatError(notFound)).toEqual({
      summary: 'The server returned HTTP 404.',
      detail: notFound,
    })

    const serverErr = 'HTTP status server error (503 Service Unavailable) for url (https://github.com/efekoca/ai-usage-tracker/releases/latest/download/latest.json)'
    expect(formatError(serverErr)).toEqual({
      summary: 'The server returned an error (HTTP 503). Try again later.',
      detail: serverErr,
    })

    const rateLimited = 'HTTP status client error (429 Too Many Requests) for url (https://api.github.com/repos/x/y)'
    expect(formatError(rateLimited)).toEqual({
      summary: 'Too many requests (HTTP 429). Try again later.',
      detail: rateLimited,
    })

    i18n.lang = 'tr'
    expect(formatError(notFound).summary).toBe('Sunucu HTTP 404 yanıtı verdi.')
    expect(formatError(serverErr).summary).toBe('Sunucu bir hata döndürdü (HTTP 503). Daha sonra tekrar deneyin.')
    expect(formatError(rateLimited).summary).toBe('Çok fazla istek gönderildi (HTTP 429). Daha sonra tekrar deneyin.')
  })

  it('distinguishes timeout, TLS, and DNS failures inside reqwest errors', () => {
    const timeout = 'error sending request for url (https://raw.githubusercontent.com/a/b/main/config/pricing.json): operation timed out'
    expect(formatError(timeout)).toEqual({
      summary: 'The request timed out. Check your internet connection and try again.',
      detail: timeout,
    })

    const tls = 'error sending request for url (https://github.com/a/b/releases/latest/download/latest.json): invalid peer certificate: UnknownIssuer'
    expect(formatError(tls)).toEqual({
      summary: 'Secure connection failed. Check your system clock, proxy, or network settings.',
      detail: tls,
    })

    const dns = 'error sending request for url (https://github.com/a/b/releases/latest/download/latest.json): client error (Connect): dns error: failed to lookup address information: nodename nor servname provided'
    expect(formatError(dns)).toEqual({
      summary: 'Server address could not be resolved. Check your internet connection or DNS settings.',
      detail: dns,
    })
  })

  it('formats tauri_plugin_updater release JSON and signature errors cleanly in EN and TR', () => {
    const releaseJson = 'Could not fetch a valid release JSON from the remote'
    expect(formatError(releaseJson)).toEqual({
      summary: 'Release information could not be read from the server. Check your connection and try again.',
      detail: releaseJson,
    })

    const sig = 'Signature verification failed for update archive'
    expect(formatError(sig)).toEqual({
      summary: 'The update signature could not be verified. Nothing was installed.',
      detail: sig,
    })

    i18n.lang = 'tr'
    expect(formatError(releaseJson).summary).toBe('Sunucudan sürüm bilgisi alınamadı. Bağlantınızı kontrol edip tekrar deneyin.')
    expect(formatError(sig).summary).toBe('Güncellemenin imzası doğrulanamadı. Hiçbir şey kurulmadı.')
  })

  it('translates known app codes without redundant details, and preserves details when a coded error carries noisy output', () => {
    expect(formatError('update_install_manual')).toEqual({
      summary: 'The update could not be installed automatically. Download the new version from the releases page and install it.',
      detail: null,
    })
    expect(formatError('export_target_is_archive')).toEqual({
      summary: "This file is the app's own database. Choose another file name.",
      detail: null,
    })
    expect(formatError('settings_unparseable:expected value at line 1 column 1')).toEqual({
      summary: 'settings.json is not valid JSON (expected value at line 1 column 1). The file was not changed.',
      detail: null,
    })

    const noisyInstall = 'install_failed:npm ERR! see https://registry.npmjs.org/@anthropic-ai/claude-code\nline 2 stack'
    const formatted = formatError(noisyInstall)
    expect(formatted.summary).not.toContain('https://')
    expect(formatted.summary).not.toContain('\n')
    expect(formatted.detail).toBe(noisyInstall)
  })

  it('classifies filesystem errors and compacts long paths or arbitrary URLs', () => {
    const perm = 'failed to write /Users/alice/Library/Application Support/com.efekoca.ai-usage-tracker/pricing.json: Permission denied (os error 13)'
    expect(formatError(perm)).toEqual({
      summary: 'Permission was denied while accessing the file.',
      detail: perm,
    })

    const unixPath = 'cannot lock /Users/alice/Library/Application Support/com.efekoca.ai-usage-tracker/usage.db: database is locked'
    const unixFormatted = formatError(unixPath)
    expect(unixFormatted.summary).toBe('cannot lock …/usage.db: database is locked')
    expect(unixFormatted.detail).toBe(unixPath)

    const winPath = 'cannot open C:\\Users\\alice\\AppData\\Roaming\\com.efekoca.ai-usage-tracker\\usage.db: sharing violation'
    const winFormatted = formatError(winPath)
    expect(winFormatted.summary).toBe('cannot open …\\usage.db: sharing violation')
    expect(winFormatted.detail).toBe(winPath)

    const withUrl = 'unexpected reply from endpoint (https://internal.example.test/api/v1/export?token=secret)'
    const urlFormatted = formatError(withUrl)
    expect(urlFormatted.summary).toBe('unexpected reply from endpoint')
    expect(urlFormatted.detail).toBe(withUrl)

    // Short clean errors stay untouched with no redundant Details toggle
    expect(formatError('database is locked')).toEqual({
      summary: 'database is locked',
      detail: null,
    })
  })

  it('falls back to a generic message if stripping leaves nothing behind', () => {
    const onlyUrl = 'https://example.com/very/long/path'
    expect(formatError(onlyUrl)).toEqual({
      summary: 'An unexpected error occurred.',
      detail: onlyUrl,
    })
    expect(stripUrlsAndPaths('for url (https://example.com/a)')).toBe('')
  })
})
