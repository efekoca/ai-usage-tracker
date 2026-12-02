// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { CaptureStatus, Settings } from '../lib/api'
import { i18n } from '../lib/i18n.svelte'

const mocks = vi.hoisted(() => ({ captureStatus: vi.fn(), detectSources: vi.fn() }))

vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: LimitNotices } = await import('./LimitNotices.svelte')

const reader = { binary: null, last_error: null }
const status = { claude_poll: false, codex_poll: false, antigravity_poll: true, antigravity_candidates_found: false, claude: reader, codex: reader, antigravity: reader } as unknown as CaptureStatus
const agy = (files: number) => [{ id: 'antigravity', found: files > 0, file_count: files }]

const settle = async () => {
  for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}

let now = 1_000_000
beforeEach(() => {
  i18n.lang = 'en'
  vi.spyOn(Date, 'now').mockImplementation(() => now)
  app.settings = { enabled_sources: ['antigravity'] } as unknown as Settings
  app.limits = []
  app.report = null
  mocks.captureStatus.mockResolvedValue(status)
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.clearAllMocks()
})

describe('LimitNotices', () => {
  it('looks for Antigravity data again after new data, not only once a run', async () => {
    mocks.detectSources.mockResolvedValue(agy(0))
    const c = mount(LimitNotices, { target: document.body })
    await settle()
    expect(document.body.textContent).not.toContain('agy')
    expect(mocks.detectSources).toHaveBeenCalledTimes(1)

    mocks.detectSources.mockResolvedValue(agy(3))
    app.tick++
    await settle()
    expect(mocks.detectSources).toHaveBeenCalledTimes(1)

    now += 31_000
    app.tick++
    await settle()
    expect(mocks.detectSources).toHaveBeenCalledTimes(2)
    expect(document.body.querySelector('.banner')).not.toBeNull()
    unmount(c)
  })
})
