// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it } from 'vitest'
import Select from './Select.svelte'

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
})

function render(props: Record<string, unknown>) {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Select, { target, props: props as never })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}
const pick = (target: HTMLElement, label: string) => {
  target.querySelector<HTMLButtonElement>('button[role=combobox]')!.click()
  flushSync()
  ;[...document.querySelectorAll<HTMLElement>('[role=option]')].find((o) => o.textContent?.trim() === label)!.click()
  flushSync()
}

describe('Select', () => {
  const options = [
    { value: '', label: 'Add an item' },
    { value: 'a', label: 'Alpha' },
    { value: 'b', label: 'Beta' },
  ]

  it('leaves the value to its owner when it has a handler, so the same option can be picked again', () => {
    const picked: string[] = []
    const target = render({ label: 'Add', value: '', options, onchange: (v: string) => picked.push(v) })
    const trigger = target.querySelector('button[role=combobox]')!
    pick(target, 'Alpha')
    expect(trigger.textContent).toContain('Add an item')
    pick(target, 'Alpha')
    expect(picked).toEqual(['a', 'a'])
  })

  it('keeps its own value without a handler', () => {
    const target = render({ label: 'Pick', value: '', options })
    pick(target, 'Beta')
    expect(target.querySelector('button[role=combobox]')!.textContent).toContain('Beta')
  })

  it('closes when the keyboard goes to something outside it, such as a dialog that opens', () => {
    const target = render({ label: 'Pick', value: '', options })
    target.querySelector<HTMLButtonElement>('button[role=combobox]')!.click()
    flushSync()
    expect(document.querySelector('[role=listbox]')).not.toBeNull()
    const other = document.body.appendChild(document.createElement('input'))
    other.focus()
    flushSync()
    expect(document.querySelector('[role=listbox]')).toBeNull()
    other.remove()
  })
})
