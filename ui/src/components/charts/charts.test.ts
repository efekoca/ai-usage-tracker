// @vitest-environment happy-dom
import { flushSync, mount, unmount, type Component } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { WindowRecord } from '../../lib/api'
import AreaChart from './AreaChart.svelte'
import Columns from './Columns.svelte'
import Histogram from './Histogram.svelte'
import WindowHistory from './WindowHistory.svelte'

let done: (() => void)[] = []
afterEach(() => {
  done.forEach((d) => d())
  done = []
})

function render(C: Component<any>, props: Record<string, unknown>) {
  const target = document.body.appendChild(document.createElement('div'))
  const c = mount(C, { target, props })
  flushSync()
  done.push(() => {
    unmount(c)
    target.remove()
  })
  return target
}
const press = (el: Element, key: string) => {
  el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }))
  flushSync()
}

const dates = ['2026-11-28', '2026-11-29', '2026-11-30']
const series = [{ key: 'a', label: 'Claude Code', color: 'red' }]

describe('a column chart', () => {
  it('moves along the days by keyboard and picks one with Enter or Space', () => {
    const onselect = vi.fn()
    const t = render(Columns, { dates, values: [{ a: 1 }, { a: 2 }, { a: 3 }], series, format: String, ariaLabel: 'Days', selected: '2026-11-30', onselect })
    const list = t.querySelector('svg[role=listbox]')!
    list.dispatchEvent(new FocusEvent('focus'))
    flushSync()
    const active = () => t.querySelector(`#${list.getAttribute('aria-activedescendant')}`)
    expect(active()?.getAttribute('aria-selected'), 'focus starts on the chosen day').toBe('true')
    press(list, 'ArrowLeft')
    expect(active()?.getAttribute('aria-label')).toMatch(/29.*Claude Code 2/)
    expect(t.querySelector('.tip')).not.toBeNull()
    press(list, ' ')
    expect(onselect).toHaveBeenCalledWith('2026-11-29')
    press(list, 'Escape')
    expect(t.querySelector('.tip')).toBeNull()
  })

  it('reads out each column where nothing is picked', () => {
    const t = render(Columns, { dates, values: [{ a: 1 }, { a: 2 }, { a: 3 }], series, format: String, ariaLabel: 'Hours' })
    const s = t.querySelector('svg[role=slider]')!
    press(s, 'Home')
    expect(s.getAttribute('aria-valuenow')).toBe('1')
    expect(s.getAttribute('aria-valuetext')).toMatch(/28.*Claude Code 1/)
    expect(t.querySelector('[role=option]')).toBeNull()
  })
})

describe('an area chart', () => {
  it('sums only the values a point has', () => {
    const two = [...series, { key: 'b', label: 'Codex', color: 'blue' }]
    const t = render(AreaChart, { dates, values: [{ a: 1, b: 1 }, { a: 2, b: NaN }, { a: 3, b: 1 }], series: two, format: String, ariaLabel: 'Trend' })
    const s = t.querySelector('svg[role=slider]')!
    press(s, 'End')
    press(s, 'ArrowLeft')
    expect(s.getAttribute('aria-valuetext')).toMatch(/Codex —, Claude Code 2, Total 2$/)
    expect(t.querySelector('.tip-row.total b')?.textContent).toBe('2')
  })
})

describe('a histogram', () => {
  it('moves along the bars by keyboard and reads each one out', () => {
    const bars = [
      { key: 'a', label: '0–50K', value: 3 },
      { key: 'b', label: '50–100K', value: 5, detail: ['p90 80K'] },
    ]
    const t = render(Histogram, { bars, format: String, ariaLabel: 'Context' })
    const s = t.querySelector('svg[role=slider]')!
    press(s, 'End')
    expect(s.getAttribute('aria-valuetext')).toBe('50–100K: 5, p90 80K')
    press(s, 'ArrowLeft')
    expect(s.getAttribute('aria-valuenow')).toBe('1')
    expect(t.querySelector('.tip')?.textContent).toContain('0–50K')
  })
})

describe('a limit history chart', () => {
  const day = 864e5
  const to = Date.UTC(2026, 11, 1)
  const from = to - 28 * day
  const win = (start: number, end: number, resets: number): WindowRecord => ({
    start_ms: start,
    resets_at_ms: resets,
    end_ms: end,
    first_ms: start,
    last_ms: end,
    peak_pct: 40,
    peak_ms: start,
    readings: 3,
    full: false,
    full_at_ms: null,
    full_minutes: null,
    complete: true,
    in_progress: false,
    plan: null,
    local: { requests: 0, tokens: 0, cost_usd: 0, unpriced_requests: 0 },
  })

  it('leaves out a window that reset early before the range began', () => {
    const early = win(from - 5 * day, from - 4 * day, from + 2 * day)
    const t = render(WindowHistory, { windows: [early, win(to - 3 * day, to - 2 * day, to - 2 * day)], fromMs: from, toMs: to, ariaLabel: 'Weekly' })
    expect(t.querySelectorAll('path.bar')).toHaveLength(1)
    const s = t.querySelector('svg[role=slider]')!
    press(s, 'End')
    expect(s.getAttribute('aria-valuemax')).toBe('1')
    expect(s.getAttribute('aria-valuetext')).toMatch(/ to .*Highest: 40%/)
  })
})
