import { describe, expect, it } from 'vitest'
import { carriedProblem, releaseFile, trustedComment } from './release-common.mjs'

const base = 'https://github.com/efekoca/ai-usage-tracker/releases/download/v1.7.4'
const mac = 'trusted comment: timestamp:1795723544\tfile:AI Usage Tracker.app.tar.gz\tversion:1.7.4'
const win = 'trusted comment: timestamp:1795723544\tfile:AI-Usage-Tracker_1.7.4_x64-setup.exe\tversion:1.7.4'

describe('carriedProblem', () => {
  it('keeps the Mac archive Tauri signed before it was renamed, once its bytes are at hand', () => {
    const bytes = { bytes: true }
    expect(carriedProblem('darwin-aarch64', `${base}/AI-Usage-Tracker_1.7.4_universal.app.tar.gz`, mac, base, '1.7.4', bytes)).toBeNull()
    expect(carriedProblem('darwin-aarch64', `${base}/AI-Usage-Tracker_1.7.4_universal.app.tar.gz`, mac, base, '1.7.4')).toMatch(/only its bytes/)
    // the name alone cannot tell the universal archive from a single-architecture one
    expect(carriedProblem('darwin-x86_64', `${base}/AI-Usage-Tracker_1.7.4_x64.app.tar.gz`, mac, base, '1.7.4')).toMatch(/only its bytes/)
  })

  it('keeps a Windows or Linux package Tauri signed under its own name only with its bytes and of this version', () => {
    const tauriName = (f) => `trusted comment: timestamp:1\tfile:${f}\tversion:1.7.4`
    const bytes = { bytes: true }
    expect(carriedProblem('windows-x86_64', `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe`, tauriName('AI Usage Tracker_1.7.4_x64-setup.exe'), base, '1.7.4', bytes)).toBeNull()
    expect(carriedProblem('linux-x86_64-deb', `${base}/AI-Usage-Tracker_1.7.4_x86_64.deb`, tauriName('ai-usage-tracker_1.7.4_amd64.deb'), base, '1.7.4', bytes)).toBeNull()
    expect(carriedProblem('windows-x86_64', `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe`, tauriName('AI Usage Tracker_1.7.4_x64-setup.exe'), base, '1.7.4')).toMatch(/only its bytes/)
    expect(carriedProblem('linux-x86_64-rpm', `${base}/AI-Usage-Tracker_1.7.4_x86_64.rpm`, tauriName('ai-usage-tracker-1.7.3-1.x86_64.rpm'), base, '1.7.4', bytes), 'an older package').toMatch(/made for/)
  })

  it('refuses an address written in any but its plain form', () => {
    const mine = 'trusted comment: timestamp:1\tfile:AI-Usage-Tracker_1.7.4_x64-setup.exe\tversion:1.7.4'
    for (const url of [`${base}/..%2F..%2Fevil%2FAI-Usage-Tracker_1.7.4_x64-setup.exe`, `${base}\\AI-Usage-Tracker_1.7.4_x64-setup.exe`, `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe `, `${base}/x/../AI-Usage-Tracker_1.7.4_x64-setup.exe`]) {
      expect(carriedProblem('windows-x86_64', url, mine, base, '1.7.4', { bytes: true }), url).toMatch(/points to/)
      expect(releaseFile(url), url).toBe('')
    }
  })

  it('refuses a signature moved to another file', () => {
    expect(carriedProblem('darwin-aarch64', `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe`, mac, base, '1.7.4')).toMatch(/not a darwin-aarch64 package/)
    expect(carriedProblem('windows-x86_64', `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe`, mac, base, '1.7.4')).toMatch(/made for AI Usage Tracker\.app\.tar\.gz/)
    expect(carriedProblem('linux-x86_64-deb', `${base}/AI-Usage-Tracker_1.7.4_x86_64.deb`, win, base, '1.7.4')).toMatch(/made for/)
  })

  it('refuses addresses that only start like the release location', () => {
    for (const url of [`${base}/sub/AI-Usage-Tracker_1.7.4_x64-setup.exe`, `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe?x=1`, `${base}x/AI-Usage-Tracker_1.7.4_x64-setup.exe`, 'not a url']) {
      expect(carriedProblem('windows-x86_64', url, win, base, '1.7.4')).toMatch(/points to/)
    }
  })

  it('refuses a signature for another version', () => {
    expect(carriedProblem('windows-x86_64', `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe`, win.replace('version:1.7.4', 'version:1.7.3'), base, '1.7.4')).toMatch(/not bound/)
  })

  it('refuses an old release file signed under its versioned name', () => {
    const old = 'trusted comment: timestamp:1\tfile:AI-Usage-Tracker_1.7.3_x64-setup.exe\tversion:1.7.4'
    expect(carriedProblem('windows-x86_64', `${base}/AI-Usage-Tracker_1.7.4_x64-setup.exe`, old, base, '1.7.4')).toMatch(/made for/)
  })

  it('reads only the signed comment line, not an unsigned line that starts like one', () => {
    const sig = (first) => Buffer.from([first, 'RWQ', 'trusted comment: timestamp:1\tfile:x\tversion:1.7.3', 'g'].join('\n')).toString('base64')
    expect(trustedComment(sig('trusted comment: version:1.7.4'))).toBe('trusted comment: timestamp:1\tfile:x\tversion:1.7.3')
    expect(trustedComment(Buffer.from('untrusted comment: x\nRWQ\nnot a comment\n').toString('base64'))).toBe('')
  })
})
