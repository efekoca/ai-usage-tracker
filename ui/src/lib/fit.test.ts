// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fitColumns } from './fit'

let resized: (() => void)[] = []
beforeEach(() => {
  resized = []
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(cb: () => void) {
        resized.push(cb)
      }
      observe() {}
      disconnect() {}
    },
  )
})
afterEach(() => vi.unstubAllGlobals())

/** A box `width` wide holding columns of these widths, each dropped column taking its width away. */
function table(width: { box: number }, cols: Record<string, number>) {
  const box = document.createElement('div')
  box.appendChild(document.createElement('table'))
  Object.defineProperty(box, 'clientWidth', { get: () => width.box })
  Object.defineProperty(box, 'scrollWidth', {
    get: () => {
      const gone = (box.dataset.fit ?? '').split(' ')
      const sum = Object.entries(cols).reduce((n, [c, w]) => n + (gone.includes(c) ? 0 : w), 0)
      return Math.max(width.box, sum)
    },
  })
  return box
}

describe('fitColumns', () => {
  it('drops columns in the given order until the table fits, and only those', () => {
    const box = table({ box: 500 }, { base: 400, opt: 60, opt2: 80, opt3: 50 })
    fitColumns(box, ['opt', 'opt2', 'opt3'])
    expect(box.dataset.fit).toBe('opt opt2')
  })

  it('drops nothing while the table fits', () => {
    const box = table({ box: 700 }, { base: 400, opt: 60, opt2: 80 })
    fitColumns(box)
    expect(box.dataset.fit).toBe('')
  })

  it('brings columns back when the box grows', () => {
    const width = { box: 470 }
    const box = table(width, { base: 400, opt: 60, opt2: 80 })
    fitColumns(box, ['opt', 'opt2'])
    expect(box.dataset.fit).toBe('opt opt2')
    width.box = 500
    resized.forEach((r) => r())
    expect(box.dataset.fit).toBe('opt')
  })

  it('follows a new order', () => {
    const box = table({ box: 480 }, { base: 400, opt: 60, opt2: 80 })
    const fit = fitColumns(box, ['opt', 'opt2'])
    expect(box.dataset.fit).toBe('opt')
    fit.update(['opt2', 'opt'])
    expect(box.dataset.fit).toBe('opt2')
  })
})
