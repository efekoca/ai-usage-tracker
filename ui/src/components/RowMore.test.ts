// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it } from 'vitest'
import RowMore from './RowMore.svelte'

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
})

/** A table whose `hidden` columns are out of view, with the button in its only row. */
function render(hidden: string[]) {
  const table = document.body.appendChild(document.createElement('table'))
  table.innerHTML = `<thead><tr>${['tokens', 'requests', 'share'].map((c) => `<th data-col="${c}" style="${hidden.includes(c) ? 'display:none' : ''}">${c}</th>`).join('')}</tr></thead><tbody><tr><td></td></tr></tbody>`
  const c = mount(RowMore, {
    target: table.querySelector('td')!,
    props: {
      title: 'Claude',
      items: [
        { col: 'tokens', label: 'Tokens', value: '2M' },
        { col: 'requests', label: 'Requests', value: '20' },
        { col: 'share', label: 'Share', value: '12%' },
      ],
    },
  })
  flushSync()
  done.push(() => {
    unmount(c)
    table.remove()
  })
  return table.querySelector('button')!
}
const pop = () => document.querySelector<HTMLElement>('[role=note]')
// a closed box fades out before it goes
const gone = () => new Promise((r) => setTimeout(r, 150)).then(() => flushSync())
const labels = () => [...(pop()?.querySelectorAll('dt') ?? [])].map((d) => d.textContent)

describe('RowMore', () => {
  it('lists only the values whose columns the table has dropped', () => {
    const button = render(['requests', 'share'])
    button.click()
    flushSync()
    expect(button.getAttribute('aria-expanded')).toBe('true')
    expect(pop()?.textContent).toContain('Claude')
    expect(labels()).toEqual(['Requests', 'Share'])
  })

  it('never opens empty: with no column dropped it lists them all', () => {
    const button = render([])
    button.click()
    flushSync()
    expect(labels()).toEqual(['Tokens', 'Requests', 'Share'])
  })

  it('stays inside a short window and scrolls there instead', () => {
    const button = render(['requests', 'share'])
    const height = window.innerHeight
    // 300 px high, the button 120 px from the top: 168 px below, more than the 108 px above
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 300 })
    button.getBoundingClientRect = () => ({ top: 108, bottom: 132, left: 380, right: 406, width: 26, height: 24, x: 380, y: 108, toJSON: () => ({}) })
    button.click()
    flushSync()
    expect([pop()?.style.top, pop()?.style.maxHeight]).toEqual(['136px', '156px'])
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: height })
  })

  it('takes the focus when it has more than it shows, so the arrow keys scroll it, and Escape gives it back', async () => {
    const proto = HTMLElement.prototype
    const sizes = { scrollHeight: 400, clientHeight: 150 }
    for (const [k, v] of Object.entries(sizes)) Object.defineProperty(proto, k, { configurable: true, get: () => v })
    try {
      const button = render(['requests', 'share'])
      button.focus()
      button.click()
      flushSync()
      await new Promise((r) => setTimeout(r, 0))
      expect(document.activeElement).toBe(pop())
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
      flushSync()
      expect(document.activeElement).toBe(button)
    } finally {
      for (const k of Object.keys(sizes)) delete (proto as unknown as Record<string, unknown>)[k]
    }
  })

  it('leaves the box with Tab from where its button is, not from the end of the page', async () => {
    const proto = HTMLElement.prototype
    const sizes = { scrollHeight: 400, clientHeight: 150 }
    for (const [k, v] of Object.entries(sizes)) Object.defineProperty(proto, k, { configurable: true, get: () => v })
    try {
      const button = render(['requests', 'share'])
      for (const shiftKey of [false, true]) {
        button.click()
        flushSync()
        await new Promise((r) => setTimeout(r, 0))
        expect(document.activeElement).toBe(pop())
        const tab = new KeyboardEvent('keydown', { key: 'Tab', shiftKey, cancelable: true })
        document.dispatchEvent(tab)
        flushSync()
        // the browser then moves on from the button; Shift+Tab stops on it
        expect([document.activeElement === button, tab.defaultPrevented]).toEqual([true, shiftKey])
        expect(button.getAttribute('aria-expanded')).toBe('false')
        await gone()
      }
    } finally {
      for (const k of Object.keys(sizes)) delete (proto as unknown as Record<string, unknown>)[k]
    }
  })

  it('keeps the keyboard in the table when the window changes size with the box focused', async () => {
    const proto = HTMLElement.prototype
    const sizes = { scrollHeight: 400, clientHeight: 150 }
    for (const [k, v] of Object.entries(sizes)) Object.defineProperty(proto, k, { configurable: true, get: () => v })
    try {
      const button = render(['requests', 'share'])
      button.click()
      flushSync()
      await new Promise((r) => setTimeout(r, 0))
      expect(document.activeElement).toBe(pop())
      window.dispatchEvent(new Event('resize'))
      flushSync()
      expect([document.activeElement === button, button.getAttribute('aria-expanded')]).toEqual([true, 'false'])
      await gone()

      // a wider table hid the column: the row's own link takes it
      const row = button.closest('tr')!
      const link = row.insertBefore(document.createElement('td'), row.firstChild).appendChild(document.createElement('button'))
      button.click()
      flushSync()
      await new Promise((r) => setTimeout(r, 0))
      ;(button.closest('td') as HTMLElement).style.display = 'none'
      window.dispatchEvent(new Event('resize'))
      flushSync()
      expect(document.activeElement).toBe(link)
    } finally {
      for (const k of Object.keys(sizes)) delete (proto as unknown as Record<string, unknown>)[k]
    }
  })

  it('closes with Escape and gives the keyboard back to its button', async () => {
    const button = render(['share'])
    button.click()
    flushSync()
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    flushSync()
    await gone()
    expect(pop()).toBeNull()
    expect(document.activeElement).toBe(button)
  })

  it('closes on a press outside it', async () => {
    const button = render(['share'])
    button.click()
    flushSync()
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
    flushSync()
    await gone()
    expect(pop()).toBeNull()
    expect(button.getAttribute('aria-expanded')).toBe('false')
  })
})
