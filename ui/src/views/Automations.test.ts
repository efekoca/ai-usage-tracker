// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { HandoffInfo, OpenerInfo, RefreshInfo, ResumeInfo, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  limitResumeInfo: vi.fn(),
  handoffInfo: vi.fn(),
  windowOpenerInfo: vi.fn(),
  cacheRefreshInfo: vi.fn(),
  setCacheRefresh: vi.fn(),
  saveSettings: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { refresh } = await import('../lib/refresh.svelte')
const { default: Automations } = await import('./Automations.svelte')

let done: (() => void)[] = []
beforeEach(() => {
  refresh.info = null
  app.settings = {
    enabled_sources: ['claude_code', 'codex'],
    plans: { anthropic: 'max_5x', openai: 'plus' },
    limit_resume: false,
    limit_handoff: false,
    codex_handoff: false,
    window_opener: { enabled: false, minute: 360, days: [1, 2, 3, 4, 5] },
    cache_timer: true,
    cache_auto: false,
    cache_lead: 2,
    account_router: false,
    router_page: true,
    notify: { enabled: true, route: true },
  } as unknown as Settings
  mocks.limitResumeInfo.mockResolvedValue({ installed: false, settings_file: '/u/.claude/settings.json', hooks_off: null, waiting: [], resumed: [] } satisfies ResumeInfo)
  mocks.handoffInfo.mockResolvedValue({
    installed: false,
    settings_file: '/u/.claude/settings.json',
    hooks_off: null,
    folder: '/u/notes',
    codex_found: true,
    claude_found: true,
    antigravity_found: false,
    codex_here: true,
    codex_installed: false,
    codex_hooks_file: '/u/.codex/hooks.json',
    codex_seen: false,
    codex_moved: 0,
    codex_folder: '/tmp/drop',
    notes: [],
  } satisfies HandoffInfo)
  mocks.windowOpenerInfo.mockResolvedValue({ available: true, running: false, next_ms: null, runs: [], day: null } satisfies OpenerInfo)
  mocks.cacheRefreshInfo.mockResolvedValue({ installed: false, settings_file: '/u/.claude/settings.json', hooks_off: null, today: 0, today_usd: 0 } satisfies RefreshInfo)
  mocks.saveSettings.mockImplementation(async (s: Settings) => s)
})
afterEach(() => {
  done.forEach((d) => d())
  done = []
  vi.clearAllMocks()
})

const settle = async () => {
  for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}

async function render() {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Automations, { target })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('the Automations page', () => {
  it('shows all five automation cards and opens the shared five-question consent panel for cache refresh', async () => {
    const target = await render()
    for (const id of ['automations-resume', 'automations-handoff', 'automations-opener', 'automations-cache', 'automations-router']) {
      expect(target.querySelector(`#${id}`), id).not.toBeNull()
    }
    target.querySelector<HTMLButtonElement>('#automations-cache button[role=switch]')!.click()
    flushSync()
    expect(target.querySelectorAll('#automations-cache .ask dt')).toHaveLength(5)
    expect(mocks.setCacheRefresh).not.toHaveBeenCalled()

    mocks.setCacheRefresh.mockResolvedValueOnce({ installed: true, settings_file: '/u/.claude/settings.json', hooks_off: null, today: 0, today_usd: 0 })
    target.querySelector<HTMLButtonElement>('#automations-cache .ask .primary')!.click()
    await settle()
    expect(mocks.setCacheRefresh).toHaveBeenCalledWith(true)
    expect(target.querySelector('#automations-cache .ask')).toBeNull()
  })

  it('counts a plan given to one Claude account when Claude as a whole is set to the API', async () => {
    app.settings = { ...app.settings!, enabled_sources: ['claude_code'], plans: { anthropic: 'api' }, account_plans: {} } as unknown as Settings
    app.accounts = [{ provider: 'anthropic', id: 'a1', read_plan: null }] as unknown as typeof app.accounts
    let target = await render()
    expect(target.querySelector('#automations-resume')).toBeNull()
    app.settings = { ...app.settings!, account_plans: { a1: 'max5x' } } as unknown as Settings
    target = await render()
    expect(target.querySelector('#automations-resume')).not.toBeNull()
    expect(target.querySelector('#automations-opener')).not.toBeNull()
    app.accounts = []
  })

  it('keeps the cache refresh card visible when Claude Code is disabled while the hook is installed', async () => {
    app.settings = { ...app.settings!, enabled_sources: ['codex'] } as unknown as Settings
    mocks.cacheRefreshInfo.mockResolvedValue({ installed: true, settings_file: '/u/.claude/settings.json', hooks_off: null, today: 0, today_usd: 0 } satisfies RefreshInfo)
    const target = await render()
    expect(target.querySelector('#automations-cache')).not.toBeNull()
  })
})
