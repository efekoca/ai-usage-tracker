// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Settings } from '../lib/api'
import { i18n } from '../lib/i18n.svelte'

const mocks = vi.hoisted(() => ({
  sessions: vi.fn(),
  projects: vi.fn(),
  models: vi.fn(),
  rescan: vi.fn(),
  setWidgetVisible: vi.fn(),
  checkUpdate: vi.fn(),
  saveSettings: vi.fn(),
}))

vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: CommandPalette } = await import('./CommandPalette.svelte')

let done: (() => void)[] = []

beforeEach(() => {
  i18n.lang = 'tr'
  app.view = 'overview'
  app.usageTab = 'time'
  app.efficiencyTab = 'tips'
  app.shareTab = 'cards'
  app.settings = { hide_project_names: false, theme: 'dark', widget: { visible: true }, notify: { enabled: true } } as unknown as Settings
  mocks.sessions.mockResolvedValue({ sessions: [], events_without_session: 0 })
  mocks.projects.mockResolvedValue([])
  mocks.models.mockResolvedValue([])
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

describe('CommandPalette former-name routing and focus', () => {
  it('routes former tab names straight to their tab and leaves focus with the target', async () => {
    const trigger = document.body.appendChild(document.createElement('button'))
    trigger.textContent = 'Find'
    trigger.focus()

    const host = document.body.appendChild(document.createElement('div'))
    const c = mount(CommandPalette, { target: host, props: { open: true } })
    done.push(() => {
      unmount(c)
      host.remove()
      trigger.remove()
    })
    await settle()

    const input = host.querySelector<HTMLInputElement>('input')!
    input.value = 'Dağılım'
    input.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()

    const first = host.querySelector<HTMLButtonElement>('[role=option]')!
    expect(first.textContent).toContain('Modeller ve araçlar')
    first.click()
    await settle()

    expect(app.view).toBe('usage')
    expect(app.usageTab).toBe('models')
    expect(document.activeElement).not.toBe(trigger)
  })

  it('restores focus to the opener when dismissed with Escape', async () => {
    const trigger = document.body.appendChild(document.createElement('button'))
    trigger.textContent = 'Find'
    trigger.focus()

    const host = document.body.appendChild(document.createElement('div'))
    const c = mount(CommandPalette, { target: host, props: { open: true } })
    done.push(() => {
      unmount(c)
      host.remove()
      trigger.remove()
    })
    await settle()

    const input = host.querySelector<HTMLInputElement>('input')!
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await settle()

    expect(host.querySelector('[role=dialog]')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('keeps Enter on the option the keys are on when a slower list adds options above it', async () => {
    let projectsDone: (p: unknown[]) => void = () => {}
    mocks.projects.mockImplementation(() => new Promise((r) => (projectsDone = r)))
    mocks.models.mockResolvedValue(['site-model'])
    const host = document.body.appendChild(document.createElement('div'))
    const c = mount(CommandPalette, { target: host, props: { open: true } })
    done.push(() => {
      unmount(c)
      host.remove()
    })
    await settle()
    const input = host.querySelector<HTMLInputElement>('input')!
    input.value = 'site'
    input.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    const active = () => host.querySelector('[role=option][aria-selected=true]')?.textContent
    expect(active()).toContain('site-model')
    projectsDone([{ id: 71, name: 'site', path: '/u/site', hidden: false }])
    await settle()
    expect(host.querySelector('[role=option]')?.textContent).toContain('site')
    expect(active()).toContain('site-model')
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    await settle()
    expect(app.filter.models).toEqual(['site-model'])
    expect(app.filter.projects).toBeUndefined()
  })

  it('opens the history and the plans of the Limits page', async () => {
    const host = document.body.appendChild(document.createElement('div'))
    const c = mount(CommandPalette, { target: host, props: { open: true } })
    done.push(() => {
      unmount(c)
      host.remove()
    })
    await settle()
    const input = host.querySelector<HTMLInputElement>('input')!
    input.value = 'geçmiş'
    input.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    host.querySelector<HTMLElement>('[role=option]')!.click()
    await settle()
    expect([app.view, app.limitsTab]).toEqual(['limits', 'history'])
  })
})
