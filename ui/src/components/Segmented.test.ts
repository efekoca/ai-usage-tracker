// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it } from 'vitest'
import Segmented from './Segmented.svelte'

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
})

function render(props: Record<string, unknown>) {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Segmented, { target, props: props as never })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}
const options = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
]
const chosen = (t: HTMLElement) => t.querySelector('[aria-checked=true], [aria-selected=true]')?.textContent?.trim()
const settle = () => new Promise((r) => setTimeout(r, 0)).then(() => flushSync())

describe('Segmented', () => {
  it('shows a choice while its save runs and puts the saved one back when the save fails', async () => {
    let fail: (e: unknown) => void = () => {}
    const target = render({ label: 'Theme', value: 'system', options, onchange: () => new Promise((_, reject) => (fail = reject)) })
    ;[...target.querySelectorAll<HTMLButtonElement>('button')][2].click()
    flushSync()
    expect(chosen(target)).toBe('Dark')
    fail('disk full')
    await settle()
    expect(chosen(target)).toBe('System')
  })

  it('keeps one choice reachable by Tab when none matches', () => {
    const target = render({ label: 'Theme', value: 'other', options, onchange: () => {} })
    expect([...target.querySelectorAll('button')].map((b) => b.tabIndex)).toEqual([0, -1, -1])
  })

  it('moves tabs with the left and right keys only, and links each tab to its panel', () => {
    let value = 'system'
    const target = render({ label: 'Tabs', value, options, tabs: true, id: 'demo', onchange: (v: string) => (value = v) })
    const list = target.querySelector<HTMLElement>('[role=tablist]')!
    list.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))
    expect(value).toBe('system')
    list.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }))
    expect(value).toBe('light')
    const tab = target.querySelector('[role=tab]')!
    expect(tab.id).toBe('demo-tab-system')
    expect(tab.getAttribute('aria-controls')).toBe('demo-panel')
  })
})
