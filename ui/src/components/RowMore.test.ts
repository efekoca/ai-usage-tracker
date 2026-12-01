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
