// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Settings, SourceInfo } from '../lib/api'

const mocks = vi.hoisted(() => ({
  detectSources: vi.fn(),
  saveSettings: vi.fn(),
  openDataFolder: vi.fn(),
}))
vi.mock('../lib/api', () => ({
  api: mocks,
  on: () => Promise.resolve(() => {}),
  PROVIDERS: ['anthropic', 'openai', 'google'],
}))

const { app } = await import('../lib/store.svelte')
const { default: Onboarding } = await import('./Onboarding.svelte')

const src = (id: SourceInfo['id'], over: Partial<SourceInfo> = {}): SourceInfo => ({
  id,
  found: true,
  supported: true,
  cloud_only: false,
  paths: [],
  ...over,
}) as SourceInfo

let done: (() => void)[] = []
beforeEach(() => {
  app.settings = { language: 'en', onboarded: false, enabled_sources: [], plans: {} } as unknown as Settings
  app.wipeLeft = []
  app.justOnboarded = false
  app.view = 'overview'
  mocks.saveSettings.mockImplementation(async (s: Settings) => s)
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

async function render(list: SourceInfo[]) {
  mocks.detectSources.mockResolvedValue(list)
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Onboarding, { target })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('the Onboarding page', () => {
  it('selects found tools, folds missing ones, leaves plans out and starts tracking from the pinned footer', async () => {
    const t = await render([
      src('claude_code'),
      src('codex'),
      src('opencode', { found: false }),
      src('chatgpt_desktop', { found: false, supported: false }),
    ])
    expect(t.querySelector('h1')?.textContent).toBe('Choose the tools to track')
    expect(t.querySelector('details.others')?.hasAttribute('open')).toBe(false)
    expect(t.querySelector('details.others .fold-title')?.textContent).toBe('Other tools (2)')

    const start = t.querySelector<HTMLButtonElement>('footer button.primary')!
    expect(start.textContent?.trim()).toBe('Start tracking (2 tools)')
    start.click()
    await settle()
    expect(mocks.saveSettings).toHaveBeenCalled()
    expect(app.justOnboarded).toBe(true)
  })

  it('offers Scan again and Add folder when no tool is found', async () => {
    const t = await render([src('claude_code', { found: false })])
    const buttons = [...t.querySelectorAll('.none-acts button')].map((b) => b.textContent?.trim())
    expect(buttons).toEqual(['Scan again', 'Add folder'])
    t.querySelectorAll<HTMLButtonElement>('.none-acts button')[1].click()
    await settle()
    expect(app.view).toBe('sources')
  })
})
