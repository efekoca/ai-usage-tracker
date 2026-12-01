// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { CaptureStatus, ParserWarning, Settings, SourceInfo } from '../lib/api'
import { i18n } from '../lib/i18n.svelte'

const mocks = vi.hoisted(() => ({
  detectSources: vi.fn(),
  parserWarnings: vi.fn(),
  captureStatus: vi.fn(),
  rescan: vi.fn(),
  saveSettings: vi.fn(),
  setCapture: vi.fn(),
  installCli: vi.fn(),
  setReadInterval: vi.fn(),
  openUrl: vi.fn(),
}))

const dialog = vi.hoisted(() => ({ open: vi.fn() }))
vi.mock('@tauri-apps/plugin-dialog', () => dialog)
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: Sources } = await import('./Sources.svelte')

let done: (() => void)[] = []

const emptyCapture = (): CaptureStatus =>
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
  }) as unknown as CaptureStatus

beforeEach(() => {
  i18n.lang = 'tr'
  app.settings = {
    enabled_sources: ['claude_code'],
    extra_paths: { claude_config_dirs: [], codex_homes: [] },
    statusline_cost: false,
    capture: { claude_poll_minutes: 5, codex_poll_minutes: 5, antigravity_poll_minutes: 5 },
  } as unknown as Settings
  mocks.captureStatus.mockResolvedValue(emptyCapture())
})

afterEach(() => {
  done.forEach((d) => d())
  done = []
  i18n.lang = 'en'
  vi.clearAllMocks()
})

const settle = async () => {
  for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 0))
  flushSync()
}

async function render(sources: SourceInfo[], warnings: ParserWarning[] = []) {
  mocks.detectSources.mockResolvedValue(sources)
  mocks.parserWarnings.mockResolvedValue(warnings)
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Sources, { target })
  await settle()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('Sources view', () => {
  it('folds descriptions, paths, extra folders, and translated warnings into disclosures', async () => {
    const target = await render(
      [
        {
          id: 'claude_code',
          found: true,
          supported: true,
          enabled: true,
          cloud_only: false,
          file_count: 14,
          roots: ['/Users/you/.claude/projects'],
        },
      ],
      [{ path: '/Users/you/.claude/projects/a.jsonl', parser: 'claude_code', count: 2, last: 'invalid_json_at:42' }],
    )

    const srcBtn = target.querySelector<HTMLButtonElement>('.src-row .explain .q')!
    expect(srcBtn.getAttribute('aria-expanded')).toBe('false')
    srcBtn.click()
    flushSync()
    expect(target.querySelector('.src-row .explain .pop')?.textContent).toContain('/Users/you/.claude/projects')

    const extraBtn = target.querySelector<HTMLButtonElement>('.extra-card .fold-head')!
    expect(extraBtn.getAttribute('aria-expanded')).toBe('false')
    // a heading that holds its button, never a heading inside a button
    expect(extraBtn.parentElement?.tagName).toBe('H2')
    expect(extraBtn.querySelector('h2')).toBeNull()

    const warnBtn = target.querySelector<HTMLButtonElement>('.warn-card .fold-head')!
    expect(warnBtn.getAttribute('aria-expanded')).toBe('false')
    warnBtn.click()
    flushSync()
    expect(target.querySelector('.warn-card')?.textContent).toContain('42. baytta okunamayan JSON kaydı atlandı.')
  })

  it('opens the extra folders section when custom folders are configured', async () => {
    app.settings = {
      ...app.settings!,
      extra_paths: { claude_config_dirs: ['/work/.claude'], codex_homes: [] },
    }
    const target = await render([])
    const extraBtn = target.querySelector<HTMLButtonElement>('.extra-card .fold-head')!
    expect(extraBtn.getAttribute('aria-expanded')).toBe('true')
    expect(target.querySelector('.extra-card')?.textContent).toContain('/work/.claude')
  })

  it('opens the extra folders when a link reveals them, and a folder added for a tool that is off turns the tool on', async () => {
    mocks.saveSettings.mockImplementation(async (next: Settings) => next)
    app.settings = { ...app.settings!, enabled_sources: [] }
    const target = await render([])
    const card = target.querySelector<HTMLElement>('#sources-extra')!
    card.dispatchEvent(new CustomEvent('reveal'))
    flushSync()
    expect(target.querySelector('.extra-card .fold-head')?.getAttribute('aria-expanded')).toBe('true')

    dialog.open.mockResolvedValueOnce('/work/.claude')
    ;[...target.querySelectorAll<HTMLButtonElement>('.extra-head button')][0].click()
    await settle()
    expect(app.settings?.extra_paths.claude_config_dirs).toEqual(['/work/.claude'])
    expect(app.settings?.enabled_sources).toEqual(['claude_code'])
  })
})
