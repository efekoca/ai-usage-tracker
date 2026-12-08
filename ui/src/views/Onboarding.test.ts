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
  it('lists the tools found, folds the missing ones and starts tracking with the ones left on', async () => {
    const t = await render([
      src('claude_code'),
      src('codex'),
      src('opencode', { found: false }),
      src('chatgpt_desktop', { found: false, supported: false }),
    ])
    expect(t.querySelector('h1')?.textContent).toBe('Which tools should we track?')
    expect([...t.querySelectorAll('.list .name')].map((n) => n.textContent)).toEqual(['Claude Code', 'Codex'])
    const more = t.querySelector<HTMLButtonElement>('button.more')!
    expect(more.textContent?.trim()).toBe('Other tools (1)')
    expect(more.getAttribute('aria-expanded')).toBe('false')
    more.click()
    flushSync()
    expect([...t.querySelectorAll('.list.quiet .name')].map((n) => n.textContent)).toEqual(['OpenCode'])

    t.querySelectorAll<HTMLLIElement>('.list .row')[1].click()
    flushSync()
    const start = t.querySelector<HTMLButtonElement>('.start button.primary')!
    expect(start.textContent?.trim()).toBe('Start tracking')
    start.click()
    await settle()
    expect(mocks.saveSettings.mock.calls[0][0]).toMatchObject({ enabled_sources: ['claude_code'], onboarded: true })
    expect(app.justOnboarded).toBe(true)
  })

  it('leaves out a tool with nothing local to read and keeps its setting as found', async () => {
    const t = await render([src('claude_code'), src('cowork', { cloud_only: true })])
    expect([...t.querySelectorAll('.list .name')].map((n) => n.textContent)).toEqual(['Claude Code'])
    expect(t.querySelector('button.more')).toBeNull()
    t.querySelector<HTMLButtonElement>('.start button.primary')!.click()
    await settle()
    expect(mocks.saveSettings.mock.calls[0][0]).toMatchObject({ enabled_sources: ['claude_code', 'cowork'] })
  })

  it('offers Scan again and Add folder when no tool is found', async () => {
    const t = await render([src('claude_code', { found: false })])
    const buttons = [...t.querySelectorAll('.empty-acts button')].map((b) => b.textContent?.trim())
    expect(buttons).toEqual(['Scan again', 'Add folder'])
    t.querySelectorAll<HTMLButtonElement>('.empty-acts button')[1].click()
    await settle()
    expect(app.view).toBe('sources')
  })

  it('says what is read and stored on request', async () => {
    const t = await render([src('claude_code')])
    expect(t.querySelector('dl.facts')).toBeNull()
    const link = t.querySelector<HTMLButtonElement>('.priv button')!
    link.click()
    flushSync()
    expect([...t.querySelectorAll('dl.facts dt')].map((d) => d.textContent)).toEqual(['Read', 'Stored', 'Never stored'])
    expect(link.textContent).toBe('Hide')
  })
})
