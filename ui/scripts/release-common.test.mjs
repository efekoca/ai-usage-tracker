import { gzipSync } from 'node:zlib'
import { describe, expect, it } from 'vitest'
import { archProblem, carriedProblem, machoArchs, releaseFile, trustedComment } from './release-common.mjs'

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

  it('refuses a signature Tauri made for a package of another architecture', () => {
    const tauriName = (f) => `trusted comment: timestamp:1\tfile:${f}\tversion:1.7.4`
    const bytes = { bytes: true }
    expect(carriedProblem('linux-aarch64-deb', `${base}/AI-Usage-Tracker_1.7.4_aarch64.deb`, tauriName('ai-usage-tracker_1.7.4_amd64.deb'), base, '1.7.4', bytes)).toMatch(/x86_64 package/)
    expect(carriedProblem('linux-aarch64-rpm', `${base}/AI-Usage-Tracker_1.7.4_aarch64.rpm`, tauriName('ai-usage-tracker-1.7.4-1.x86_64.rpm'), base, '1.7.4', bytes)).toMatch(/x86_64 package/)
    expect(carriedProblem('linux-aarch64-rpm', `${base}/AI-Usage-Tracker_1.7.4_aarch64.rpm`, tauriName('ai-usage-tracker-1.7.4-1.aarch64.rpm'), base, '1.7.4', bytes)).toBeNull()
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

const tarGz = (files) => {
  const parts = []
  for (const [name, body] of files) {
    const h = Buffer.alloc(512)
    h.write(name, 0)
    h.write(`${body.length.toString(8).padStart(11, '0')}\0`, 124)
    h.write('0', 156)
    h.write('ustar\u000000', 257)
    parts.push(h, body, Buffer.alloc((512 - (body.length % 512)) % 512))
  }
  return gzipSync(Buffer.concat([...parts, Buffer.alloc(1024)]))
}
const [ARM, INTEL] = [0x0100000c, 0x01000007]
const thin = (cpu) => {
  const b = Buffer.alloc(32)
  b.writeUInt32LE(0xfeedfacf, 0)
  b.writeUInt32LE(cpu, 4)
  return b
}
const fat = (...cpus) => {
  const b = Buffer.alloc(8 + 20 * cpus.length)
  b.writeUInt32BE(0xcafebabe, 0)
  b.writeUInt32BE(cpus.length, 4)
  cpus.forEach((c, i) => b.writeUInt32BE(c, 8 + 20 * i))
  return b
}
const app = (program) => tarGz([['AI Usage Tracker.app/Contents/Info.plist', Buffer.from('<plist/>')], ['AI Usage Tracker.app/Contents/MacOS/ai-usage-tracker', program]])
const both = ['darwin-aarch64', 'darwin-x86_64']

describe('archProblem', () => {
  it('reads which Macs a program runs on', () => {
    expect(machoArchs(fat(INTEL, ARM))).toEqual(['x86_64', 'arm64'])
    expect(machoArchs(thin(ARM))).toEqual(['arm64'])
    expect(machoArchs(Buffer.from('#!/bin/sh\n'))).toBeNull()
  })

  it('lets a Mac archive serve only the Macs its program runs on', () => {
    expect(archProblem('AI-Usage-Tracker_1.7.4_universal.app.tar.gz', app(fat(INTEL, ARM)), both)).toBeNull()
    expect(archProblem('AI-Usage-Tracker_1.7.4_universal.app.tar.gz', app(thin(ARM)), both)).toMatch(/built for arm64, not x86_64/)
    expect(archProblem('AI-Usage-Tracker_1.7.4_x64.app.tar.gz', app(thin(ARM)), ['darwin-x86_64'])).toMatch(/cannot serve darwin-x86_64/)
    expect(archProblem('AI-Usage-Tracker_1.7.4_aarch64.app.tar.gz', app(thin(ARM)), ['darwin-aarch64'])).toBeNull()
    expect(archProblem('AI-Usage-Tracker_1.7.4_universal.app.tar.gz', tarGz([['AI Usage Tracker.app/Contents/Info.plist', Buffer.from('<plist/>')]]), both)).toMatch(/no app program/)
    expect(archProblem('AI-Usage-Tracker_1.7.4_x64-setup.exe', Buffer.alloc(0), ['windows-x86_64']), 'not a Mac archive').toBeNull()
    expect(archProblem('AI-Usage-Tracker_1.7.4_universal.app.tar.gz', Buffer.from('plain bytes'), both)).toBe('is not a gzip-compressed archive')
  })
})
