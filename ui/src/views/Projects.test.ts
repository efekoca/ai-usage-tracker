// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ProjectRow, Report, Settings } from '../lib/api'

const mocks = vi.hoisted(() => ({
  projectsForSettings: vi.fn(),
  setProjectHidden: vi.fn(),
  branches: vi.fn(),
}))
vi.mock('../lib/api', () => ({ api: mocks, on: () => Promise.resolve(() => {}) }))

const { app } = await import('../lib/store.svelte')
const { default: Projects } = await import('./Projects.svelte')

const report = {
  totals: { events: 5, total_tokens: 100_000, cost_usd: 4, unpriced_events: 0 },
  by_project: [{ key: '1', label: 'alpha', hidden: false, totals: { events: 5, total_tokens: 100_000, cost_usd: 4, unpriced_events: 0 } }],
} as unknown as Report

let done: (() => void)[] = []
beforeEach(() => {
  app.settings = { onboarded: true, hide_project_names: false } as unknown as Settings
  app.report = report
  mocks.projectsForSettings.mockResolvedValue([{ id: 1, name: 'alpha', path: '/work/alpha', hidden: false } satisfies ProjectRow])
  mocks.branches.mockResolvedValue({ rows: [], events_with_branch: 0, events_without_branch: 0 })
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
async function show() {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Projects, { target })
  done.push(() => {
    unmount(c)
    target.remove()
  })
  await settle()
  return target
}

describe('the Projects list', () => {
  it('keeps focus on the row menu button when hiding a name fails', async () => {
    mocks.setProjectHidden.mockRejectedValue('locked')
    const target = await show()
    const trigger = target.querySelector<HTMLButtonElement>('.menu-wrap > button')!
    trigger.click()
    flushSync()
    target.querySelector<HTMLButtonElement>('[role="menuitem"]')!.click()
    await settle()

    expect(target.querySelector('[role="alert"]')?.textContent).toContain('locked')
    expect(target.querySelector('[role="menuitem"]')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('offers no per-project name menu while every name is hidden', async () => {
    app.settings = { onboarded: true, hide_project_names: true } as unknown as Settings
    const target = await show()
    expect(target.querySelector('.list-card')?.textContent).toContain('Hidden project #1')
    expect(target.querySelector('.menu-wrap')).toBeNull()
  })

  it('shows only the error when the projects cannot be read', async () => {
    app.report = { ...report, by_project: [] } as unknown as Report
    mocks.projectsForSettings.mockRejectedValue('no archive')
    const target = await show()
    expect(target.querySelector('[role="alert"]')?.textContent).toContain('no archive')
    expect(target.querySelector('.list-card')).toBeNull()
  })
})
