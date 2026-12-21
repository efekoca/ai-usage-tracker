// @vitest-environment happy-dom
import { flushSync, mount, unmount, type Component } from 'svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { WindowRecord } from '../../lib/api'
import AreaChart from './AreaChart.svelte'
import ChartNavigator from './ChartNavigator.svelte'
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
    hit.dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, clientX: 150, bubbles: true }))
    flushSync()
    expect(onselect).toHaveBeenCalledTimes(1)
    expect(onselect).toHaveBeenCalledWith('2026-11-25')

    // Drag-brush zooms in, shows active range badge + minimap navigator, and never fires onselect even if click follows
    onselect.mockClear()
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 2, clientX: 200, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 2, clientX: 500, bubbles: true }))
    flushSync()
    expect(t.querySelector('rect.brush')).not.toBeNull()
    expect(t.querySelector('.brush-tip')?.textContent).toMatch(/Nov 26.*Nov 28/)
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 2, clientX: 500, bubbles: true }))
    hit.dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, clientX: 500, bubbles: true }))
    flushSync()
    expect(onselect).not.toHaveBeenCalled()
    expect(t.querySelector('button[aria-label="Reset"]')).not.toBeNull()
    expect(t.querySelector('.ctrls .range')?.textContent).toContain('(3/6)')
    expect(t.querySelector('.nav .window')).not.toBeNull()

    // While zoomed in, clicking still selects a bar AND dragging still brush-zooms deeper
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 4, clientX: 250, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 4, clientX: 250, bubbles: true }))
    hit.dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, clientX: 250, bubbles: true }))
    flushSync()
    expect(onselect).toHaveBeenCalledTimes(1)

    // Second click of a double-click does not call onselect again and dblclick resets zoom
    onselect.mockClear()
    hit.dispatchEvent(new MouseEvent('click', { button: 0, detail: 2, clientX: 250, bubbles: true }))
    hit.dispatchEvent(new MouseEvent('dblclick', { button: 0, detail: 2, clientX: 250, bubbles: true }))
    flushSync()
    expect(onselect).not.toHaveBeenCalled()
    expect(t.querySelector('button[aria-label="Reset"]')).toBeNull()

    // Re-brush to 4 bars, then brush deeper inside the zoomed view
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 6, clientX: 200, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 6, clientX: 550, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 6, clientX: 550, bubbles: true }))
    flushSync()
    expect(t.querySelectorAll('g.col')).toHaveLength(4)

    onselect.mockClear()
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 5, clientX: 150, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 5, clientX: 350, bubbles: true }))
    flushSync()
    expect(t.querySelector('rect.brush')).not.toBeNull()
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 5, clientX: 350, bubbles: true }))
    flushSync()
    expect(onselect).not.toHaveBeenCalled()
    expect(t.querySelectorAll('g.col').length).toBeLessThan(4)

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

  it('captures pointer when non-zoomable and keeps zoomed viewport when focusing off-screen selection', () => {
    const capture = vi.fn()
    const two = render(Columns, { dates: ['2026-11-28', '2026-11-29'], values: [{ a: 1 }, { a: 2 }], series, format: String, ariaLabel: 'Short' })
    const hit2 = two.querySelector<SVGRectElement>('rect.hit')!
    hit2.setPointerCapture = capture
    hit2.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 9, clientX: 50, bubbles: true }))
    expect(capture).toHaveBeenCalledWith(9)
    hit2.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 9, clientX: 50, bubbles: true }))

    const sixDates = ['2026-11-25', '2026-11-26', '2026-11-27', '2026-11-28', '2026-11-29', '2026-11-30']
    const sixVals = [{ a: 10 }, { a: 20 }, { a: 30 }, { a: 40 }, { a: 50 }, { a: 60 }]
    const onselect = vi.fn()
    const t = render(Columns, { dates: sixDates, values: sixVals, series, format: String, ariaLabel: 'Days', selected: '2026-11-25', onselect })
    const hit = t.querySelector<SVGRectElement>('rect.hit')!
    vi.spyOn(hit, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 600, height: 150, right: 600, bottom: 150, x: 0, y: 0, toJSON: () => ({}) })
    // Brush onto last 3 days (selected day 2026-11-25 is now off-screen)
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 1, clientX: 310, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 1, clientX: 590, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 1, clientX: 590, bubbles: true }))
    flushSync()
    const before = t.querySelector('.ctrls .range')?.textContent
    const list = t.querySelector('svg[role=listbox]')!
    list.dispatchEvent(new FocusEvent('focus'))
    flushSync()
    expect(t.querySelector('.ctrls .range')?.textContent).toBe(before)
  })
})

describe('an area chart', () => {
  it('sums only the values a point has and sorts tooltip rows highest to lowest', () => {
    const three = [
      { key: 'ag', label: 'Antigravity', color: 'gold' },
      { key: 'cc', label: 'Claude Code', color: 'orange' },
      { key: 'cx', label: 'Codex', color: 'blue' },
    ]
    const t = render(AreaChart, {
      dates,
      values: [
        { ag: 10, cc: 5, cx: 1 },
        { ag: 2400, cc: 318, cx: 45 },
        { ag: NaN, cc: 2, cx: 10 },
      ],
      series: three,
      format: String,
      ariaLabel: 'Trend',
    })
    const s = t.querySelector('svg[role=slider]')!
    press(s, 'End')
    expect(s.getAttribute('aria-valuetext')).toMatch(/Codex 10, Claude Code 2, Antigravity —, Total 12$/)
    expect([...t.querySelectorAll('.tip-row:not(.total) span')].map((e) => e.textContent)).toEqual(['Codex', 'Claude Code', 'Antigravity'])
    expect(t.querySelector('.tip-row.total b')?.textContent).toBe('12')

    press(s, 'ArrowLeft')
    expect([...t.querySelectorAll('.tip-row:not(.total) span')].map((e) => e.textContent)).toEqual(['Antigravity', 'Claude Code', 'Codex'])
    expect(t.querySelector('.tip-row.total b')?.textContent).toBe('2763')
  })

  it('supports continuous timeAxis drill-down with timestamp ticks, bucket dots, and resolution badge', () => {
    const day = 86_400_000
    const h = 3_600_000
    const base = new Date(2026, 11, 15, 0, 0, 0, 0).getTime()
    const full: [number, number] = [base, base + 7 * day]
    const view: [number, number] = [base, base + 2 * day]
    const starts = Array.from({ length: 48 }, (_, i) => base + i * h)
    const ends = starts.map((s) => s + h)
    const values = starts.map((_, i) => ({ avg: i % 4 === 0 ? 120 + i : NaN, p90: i % 4 === 0 ? 220 + i : NaN }))
    const onview = vi.fn()
    const t = render(AreaChart, {
      dates: starts.map(String),
      values,
      series: [
        { key: 'avg', label: 'Average', color: 'teal' },
        { key: 'p90', label: 'p90', color: 'amber' },
      ],
      sum: false,
      format: String,
      ariaLabel: 'Daily context size',
      timeAxis: {
        full,
        view,
        resolution: '1h',
        starts,
        ends,
        overviewSeries: [100, 120, 140, 130, 150, 160, 170],
        onview,
      },
    })
    expect(t.querySelector('.ctrls .range')?.textContent).toContain('(1h)')
    expect(t.querySelector('.nav .window')).not.toBeNull()
    expect(t.querySelectorAll('circle').length).toBeGreaterThanOrEqual(24)

    const zoomIn = t.querySelector<HTMLButtonElement>('button[aria-label="Zoom in"]')!
    zoomIn.click()
    flushSync()
    expect(onview).toHaveBeenCalledTimes(1)
    const [nextRange, immediate] = onview.mock.calls[0]
    expect(immediate).toBe(true)
    expect(nextRange[1] - nextRange[0]).toBeLessThan(2 * day)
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
    // Zooming focuses on the data-bearing dates (Dec 17–20) and shows the exact range badge + minimap
    expect(t.querySelector('.ctrls .range')?.textContent).toMatch(/Dec.*–.*Dec.*\(\d+\/7\)/)
    expect(t.querySelector('.nav .window')).not.toBeNull()

    // Clicking a point while zoomed pins it so the tooltip stays visible after pointer leave
    const hit = t.querySelector<SVGRectElement>('rect.hit')!
    vi.spyOn(hit, 'getBoundingClientRect').mockReturnValue({ left: 100, top: 0, width: 500, height: 150, right: 600, bottom: 150, x: 100, y: 0, toJSON: () => ({}) })
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 1, clientX: 350, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 1, clientX: 350, bubbles: true }))
    hit.dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, clientX: 350, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointerleave', { pointerId: 1, bubbles: true }))
    flushSync()
    expect(t.querySelector('.tip.pinned')).not.toBeNull()

    // Tiny horizontal trackpad delta does not jump a whole day immediately
    const beforeRange = t.querySelector('.ctrls .range')?.textContent
    hit.dispatchEvent(new WheelEvent('wheel', { deltaX: 2, deltaY: 0, bubbles: true, cancelable: true }))
    flushSync()
    expect(t.querySelector('.ctrls .range')?.textContent).toBe(beforeRange)

    // Dragging inside the zoomed view still brush-selects a tighter slice
    hit.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 2, clientX: 200, bubbles: true }))
    hit.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 2, clientX: 450, bubbles: true }))
    flushSync()
    expect(t.querySelector('.brush-tip')).not.toBeNull()
    hit.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 2, clientX: 450, bubbles: true }))
    flushSync()

    // Double-click resets zoom and restores the prior pinned state rather than leaving an unwanted pin
    hit.dispatchEvent(new MouseEvent('click', { button: 0, detail: 1, clientX: 350, bubbles: true }))
    hit.dispatchEvent(new MouseEvent('click', { button: 0, detail: 2, clientX: 350, bubbles: true }))
    hit.dispatchEvent(new MouseEvent('dblclick', { button: 0, detail: 2, clientX: 350, bubbles: true }))
    flushSync()
    expect(t.querySelector('button[aria-label="Reset"]')).toBeNull()
    expect(t.querySelector('.nav')).toBeNull()

    // Separate clip paths keep lines strictly inside x=[0, iw] while giving isolated dots margin
    const clips = [...t.querySelectorAll('clipPath')]
    expect(clips.some((c) => c.id.endsWith('-area-clip'))).toBe(true)
    const lineClip = clips.find((c) => c.id.endsWith('-line-clip'))
    expect(lineClip?.querySelector('rect')?.getAttribute('x')).toBe('0')
    expect(clips.some((c) => c.id.endsWith('-dot-clip'))).toBe(true)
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
    expect(t.querySelector('.ctrls .range')?.textContent).toContain('–')
    expect(t.querySelector('.nav .window')).not.toBeNull()
  })
})

describe('a chart navigator minimap', () => {
  it('pans, resizes, clicks to jump, and resets via keyboard', () => {
    const onchange = vi.fn()
    const onreset = vi.fn()
    const t = render(ChartNavigator, {
      full: [0, 10],
      view: [2, 6],
      minSpan: 2,
      discrete: true,
      kind: 'bars',
      series: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
      startLabel: 'Dec 1',
      endLabel: 'Dec 10',
      viewLabel: 'Dec 3 – Dec 6 (4/10)',
      onchange,
      onreset,
    })
    expect(t.querySelector('.caps .mid')?.textContent).toBe('Dec 3 – Dec 6 (4/10)')

    const track = t.querySelector<HTMLDivElement>('.track')!
    vi.spyOn(track, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 200, height: 22, right: 200, bottom: 22, x: 0, y: 0, toJSON: () => ({}) })

    // Click near the right end of the track to jump there
    track.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 1, clientX: 180, bubbles: true }))
    track.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 1, clientX: 180, bubbles: true }))
    expect(onchange).toHaveBeenLastCalledWith([6, 10])

    // Drag the right handle to widen the range (must fire onchange once per pointermove, not 3x via bubbling)
    onchange.mockClear()
    const rightHandle = t.querySelector<HTMLSpanElement>('.handle.right')!
    rightHandle.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 2, clientX: 120, bubbles: true }))
    rightHandle.dispatchEvent(new PointerEvent('pointermove', { button: 0, pointerId: 2, clientX: 160, bubbles: true }))
    rightHandle.dispatchEvent(new PointerEvent('pointerup', { button: 0, pointerId: 2, clientX: 160, bubbles: true }))
    expect(onchange).toHaveBeenCalledTimes(1)
    expect(onchange).toHaveBeenLastCalledWith([2, 8])

    // Keyboard pan and reset
    const win = t.querySelector<HTMLDivElement>('.window')!
    press(win, 'ArrowRight')
    expect(onchange).toHaveBeenLastCalledWith([3, 7])
    press(win, '0')
    expect(onreset).toHaveBeenCalledTimes(1)
  })

  it('clamps narrow right-edge windows inside 100% so handles stay reachable', () => {
    const t = render(ChartNavigator, {
      full: [0, 100],
      view: [99, 100],
      minSpan: 1,
      discrete: true,
      onchange: vi.fn(),
    })
    const win = t.querySelector<HTMLDivElement>('.window')!
    const left = parseFloat(win.style.left)
    const width = parseFloat(win.style.width)
    expect(left + width).toBeLessThanOrEqual(100.001)
    expect(width).toBeGreaterThanOrEqual(6)
  })
})
