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

  it('supports min-max scaling, zoom controls, and omits controls when non-interactive', () => {
    const sixDates = ['2026-11-25', '2026-11-26', '2026-11-27', '2026-11-28', '2026-11-29', '2026-11-30']
    const sixVals = [{ a: 90 }, { a: 92 }, { a: 94 }, { a: 96 }, { a: 98 }, { a: 100 }]
    const t = render(Columns, { dates: sixDates, values: sixVals, series, format: String, ariaLabel: 'Days' })
    const yLabels = () => [...t.querySelectorAll('text.axis[x="-8"]')].map((e) => e.textContent)
    expect(yLabels()[0]).toBe('0')

    const fitBtn = [...t.querySelectorAll('.ctrls button')].find((b) => b.textContent?.trim() === 'Min–Max') as HTMLButtonElement
    fitBtn.click()
    flushSync()
    expect(Number(yLabels()[0])).toBeGreaterThan(80)

    const zoomIn = t.querySelector<HTMLButtonElement>('button[aria-label="Zoom in"]')!
    zoomIn.click()
    flushSync()
    const reset = t.querySelector<HTMLButtonElement>('button[aria-label="Reset"]')
    expect(reset).not.toBeNull()
    expect(t.querySelectorAll('g.col').length).toBeLessThan(6)

    reset!.click()
    flushSync()
    expect(t.querySelector('button[aria-label="Reset"]')).toBeNull()
    expect(t.querySelectorAll('g.col')).toHaveLength(6)

    const staticChart = render(Columns, { dates: sixDates, values: sixVals, series, format: String, ariaLabel: 'PDF', interactive: false })
    expect(staticChart.querySelector('.ctrls')).toBeNull()
  })

  it('distinguishes click selection from brush zoom and aborts brush on pointercancel', () => {
    const sixDates = ['2026-11-25', '2026-11-26', '2026-11-27', '2026-11-28', '2026-11-29', '2026-11-30']
    const sixVals = [{ a: 10 }, { a: 20 }, { a: 30 }, { a: 40 }, { a: 50 }, { a: 60 }]
    const onselect = vi.fn()
    const t = render(Columns, { dates: sixDates, values: sixVals, series, format: String, ariaLabel: 'Days', onselect })
    const hit = t.querySelector<SVGRectElement>('rect.hit')!
    vi.spyOn(hit, 'getBoundingClientRect').mockReturnValue({ left: 100, top: 0, width: 600, height: 150, right: 700, bottom: 150, x: 100, y: 0, toJSON: () => ({}) })

    // Plain click selects the bar under pointer
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 1, clientX: 150, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 1, clientX: 150, bubbles: true }))
    flushSync()
    expect(onselect).toHaveBeenCalledTimes(1)
    expect(onselect).toHaveBeenCalledWith('2026-11-25')

    // Drag-brush zooms in and never fires onselect
    onselect.mockClear()
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 2, clientX: 200, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 2, clientX: 500, bubbles: true }))
    flushSync()
    expect(t.querySelector('rect.brush')).not.toBeNull()
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 2, clientX: 500, bubbles: true }))
    flushSync()
    expect(onselect).not.toHaveBeenCalled()
    expect(t.querySelector('button[aria-label="Reset"]')).not.toBeNull()

    // Reset, then test pointercancel mid-brush does not zoom
    t.querySelector<HTMLButtonElement>('button[aria-label="Reset"]')!.click()
    flushSync()
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 3, clientX: 200, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 3, clientX: 500, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointercancel', { button: 0, pointerId: 3, clientX: 500, bubbles: true }))
    flushSync()
    expect(t.querySelector('rect.brush')).toBeNull()
    expect(t.querySelector('button[aria-label="Reset"]')).toBeNull()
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

  it('auto-scales tight hit-rate series by min-max, toggles back to zero, and zooms in and out', () => {
    const sevenDates = ['2026-12-14', '2026-12-15', '2026-12-16', '2026-12-17', '2026-12-18', '2026-12-19', '2026-12-20']
    const vals = [{ a: NaN }, { a: NaN }, { a: NaN }, { a: 98.4 }, { a: 98.1 }, { a: 99.0 }, { a: 98.8 }]
    const t = render(AreaChart, { dates: sevenDates, values: vals, series, format: (v: number) => `${v.toFixed(1)}%`, maxBound: 100, pct: true, ariaLabel: 'Daily hit rate' })
    const yLabels = () => [...t.querySelectorAll('text.axis[x="-8"]')].map((e) => e.textContent ?? '')
    // default Min–Max fit expands around 98–99% instead of 0–100%
    expect(yLabels().every((l) => !l.startsWith('0%'))).toBe(true)
    expect(yLabels().some((l) => l.includes('98'))).toBe(true)

    const zeroBtn = [...t.querySelectorAll('.ctrls button')].find((b) => b.textContent?.trim() === 'From 0') as HTMLButtonElement
    zeroBtn.click()
    flushSync()
    expect(yLabels()[0]).toBe('0%')
    expect(yLabels().at(-1)).toBe('100%')

    const s = t.querySelector('svg[role=slider]')!
    press(s, '+')
    expect(t.querySelector('button[aria-label="Reset"]')).not.toBeNull()
    press(s, '0')
    expect(t.querySelector('button[aria-label="Reset"]')).toBeNull()

    // Separate clip paths keep fills inside plot bounds while avoiding half-clipped 0%/100% strokes
    const clips = [...t.querySelectorAll('clipPath')]
    expect(clips.some((c) => c.id.endsWith('-area-clip'))).toBe(true)
    expect(clips.some((c) => c.id.endsWith('-line-clip'))).toBe(true)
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

  it('toggles Y axis to min-max scale and zooms in on the time range', () => {
    const w1 = { ...win(to - 10 * day, to - 9 * day, to - 9 * day), peak_pct: 72 }
    const w2 = { ...win(to - 2 * day, to - 1 * day, to - 1 * day), peak_pct: 84 }
    const t = render(WindowHistory, { windows: [w1, w2], fromMs: from, toMs: to, ariaLabel: 'Weekly' })
    const yLabels = () => [...t.querySelectorAll('text.axis[x="-6"]')].map((e) => e.textContent)
    expect(yLabels()).toEqual(['0%', '50%', '100%'])

    const fitBtn = [...t.querySelectorAll('.ctrls button')].find((b) => b.textContent?.trim() === 'Min–Max') as HTMLButtonElement
    fitBtn.click()
    flushSync()
    expect(yLabels()[0]).not.toBe('0%')

    const zoomIn = t.querySelector<HTMLButtonElement>('button[aria-label="Zoom in"]')!
    zoomIn.click()
    flushSync()
    expect(t.querySelector('button[aria-label="Reset"]')).not.toBeNull()
  })
})
