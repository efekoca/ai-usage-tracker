import { afterEach, describe, expect, it } from 'vitest'
import { errorCode, formatCaptureError } from './captureError'
import { i18n } from './i18n.svelte'

afterEach(() => {
  i18n.lang = 'en'
})

describe('formatCaptureError', () => {
  it('turns coded Antigravity eligibility errors into a calm message and Google verify link', () => {
    const verify = 'https://accounts.google.com/v3/signin/continue?plt=AKgnsbu123&authuser'
    const en = formatCaptureError(`agy_not_eligible:${verify}`)
    expect(en.badge).toBe('Account not eligible')
    expect(en.summary).toContain('not eligible for Antigravity')
    expect(en.summary).not.toContain('http')
    expect(en.link).toBe(verify)
    expect(en.linkLabel).toBe('Verify account')
    expect(en.detail).toBeNull()

    i18n.lang = 'tr'
    const tr = formatCaptureError(`agy_not_eligible:${verify}`)
    expect(tr.badge).toBe('Hesap uygun değil')
    expect(tr.summary).toContain('uygun değil')
    expect(tr.linkLabel).toBe('Hesabı doğrula')
    expect(errorCode(`agy_not_eligible:${verify}`)).toBe('agy_not_eligible')
  })

  it('also recognizes raw legacy eligibility output with a long Google sign-in URL', () => {
    const verify = 'https://accounts.google.com/v3/signin/continue?plt=AKgnsbuToken&continue=https://developers.google.com/gemini-code-assist/auth/auth_success_gemini&authuser'
    const raw = `agy reported Eligibility check failed: Your current account is not eligible for Antigravity. Verify your account to continue.\n\nAlternatively, try signing in with another personal Google account.\n\nPlease verify your account in your browser to continue:\n${verify}`
    const view = formatCaptureError(raw)
    expect(view.badge).toBe('Account not eligible')
    expect(view.summary).not.toContain('agy reported')
    expect(view.summary).not.toContain('https://')
    expect(view.link).toBe(verify)
    expect(view.linkLabel).toBe('Verify account')
    expect(errorCode(raw)).toBe('agy_not_eligible')
  })

  it('localizes common CLI timeout, crash and launch errors', () => {
    const timeout = formatCaptureError('agy did not answer in time')
    expect(timeout.badge).toBe('Timed out')
    expect(timeout.summary).toContain('agy did not answer in time')
    expect(timeout.detail).toBeNull()

    const start = formatCaptureError('cannot start codex: permission denied')
    expect(start.badge).toBe('Read failed')
    expect(start.summary).toBe('Could not start codex.')
    expect(start.detail).toBe('permission denied')

    i18n.lang = 'tr'
    const stopped = formatCaptureError('claude stopped before answering')
    expect(stopped.badge).toBe('Okunamadı')
    expect(stopped.summary).toBe('claude yanıt vermeden kapandı.')
  })

  it('strips noisy CLI prefixes and long URLs from arbitrary errors while keeping details collapsible', () => {
    const trusted = formatCaptureError('agy reported Service temporarily unavailable. Check status in your browser: https://antigravity.google/status')
    expect(trusted.badge).toBe('Read failed')
    expect(trusted.summary).toBe('Service temporarily unavailable.')
    expect(trusted.link).toBe('https://antigravity.google/status')
    expect(trusted.linkLabel).toBe('Open link')
    expect(trusted.detail).toContain('Service temporarily unavailable')

    const untrusted = formatCaptureError('codex reported Request rejected\nSee https://evil.example/phish for details')
    expect(untrusted.link).toBeNull()
    expect(untrusted.summary).not.toContain('https://')
    expect(untrusted.detail).toContain('evil.example')
  })

  it('does not misclassify transient network errors prefixed with Eligibility check failed', () => {
    const dns = 'agy reported Eligibility check failed: Post "https://daily-cloudcode-pa.googleapis.com/v1internal:loadCodeAssist": dial tcp: lookup daily-cloudcode-pa.googleapis.com: no such host'
    expect(errorCode(dns)).not.toBe('agy_not_eligible')
    const view = formatCaptureError(dns)
    expect(view.badge).toBe('Read failed')
    expect(view.summary).not.toContain('not eligible for Antigravity')
    expect(view.link).toBeNull()
    expect(view.detail).toBe(dns)
  })
})
