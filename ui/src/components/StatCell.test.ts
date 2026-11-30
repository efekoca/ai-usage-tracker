// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it } from 'vitest'
import StatCell from './StatCell.svelte'

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
})

function render(props: { label: string; value: string; sub?: string; hint?: string }) {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(StatCell, { target, props })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('a figure in a strip', () => {
  it('shows its name, its value and the line under it, with the full name on hover', () => {
    const t = render({ label: 'Average per conversation', value: '$15.91', sub: 'Costliest: $35.28' })
    expect(t.querySelector('.lab-text')?.getAttribute('title')).toBe('Average per conversation')
    expect(t.querySelector('.val')?.textContent).toBe('$15.91')
    expect(t.querySelector('.sub')?.textContent).toBe('Costliest: $35.28')
  })

  it('leaves out an empty line under the value, and adds the help button only when there is help', () => {
    const t = render({ label: 'Conversations', value: '24' })
    expect(t.querySelector('.sub')).toBeNull()
    expect(t.querySelector('.explain')).toBeNull()
    const h = render({ label: 'Average duration', value: '1 h', hint: 'From the first to the last request.' })
    expect(h.querySelector('.explain')).not.toBeNull()
  })
})
