// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { CaptureStatus, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  captureStatus: vi.fn(),
  setCapture: vi.fn(),
  installCli: vi.fn(),
  setReadInterval: vi.fn(),
  openUrl: vi.fn(),
  saveSettings: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: CapturePanel } = await import('./CapturePanel.svelte')

const status = (over: Partial<CaptureStatus> = {}): CaptureStatus =>
  ({
    claude_poll: false,
    codex_poll: false,
    antigravity_poll: false,
    statusline: false,
    otel: false,
    settings_file: '/Users/you/.claude/settings.json',
    claude_candidates_found: true,
    codex_candidates_found: true,
    antigravity_candidates_found: true,
    claude: { last_ok_ms: null, last_error: null, binary: null },
    codex: { last_ok_ms: null, last_error: null, binary: null },
    antigravity: { last_ok_ms: null, last_error: null, binary: null },
    statusline_last_ms: null,
    statusline_chained: false,
    otel_listening: false,
    otel_port: 4318,
    otel_events: 0,
    otel_last_ms: null,
    otel_error: null,
    ...over,
  }) as unknown as CaptureStatus

let done: (() => void)[] = []
beforeEach(() => {
  app.settings = {
    statusline_cost: false,
    capture: { claude_poll_minutes: 5, codex_poll_minutes: 5, antigravity_poll_minutes: 5 },
  } as unknown as Settings
})
afterEach(() => {
  done.forEach((d) => d())
  done = []
  vi.clearAllMocks()
})

const settle = async () => {
  for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}

async function render(st: CaptureStatus) {
  mocks.captureStatus.mockResolvedValue(st)
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(CapturePanel, { target })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('CapturePanel consent for file-editing methods', () => {
  it('asks with the five standard questions before enabling statusline or telemetry', async () => {
    const target = await render(status())
    const slSwitch = target.querySelector<HTMLButtonElement>('#sources-statusline button[role=switch]')!
    slSwitch.click()
    flushSync()
    expect(mocks.setCapture).not.toHaveBeenCalled()
    expect(target.querySelectorAll('#sources-statusline .ask dt')).toHaveLength(5)
    expect(target.querySelector('#sources-statusline .ask')?.textContent).toContain('/Users/you/.claude/settings.json')

    mocks.setCapture.mockResolvedValueOnce('statusline_on')
    mocks.captureStatus.mockResolvedValue(status({ statusline: true }))
    target.querySelector<HTMLButtonElement>('#sources-statusline .ask .primary')!.click()
    await settle()
    expect(mocks.setCapture).toHaveBeenCalledWith('statusline', true)
    expect(target.querySelector('#sources-statusline .ask')).toBeNull()

    const otelSwitch = target.querySelector<HTMLButtonElement>('#sources-otel button[role=switch]')!
    otelSwitch.click()
    flushSync()
    expect(target.querySelectorAll('#sources-otel .ask dt')).toHaveLength(5)
    target.querySelector<HTMLButtonElement>('#sources-otel .ask .actions .btn:not(.primary)')!.click()
    await settle()
    expect(target.querySelector('#sources-otel .ask')).toBeNull()
    expect(mocks.setCapture).toHaveBeenCalledTimes(1)
  })
})

describe('CapturePanel error presentation', () => {
  it('shows a short badge, clean callout and verify link without contradictory sign-in steps for ineligible Antigravity accounts', async () => {
    const verify = 'https://accounts.google.com/v3/signin/continue?plt=tok123&authuser'
    const target = await render(
      status({
        antigravity_poll: true,
        antigravity: { last_ok_ms: null, last_error: `agy_not_eligible:${verify}`, binary: '/Users/you/.local/bin/agy' },
      }),
    )
    const row = target.querySelector('#sources-antigravity')!
    expect(row.querySelector('.title-line .badge.warn')?.textContent).toBe('Account not eligible')
    expect(row.querySelector('.err-box .err-text')?.textContent).toContain('not eligible for Antigravity')
    expect(row.querySelector('.err-box .err-text')?.textContent).not.toContain('https://')
    expect(row.querySelector('.steps')).toBeNull()

    const verifyBtn = row.querySelector<HTMLButtonElement>('.err-box .err-actions .btn')!
    expect(verifyBtn.textContent).toContain('Verify account')
    verifyBtn.click()
    expect(mocks.openUrl).toHaveBeenCalledWith(verify)
  })

  it('keeps multi-line raw CLI errors compact with an expandable details block', async () => {
    const raw = 'codex reported Upstream RPC failed with status 503\nLine 2 stack detail\nLine 3 more technical context'
    const target = await render(
      status({
        codex_poll: true,
        codex: { last_ok_ms: null, last_error: raw, binary: '/usr/local/bin/codex' },
      }),
    )
    const row = target.querySelector('#sources-codex')!
    expect(row.querySelector('.title-line .badge.warn')?.textContent).toBe('Read failed')
    expect(row.querySelector('.err-box .err-text')?.textContent).not.toContain('codex reported')
    expect(row.querySelector('.err-detail')).toBeNull()

    const detailsBtn = row.querySelector<HTMLButtonElement>('.err-box .err-actions .btn')!
    detailsBtn.click()
    flushSync()
    expect(row.querySelector('.err-detail')?.textContent).toBe(raw)
  })
})
