// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Settings } from '../../lib/api'

const mocks = vi.hoisted(() => ({
  pricing: vi.fn(),
  savePricing: vi.fn(),
  resetPricing: vi.fn(),
  checkPrices: vi.fn(),
  models: vi.fn(),
  catalogPrices: vi.fn(),
  saveSettings: vi.fn(),
  openUrl: vi.fn(),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({ ask: vi.fn() }))
vi.mock('../../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../../lib/store.svelte')
const { formatError } = await import('../../lib/errorFormat')
const { default: PricingSection } = await import('./PricingSection.svelte')

const listed = { id: 'claude-x', provider: 'anthropic', aliases: [], input: 3, output: 15, cache_read: 0.3, cache_write_5m: 3.75, cache_write_1h: 6, verified_at: null, notes: null }

let done: (() => void)[] = []

beforeEach(() => {
  app.settings = { price_updates: true, dismissed_unpriced: [], language: 'en' } as unknown as Settings
  mocks.models.mockResolvedValue([])
  mocks.catalogPrices.mockResolvedValue([])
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

async function render() {
  const target = document.body.appendChild(document.createElement('div'))
  const guard = async (fn: () => Promise<void>) => {
    try {
      await fn()
      return ''
    } catch (e) {
      return `Something went wrong: ${formatError(e).summary}`
    }
  }
  const c = mount(PricingSection, { target, props: { guard } })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('PricingSection error formatting', () => {
  it('formats load errors with collapsible technical details', async () => {
    const rawLoad = 'cannot open /Users/alice/Library/Application Support/com.efekoca.ai-usage-tracker/pricing.json: Permission denied (os error 13)'
    mocks.pricing.mockRejectedValueOnce(rawLoad)
    const t = await render()
    const banner = t.querySelector('.banner.failed.error')!
    expect(banner.textContent).toContain('Permission was denied while accessing the file.')
    expect(banner.textContent).not.toContain('/Users/alice/')
    expect(banner.querySelector('.err-detail')).toBeNull()
    banner.querySelector<HTMLButtonElement>('.err-toggle')!.click()
    flushSync()
    expect(banner.querySelector('.err-detail')?.textContent).toBe(rawLoad)
  })

  it('formats price-list sync and save errors without raw URLs and toggles technical details', async () => {
    const rawSync = 'HTTP status server error (503 Service Unavailable) for url (https://raw.githubusercontent.com/efekoca/ai-usage-tracker/main/config/pricing.json)'
    mocks.pricing.mockResolvedValue({
      file: { updated_at: '2026-11-01', models: [listed], sources: {}, user_aliases: {} },
      origin: 'bundled',
      base: [listed],
      status: { last_check_ms: Date.now() - 5000, last_error: rawSync },
      can_update: true,
    })
    const t = await render()
    const sync = t.querySelector('#settings-pricing .sync')!
    expect(sync.textContent).toContain('The server returned an error (HTTP 503)')
    expect(sync.textContent).not.toContain('https://')
    expect(sync.querySelector('.err-detail')).toBeNull()
    sync.querySelector<HTMLButtonElement>('.err-toggle')!.click()
    flushSync()
    expect(sync.querySelector('.err-detail')?.textContent).toBe(rawSync)

    const rawSave = 'failed to write /Users/alice/Library/Application Support/ai-usage-tracker/pricing.json: Permission denied (os error 13)'
    mocks.savePricing.mockRejectedValueOnce(rawSave)
    const cell = t.querySelector<HTMLInputElement>('input[aria-label="claude-x: Input"]')!
    cell.value = '4'
    cell.dispatchEvent(new Event('change', { bubbles: true }))
    flushSync()
    ;[...t.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Save prices')!.click()
    await settle()

    const barNote = t.querySelector('#settings-pricing .bar-note.bad')!
    expect(barNote.textContent).toContain('Permission was denied while accessing the file.')
    expect(barNote.textContent).not.toContain('/Users/alice/')
    barNote.querySelector<HTMLButtonElement>('.err-toggle')!.click()
    flushSync()
    expect(barNote.querySelector('.err-detail')?.textContent).toBe(rawSave)
  })
})
