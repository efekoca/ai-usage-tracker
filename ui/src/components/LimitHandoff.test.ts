// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { HandoffInfo, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  handoffInfo: vi.fn(),
  setLimitHandoff: vi.fn(),
  setCodexHandoff: vi.fn(),
  openHandoffNote: vi.fn(),
  continueHandoff: vi.fn(),
  hookError: null as ReturnType<typeof vi.fn> | null,
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))
vi.mock('../lib/i18n.svelte', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../lib/i18n.svelte')>()
  const spy = vi.fn(mod.hookError)
  mocks.hookError = spy
  return { ...mod, hookError: spy }
})

const { app } = await import('../lib/store.svelte')
const { default: LimitHandoff } = await import('./LimitHandoff.svelte')

const folder = '/Users/you/Library/Application Support/ai-usage-tracker/handoff/notes'
const drop = '/var/folders/x/T/ai-usage-tracker-handoff-501'
const info = (over: Partial<HandoffInfo> = {}): HandoffInfo => ({
  installed: true,
  settings_file: '/Users/you/.claude/settings.json',
  hooks_off: null,
  folder,
  codex_found: true,
  claude_found: true,
  antigravity_found: false,
  codex_here: true,
  codex_installed: true,
  codex_hooks_file: '/Users/you/.codex/hooks.json',
  codex_seen: true,
  codex_moved: 0,
  codex_folder: drop,
  notes: [
    { id: '0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c', project: 'site', written_ms: Date.now() - 60_000, agent: 'claude' },
    { id: '0199c4d2-7e8f-7a1b-9c2d-3e4f5a6b7c8d', project: 'api', written_ms: Date.now() - 120_000, agent: 'codex' },
  ],
  ...over,
})

let done: (() => void)[] = []
// both tools read, Claude Code on a plan
const inUse = { enabled_sources: ['claude_code', 'codex'], plans: { anthropic: 'max5' } }

beforeEach(() => {
  app.settings = { ...inUse, limit_handoff: true, codex_handoff: true } as unknown as Settings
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

async function render(first: HandoffInfo, open = true) {
  mocks.handoffInfo.mockResolvedValue(first)
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(LimitHandoff, { target })
  await settle()
  // the card comes folded, its details one click away
  if (open) {
    target.querySelector<HTMLButtonElement>('.fold[aria-expanded="false"]')?.click()
    await settle()
  }
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

const header = (t: HTMLElement) => t.querySelector<HTMLButtonElement>('.head button[role=switch]')!
const button = (t: HTMLElement, label: string) => t.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!
const confirm = (t: HTMLElement) => [...t.querySelectorAll<HTMLButtonElement>('.ask .actions button')].at(-1)!

describe('the handoff note', () => {
  it('names both hooks, their files and the folders before adding them', async () => {
    app.settings = { ...inUse, limit_handoff: false, codex_handoff: false } as unknown as Settings
    const target = await render(info({ installed: false, codex_installed: false, notes: [] }))
    header(target).click()
    flushSync()
    const ask = target.querySelector('.ask')!
    expect(ask.querySelector('.claude')?.textContent).toContain('/Users/you/.claude/settings.json')
    expect(ask.querySelector('.claude')?.textContent).toContain(folder)
    expect(ask.querySelector('.codex')?.textContent).toContain('/Users/you/.codex/hooks.json')
    expect(ask.querySelector('.codex')?.textContent).toContain(drop)
    expect(mocks.setLimitHandoff).not.toHaveBeenCalled()
    mocks.setLimitHandoff.mockResolvedValue(info({ codex_installed: false, notes: [] }))
    mocks.setCodexHandoff.mockResolvedValue(info({ notes: [] }))
    confirm(target).click()
    await settle()
    expect(mocks.setLimitHandoff).toHaveBeenCalledWith(true)
    expect(mocks.setCodexHandoff).toHaveBeenCalledWith(true)
    expect(target.querySelector('.ask')).toBeNull()
  })

  it('takes the error away with the question when the user cancels', async () => {
    app.settings = { ...inUse, limit_handoff: false, codex_handoff: false } as unknown as Settings
    const target = await render(info({ installed: false, codex_installed: false, notes: [] }))
    header(target).click()
    flushSync()
    mocks.setLimitHandoff.mockRejectedValueOnce('settings file is not valid JSON')
    confirm(target).click()
    await settle()
    expect(target.querySelector('[role=alert]')).not.toBeNull()
    ;[...target.querySelectorAll<HTMLButtonElement>('.ask .actions button')][0].click()
    await settle()
    expect(target.querySelector('.ask')).toBeNull()
    expect(target.querySelector('[role=alert]')).toBeNull()
    expect(document.activeElement).toBe(header(target))
  })

  it('says in words why a hook could not be added', async () => {
    app.settings = { ...inUse, limit_handoff: false, codex_handoff: false } as unknown as Settings
    const target = await render(info({ installed: false, codex_installed: false, notes: [] }))
    header(target).click()
    flushSync()
    mocks.setLimitHandoff.mockRejectedValueOnce('app_not_installed')
    mocks.setCodexHandoff.mockResolvedValueOnce(info({ installed: false, notes: [] }))
    confirm(target).click()
    await settle()
    const alert = target.querySelector('[role=alert]')?.textContent ?? ''
    expect(alert).toContain('Move it to the Applications folder')
    expect(alert).not.toContain('app_not_installed')
    // Codex went on, so the question stays only for Claude
    expect(target.querySelector('.ask .claude')).not.toBeNull()
    expect(target.querySelector('.ask .codex')).toBeNull()

    mocks.setLimitHandoff.mockRejectedValueOnce('settings_unparseable:expected value at line 1 column 1')
    confirm(target).click()
    await settle()
    expect(mocks.setCodexHandoff).toHaveBeenCalledTimes(1)
    expect(target.querySelector('[role=alert]')?.textContent).toContain('settings.json is not valid JSON (expected value at line 1 column 1)')
  })

  it('keeps what turning it on returned over an older read that comes back later', async () => {
    app.settings = { ...inUse, limit_handoff: false, codex_handoff: false } as unknown as Settings
    const off = info({ installed: false, codex_installed: false, codex_here: false, notes: [] })
    const target = await render(off)
    let late: (i: HandoffInfo) => void = () => {}
    mocks.handoffInfo.mockImplementationOnce(() => new Promise<HandoffInfo>((r) => (late = r)))
    app.tick++
    flushSync()
    header(target).click()
    flushSync()
    mocks.setLimitHandoff.mockResolvedValue(info({ codex_installed: false, codex_here: false, notes: [] }))
    confirm(target).click()
    await settle()
    expect(header(target).getAttribute('aria-checked')).toBe('true')
    late(off)
    await settle()
    expect(header(target).getAttribute('aria-checked')).toBe('true')
  })

  it('asks only about Claude when Codex is not on this computer', async () => {
    app.settings = { ...inUse, limit_handoff: false, codex_handoff: false } as unknown as Settings
    const target = await render(info({ installed: false, codex_installed: false, codex_here: false, notes: [] }))
    header(target).click()
    flushSync()
    expect(target.querySelector('.ask .claude')).not.toBeNull()
    expect(target.querySelector('.ask .codex')).toBeNull()
  })

  it('asks only about Codex when Claude Code is not read or is on an API plan', async () => {
    for (const s of [{ enabled_sources: ['codex'], plans: {} }, { enabled_sources: ['claude_code', 'codex'], plans: { anthropic: 'api' } }]) {
      app.settings = { ...s, limit_handoff: false, codex_handoff: false } as unknown as Settings
      const target = await render(info({ installed: false, codex_installed: false, codex_here: true, notes: [] }))
      header(target).click()
      flushSync()
      expect(target.querySelector('.ask .codex')).not.toBeNull()
      expect(target.querySelector('.ask .claude')).toBeNull()
    }
  })

  it('turns Codex on by itself after asking about Codex alone, and says when Codex has not run the hook yet', async () => {
    app.settings = { ...inUse, limit_handoff: true, codex_handoff: false } as unknown as Settings
    const target = await render(info({ codex_installed: false, codex_seen: false }))
    expect(target.querySelector('.tools [aria-label="Codex"]')?.getAttribute('aria-checked')).toBe('false')
    button(target, 'Codex').focus()
    button(target, 'Codex').click()
    flushSync()
    expect(target.querySelector('.ask .claude')).toBeNull()
    expect(target.querySelector('.ask .codex')).not.toBeNull()
    mocks.setCodexHandoff.mockResolvedValue(info({ codex_seen: false }))
    confirm(target).click()
    await settle()
    expect(mocks.setLimitHandoff).not.toHaveBeenCalled()
    expect(mocks.setCodexHandoff).toHaveBeenCalledWith(true)
    expect(target.querySelector('.tools')?.textContent).toContain('Trust the hook when Codex asks')
    expect(document.activeElement, "the keyboard is back on Codex's own switch").toBe(button(target, 'Codex'))
  })

  it('goes on in the other tool than the one that wrote the note', async () => {
    const target = await render(info())
    const rows = [...target.querySelectorAll('.row.note')]
    expect(rows[0].textContent).toContain('Claude written')
    expect(rows[1].textContent).toContain('Codex written')
    button(target, 'Open the note: site').click()
    await settle()
    expect(mocks.openHandoffNote).toHaveBeenCalledWith('0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c')
    button(target, 'Continue in Codex: site').click()
    await settle()
    expect(mocks.continueHandoff).toHaveBeenCalledWith('0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c')
    mocks.continueHandoff.mockRejectedValue('terminal_failed')
    button(target, 'Continue in Claude: api').click()
    await settle()
    expect(mocks.continueHandoff).toHaveBeenCalledWith('0199c4d2-7e8f-7a1b-9c2d-3e4f5a6b7c8d')
    expect(target.querySelector('[role=alert]')?.textContent).toBe('The terminal could not be opened.')
  })

  it('keeps a button off when its tool is not found, and says why in the row', async () => {
    const target = await render(info({ codex_found: false, claude_found: false }))
    expect(button(target, 'Continue in Codex: site').disabled).toBe(true)
    const off = button(target, 'Continue in Claude: api')
    expect(off.disabled).toBe(true)
    expect(target.querySelector(`#${off.getAttribute('aria-describedby')}`)?.textContent).toBe('Claude Code was not found.')
  })

  it('offers Antigravity in a menu beside the button when agy is on this computer', async () => {
    const target = await render(info({ antigravity_found: true }))
    const arrow = button(target, 'Continue in another tool: site')
    expect(arrow.getAttribute('aria-expanded')).toBe('false')
    button(target, 'Continue in Codex: site').click()
    await settle()
    expect(mocks.continueHandoff).toHaveBeenCalledWith('0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c')

    arrow.click()
    await settle()
    expect(arrow.getAttribute('aria-expanded')).toBe('true')
    const items = [...target.querySelectorAll<HTMLButtonElement>('[role=menu] [role=menuitem]')]
    expect(items.map((i) => i.textContent?.trim())).toEqual(['Continue in Codex', 'Continue in AntigravityThe first time in a project, it asks once whether you trust the folder.'])
    expect(document.activeElement).toBe(items[0])
    items[0].closest('[role=menu]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))
    expect(document.activeElement).toBe(items[1])
    items[1].click()
    await settle()
    expect(mocks.continueHandoff).toHaveBeenLastCalledWith('0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c', 'antigravity')
    expect(target.querySelector('[role=menu]')).toBeNull()
    expect(document.activeElement).toBe(arrow)

    arrow.click()
    await settle()
    target.querySelector('[role=menu]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await settle()
    expect(target.querySelector('[role=menu]')).toBeNull()
    expect(document.activeElement).toBe(arrow)

    // a click on a button beside it closes the menu too
    arrow.click()
    await settle()
    const other = button(target, 'Continue in Claude: api')
    other.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
    other.click()
    await settle()
    expect(target.querySelector('[role=menu]')).toBeNull()
  })

  it('goes on in Antigravity from the button when the other tool is missing, and says why in the menu', async () => {
    mocks.continueHandoff.mockRejectedValue('antigravity_not_found')
    const target = await render(info({ antigravity_found: true, codex_found: false }))
    const main = button(target, 'Continue in Antigravity: site')
    expect(main.disabled).toBe(false)
    expect(target.querySelector('#handoff-why-0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c')).toBeNull()
    main.click()
    await settle()
    expect(mocks.continueHandoff).toHaveBeenCalledWith('0c2a1f3e-5b7d-4c9e-8a1b-2d3e4f5a6b7c', 'antigravity')
    expect(target.querySelector('[role=alert]')?.textContent).toBe('Antigravity was not found.')

    button(target, 'Continue in another tool: site').click()
    await settle()
    const codex = target.querySelector<HTMLButtonElement>('[role=menuitem][aria-disabled=true]')!
    expect(codex.textContent).toContain('Codex was not found.')
    codex.click()
    await settle()
    expect(mocks.continueHandoff).toHaveBeenCalledTimes(1)
    // the Claude note's own other tool is found, so its button stays as it was
    expect(button(target, 'Continue in Claude: api').disabled).toBe(false)
  })

  it("says that Codex asks again about the user's hooks that moved up when it is turned off", async () => {
    const target = await render(info())
    mocks.setCodexHandoff.mockResolvedValue(info({ codex_installed: false, codex_moved: 2 }))
    button(target, 'Codex').click()
    await settle()
    expect(mocks.setCodexHandoff).toHaveBeenCalledWith(false)
    expect(target.querySelector('[role=status]')?.textContent).toContain('2 of your own hooks')
    // the next change takes it away
    mocks.setLimitHandoff.mockResolvedValue(info({ installed: false, codex_installed: false }))
    mocks.setCodexHandoff.mockResolvedValue(info({ installed: false, codex_installed: false, codex_moved: 0 }))
    header(target).click()
    await settle()
    expect(target.querySelector('[role=status]')).toBeNull()
  })

  it('says so when Claude Code runs no hooks', async () => {
    const target = await render(info({ hooks_off: 'disableAllHooks' }))
    expect(target.querySelector('[role=note]')?.textContent).toContain('disableAllHooks is on')
    const fine = await render(info())
    expect(fine.querySelector('[role=note]')).toBeNull()
  })

  it('says so when no note was written yet', async () => {
    const target = await render(info({ notes: [] }))
    expect(target.querySelector('.empty-line')?.textContent?.trim()).toBe('No handoff notes yet')
  })

  it('applies hookError only once per failure both inside and outside ConsentPanel', async () => {
    app.settings = { ...inUse, limit_handoff: false, codex_handoff: false } as unknown as Settings
    const target = await render(info({ installed: false, codex_installed: false, codex_here: false, notes: [] }))
    mocks.hookError!.mockClear()
    header(target).click()
    flushSync()
    mocks.setLimitHandoff.mockRejectedValueOnce('settings_unparseable:bad json')
    confirm(target).click()
    await settle()
    expect(mocks.hookError).toHaveBeenCalledTimes(1)
    expect(target.querySelector('.ask [role=alert]')?.textContent).toContain('settings.json is not valid JSON (bad json)')

    // Outside ConsentPanel (turning off fails)
    app.settings = { ...inUse, limit_handoff: true, codex_handoff: false } as unknown as Settings
    const offTarget = await render(info({ installed: true, codex_installed: false, codex_here: false, notes: [] }))
    mocks.hookError!.mockClear()
    mocks.setLimitHandoff.mockRejectedValueOnce('settings_changed')
    header(offTarget).click()
    await settle()
    expect(mocks.hookError).toHaveBeenCalledTimes(1)
    expect(offTarget.querySelector('[role=alert]')?.textContent).toContain('Another program changed settings.json')
  })
})
