// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import Explain from './Explain.svelte'

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
  vi.useRealTimers()
})

function render(text = 'How this number is counted.', link = '') {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(Explain, { target, props: { text, link } })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}

describe('Explain', () => {
  it('opens on hover after intent delay and closes after leave grace delay', () => {
    vi.useFakeTimers()
    const target = render()
    const wrap = target.querySelector<HTMLElement>('.explain')!
    const btn = target.querySelector<HTMLButtonElement>('.q')!

    expect(btn.hasAttribute('title')).toBe(false)
    expect(target.querySelector('.pop')).toBeNull()

    wrap.dispatchEvent(new MouseEvent('mouseenter'))
    vi.advanceTimersByTime(50)
    flushSync()
    expect(target.querySelector('.pop')).toBeNull()

    vi.advanceTimersByTime(70)
    flushSync()
    expect(target.querySelector('.pop')?.textContent?.trim()).toBe('How this number is counted.')

    wrap.dispatchEvent(new MouseEvent('mouseleave'))
    vi.advanceTimersByTime(100)
    flushSync()
    expect(target.querySelector('.pop')).not.toBeNull()

    vi.advanceTimersByTime(100)
    flushSync()
    expect(target.querySelector('.pop')).toBeNull()
  })

  it('pins open when clicked while hovered and closes on Escape', () => {
    vi.useFakeTimers()
    const target = render()
    const wrap = target.querySelector<HTMLElement>('.explain')!
    const btn = target.querySelector<HTMLButtonElement>('.q')!

    wrap.dispatchEvent(new MouseEvent('mouseenter'))
    vi.advanceTimersByTime(120)
    flushSync()
    expect(target.querySelector('.pop')).not.toBeNull()

    btn.click()
    flushSync()
    wrap.dispatchEvent(new MouseEvent('mouseleave'))
    vi.advanceTimersByTime(250)
    flushSync()
    expect(target.querySelector('.pop')).not.toBeNull()

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    flushSync()
    expect(target.querySelector('.pop')).toBeNull()
    expect(document.activeElement).toBe(btn)
  })

  it('can be opened from a few words instead of the question mark', () => {
    const target = render('How this number is counted.', 'How it is counted')
    const btn = target.querySelector<HTMLButtonElement>('.q')!
    expect(btn.textContent?.trim()).toBe('How it is counted')
    expect(btn.hasAttribute('aria-label')).toBe(false)
    btn.click()
    flushSync()
    expect(target.querySelector('.pop')?.textContent?.trim()).toBe('How this number is counted.')
  })
})
