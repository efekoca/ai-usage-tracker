// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { Account, LimitView, Report, Settings } from './api'

const handlers = vi.hoisted(() => new Map<string, (payload: unknown) => void>())
const mocks = vi.hoisted(() => ({
  appInfo: vi.fn(),
  getSettings: vi.fn(),
  scanStatus: vi.fn(),
  updateStatus: vi.fn(),
  pendingView: vi.fn((_shown?: number): Promise<string | null> => Promise.resolve(null)),
  report: vi.fn(),
  limits: vi.fn(),
  accounts: vi.fn(),
  saveSettings: vi.fn(),
}))
vi.mock('./api', () => ({
  api: mocks,
  on: (event: string, cb: (payload: unknown) => void) => {
    handlers.set(event, cb)
    return Promise.resolve(() => {})
  },
}))

const { app, back, goBack, hoverOn, init, inkOn, navigate, readableShare, refresh, restartCount, saveSettings, setFilter, setPeriod } = await import('./store.svelte')

afterEach(() => {
  vi.useRealTimers()
})

describe('the app state', () => {
  it('forgets the filter and the loaded data when "Delete all data" sends the app back to onboarding', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval'] })
    const settings = { onboarded: true, theme: 'system', accent: 'blue', language: 'en', currency: 'USD', fx_rate: 1 } as unknown as Settings
    mocks.appInfo.mockResolvedValue({ supports_mica: false, accent_color: null })
    mocks.getSettings.mockResolvedValue(settings)
    mocks.scanStatus.mockResolvedValue({ running: false })
    mocks.updateStatus.mockResolvedValue(null)
    mocks.report.mockResolvedValue({ hourly: [], range: { from_ms: 0, to_ms: 0 } } as unknown as Report)
    mocks.limits.mockResolvedValue([{ provider: 'anthropic' }] as unknown as LimitView[])
    mocks.accounts.mockResolvedValue([{ provider: 'openai', id: 'a1' }] as unknown as Account[])
    await init()
    setFilter({ projects: [3] })
    app.openSession = 'claude_code s1'
    await vi.waitFor(() => expect(mocks.report).toHaveBeenCalledTimes(2))
    expect(app.report).not.toBeNull()

    const before = restartCount()
    handlers.get('settings-changed')!({ ...settings, onboarded: false })
    expect(restartCount(), 'a price draft kept across pages is read again').toBe(before + 1)
    expect(app.filter).toEqual({})
    expect(app.report).toBeNull()
    expect(app.limits).toEqual([])
    expect(app.accounts).toEqual([])
    expect(app.openSession).toBeNull()
  })

  it('opens a page asked for while the window was still loading', async () => {
    const settings = { onboarded: false, theme: 'system', accent: 'blue', language: 'en', currency: 'USD', fx_rate: 1 } as unknown as Settings
    mocks.appInfo.mockResolvedValue({ supports_mica: false, accent_color: null })
    mocks.getSettings.mockResolvedValue(settings)
    mocks.scanStatus.mockResolvedValue({ running: false })
    mocks.updateStatus.mockResolvedValue(null)
    mocks.pendingView.mockResolvedValueOnce('limits')
    app.view = 'overview'
    await init()
    expect(app.view).toBe('limits')
  })

  it('keeps a page asked for while the waiting one was still on its way', async () => {
    const settings = { onboarded: false, theme: 'system', accent: 'blue', language: 'en', currency: 'USD', fx_rate: 1 } as unknown as Settings
    mocks.appInfo.mockResolvedValue({ supports_mica: false, accent_color: null })
    mocks.getSettings.mockResolvedValue(settings)
    mocks.scanStatus.mockResolvedValue({ running: false })
    mocks.updateStatus.mockResolvedValue(null)
    let answer: (v: string | null) => void = () => {}
    mocks.pendingView.mockReturnValueOnce(new Promise<string | null>((r) => (answer = r)))
    app.view = 'overview'
    const started = init()
    await vi.waitFor(() => expect(mocks.pendingView).toHaveBeenCalled())
    handlers.get('navigate')!({ view: 'settings:pricing', id: 2 })
    answer('limits')
    await started
    expect(app.view).toBe('settings')
  })

  it('clears a page an event brought, so a reload of the window does not open it again', async () => {
    mocks.pendingView.mockClear()
    handlers.get('navigate')!({ view: 'limits', id: 7 })
    expect(app.view).toBe('limits')
    // by its number, so a newer page asked for meanwhile stays
    expect(mocks.pendingView.mock.calls).toEqual([[7]])
  })

  it('does not bring back data a refresh asked for before "Delete all data"', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval'] })
    const settings = { onboarded: true, theme: 'system', accent: 'blue', language: 'en', currency: 'USD', fx_rate: 1 } as unknown as Settings
    handlers.get('settings-changed')!(settings)
    let answer: (r: Report) => void = () => {}
    mocks.report.mockReturnValueOnce(new Promise<Report>((r) => (answer = r)))
    const asked = refresh()
    handlers.get('settings-changed')!({ ...settings, onboarded: false })
    answer({ hourly: [], range: { from_ms: 0, to_ms: 0 } } as unknown as Report)
    await asked
    expect(app.report).toBeNull()
    expect(app.limits).toEqual([])
  })

  it('stays on onboarding when a settings save sent before "Delete all data" answers after it', async () => {
    const settings = { onboarded: true, theme: 'system', accent: 'blue', language: 'en', currency: 'USD', fx_rate: 1 } as unknown as Settings
    handlers.get('settings-changed')!(settings)
    let answer: (s: Settings) => void = () => {}
    mocks.saveSettings.mockReturnValueOnce(new Promise<Settings>((r) => (answer = r)))
    const saved = saveSettings({ theme: 'dark' })
    await vi.waitFor(() => expect(mocks.saveSettings).toHaveBeenCalled())
    handlers.get('settings-changed')!({ ...settings, onboarded: false })
    answer({ ...settings, theme: 'dark' } as Settings)
    await saved
    expect(app.settings?.onboarded).toBe(false)
  })

  it('does not show the last wipe\'s leftover folders on a later setup', () => {
    const settings = { onboarded: false, theme: 'system', accent: 'blue', language: 'en', currency: 'USD', fx_rate: 1 } as unknown as Settings
    handlers.get('settings-changed')!(settings)
    app.wipeLeft = ['/data/handoff']
    handlers.get('settings-changed')!({ ...settings, onboarded: true })
    expect(app.wipeLeft).toEqual([])
  })

  it('refreshes during a steady stream of changes', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'Date'] })
    handlers.get('settings-changed')!({ onboarded: true, theme: 'system', accent: 'blue', language: 'en', currency: 'USD', fx_rate: 1 } as unknown as Settings)
    setPeriod({ kind: 'all' })
    mocks.report.mockClear()
    await vi.advanceTimersByTimeAsync(20_000)
    mocks.report.mockClear()
    for (let i = 0; i < 80; i++) {
      handlers.get('data-changed')!(undefined)
      await vi.advanceTimersByTimeAsync(200)
    }
    expect(mocks.report).toHaveBeenCalled()
  })
})

describe('moving between pages', () => {
  it('keeps the page a link left for the way back, and a sidebar click forgets it', () => {
    app.view = 'overview'
    navigate('settings:pricing', { from: true })
    expect(app.view).toBe('settings')
    expect(back.trail.map((x) => x.view)).toEqual(['overview'])
    goBack()
    expect(app.view).toBe('overview')
    expect(back.trail).toEqual([])
    navigate('limits:plans', { from: true })
    expect([app.view, app.limitsTab]).toEqual(['limits', 'plans'])
    navigate('limits:history')
    expect(app.limitsTab).toBe('history')
    navigate('limits:plans-budget')
    expect(app.limitsTab).toBe('plans')
    navigate('limits')
    expect(app.limitsTab).toBe('current')
    navigate('settings:cache')
    expect([app.view, app.settingsTab]).toEqual(['settings', 'appearance'])
    navigate('settings:notify-thresholds')
    expect(app.settingsTab).toBe('notify')
    navigate('settings:privacy')
    expect(app.settingsTab).toBe('data')
    navigate('settings:updates')
    expect(app.settingsTab).toBe('about')
    navigate('settings:widget')
    expect([app.view, app.widgetTab]).toEqual(['widget', 'widget'])
    navigate('menubar')
    expect([app.view, app.widgetTab]).toEqual(['widget', 'menubar'])
    navigate('settings:hotkey')
    expect([app.view, app.widgetTab]).toEqual(['widget', 'widget'])
    navigate('automations:resume', { from: true })
    expect(app.view).toBe('automations')
    navigate('daily')
    expect([app.view, app.usageTab]).toEqual(['usage', 'time'])
    expect(back.trail).toEqual([])
    navigate('breakdown', { from: true })
    expect([app.view, app.usageTab]).toEqual(['usage', 'models'])
    navigate('projects')
    expect([app.view, app.usageTab]).toEqual(['usage', 'projects'])
    navigate('efficiency')
    expect([app.view, app.efficiencyTab]).toEqual(['efficiency', 'cache'])
    navigate('tips')
    expect([app.view, app.efficiencyTab]).toEqual(['efficiency', 'tips'])
    navigate('cache')
    expect([app.view, app.efficiencyTab]).toEqual(['efficiency', 'cache'])
    navigate('context')
    expect([app.view, app.efficiencyTab]).toEqual(['efficiency', 'context'])
    navigate('experiments')
    expect([app.view, app.efficiencyTab]).toEqual(['efficiency', 'experiments'])
    navigate('turns')
    expect([app.view, app.sessionsTab]).toEqual(['sessions', 'turns'])
    navigate('sessions')
    expect([app.view, app.sessionsTab]).toEqual(['sessions', 'list'])
    navigate('cards')
    expect([app.view, app.shareTab]).toEqual(['share', 'cards'])
    navigate('settings:report')
    expect([app.view, app.shareTab]).toEqual(['share', 'pdf'])
    navigate('export')
    expect([app.view, app.shareTab]).toEqual(['share', 'export'])
  })

  it('ignores a page it does not know', () => {
    app.view = 'overview'
    navigate('nowhere:pricing', { from: true })
    expect(app.view).toBe('overview')
    expect(back.trail).toEqual([])
  })

  it('goes back step by step, to the tab each link left, also within one page', () => {
    navigate('usage')
    navigate('projects')
    expect([app.view, app.usageTab]).toEqual(['usage', 'projects'])
    navigate('overview', { from: true })
    navigate('limits', { from: true })
    navigate('limits:plans', { from: true })
    expect(back.trail.map((x) => [x.view, x.tab])).toEqual([
      ['usage', 'projects'],
      ['overview', ''],
      ['limits', 'current'],
    ])
    goBack()
    expect([app.view, app.limitsTab]).toEqual(['limits', 'current'])
    goBack()
    expect(app.view).toBe('overview')
    app.usageTab = 'time'
    goBack()
    expect([app.view, app.usageTab]).toEqual(['usage', 'projects'])
    expect(back.trail).toEqual([])
  })

  it('opens the second card of a settings tab that a link names', () => {
    navigate('settings:notify')
    expect(app.settingsTab).toBe('notify')
    navigate('settings:data')
    expect(app.settingsTab).toBe('data')
    navigate('settings:about')
    expect(app.settingsTab).toBe('about')
  })
})

describe('a new day', () => {
  it('moves a range picked as "last week" or "last month" on, and leaves a typed one alone', async () => {
    const { lastMonthRange, lastWeekRange } = await import('./periods')
    const { localDate } = await import('./i18n.svelte')
    const today = localDate()
    mocks.report.mockResolvedValue({ hourly: [], range: { from_ms: 0, to_ms: 0 } } as unknown as Report)

    app.today = '2026-01-07'
    setPeriod({ kind: 'custom', ...lastWeekRange('2026-01-07') }, 'lastWeek')
    window.dispatchEvent(new Event('focus'))
    expect(app.today).toBe(today)
    expect(app.period).toEqual({ kind: 'custom', ...lastWeekRange(today) })

    app.today = '2026-01-07'
    setPeriod({ kind: 'custom', ...lastMonthRange('2026-01-07') }, 'lastMonth')
    window.dispatchEvent(new Event('focus'))
    expect(app.period).toEqual({ kind: 'custom', ...lastMonthRange(today) })

    // typed in, even when it happens to be the week before, it stays where it was put
    app.today = '2026-01-07'
    setPeriod({ kind: 'custom', ...lastWeekRange('2026-01-07') })
    window.dispatchEvent(new Event('focus'))
    expect(app.period).toEqual({ kind: 'custom', ...lastWeekRange('2026-01-07') })
  })

  it('shows a new report while the limits are still being read, and drops an old one that cannot be read again', async () => {
    let limitsDone: (l: LimitView[]) => void = () => {}
    mocks.limits.mockImplementation(() => new Promise<LimitView[]>((res) => (limitsDone = res)))
    mocks.accounts.mockResolvedValue([])
    mocks.report.mockResolvedValue({ hourly: [], range: { from_ms: 0, to_ms: 0 }, totals: { events: 7 } } as unknown as Report)
    setPeriod({ kind: 'days7' })
    await vi.waitFor(() => expect((app.report as unknown as { totals: { events: number } } | null)?.totals.events).toBe(7))
    expect(app.loading).toBe(true)
    limitsDone([])
    await vi.waitFor(() => expect(app.loading).toBe(false))

    mocks.limits.mockResolvedValue([])
    mocks.report.mockRejectedValue('busy')
    setPeriod({ kind: 'month1' })
    await vi.waitFor(() => expect(app.loading).toBe(false))
    expect(app.report).toBeNull()
    expect(app.error).toBe('busy')
  })

  it('takes the figures of the last period down when the new period\'s report is slow, and not when it comes quickly', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    mocks.limits.mockResolvedValue([])
    mocks.accounts.mockResolvedValue([])
    const report = (events: number) => ({ hourly: [], range: { from_ms: 0, to_ms: 0 }, totals: { events } }) as unknown as Report
    const events = () => (app.report as unknown as { totals: { events: number } } | null)?.totals.events
    mocks.report.mockResolvedValue(report(1))
    setPeriod({ kind: 'days7' })
    await vi.advanceTimersByTimeAsync(0)
    expect([events(), app.stale]).toEqual([1, false])

    let answer: (r: Report) => void = () => {}
    mocks.report.mockReturnValueOnce(new Promise<Report>((r) => (answer = r)))
    setPeriod({ kind: 'today' })
    await vi.advanceTimersByTimeAsync(100)
    expect([events(), app.stale], 'the old figures stay a moment, marked as old').toEqual([1, true])
    await vi.advanceTimersByTimeAsync(400)
    expect([app.report, app.stale]).toEqual([null, false])
    answer(report(2))
    await vi.advanceTimersByTimeAsync(0)
    expect(events()).toBe(2)

    mocks.report.mockResolvedValueOnce(report(3))
    setPeriod({ kind: 'days7' })
    await vi.advanceTimersByTimeAsync(0)
    expect([events(), app.stale], 'a quick answer replaces them at once').toEqual([3, false])
  })

  it('keeps a system accent readable as text in both themes', () => {
    const light = (c: string) => readableShare(c, '#0e1220', '#e9eaee', 85)
    const dark = (c: string) => readableShare(c, '#ffffff', '#2b2f3a', 70)
    expect([light('#2f6feb'), dark('#2f6feb')], 'the default blue is left as it is').toEqual([85, 70])
    // macOS yellow and Windows' dark blue
    expect(light('#ffc600')).toBeLessThan(85)
    expect(dark('#003e92')).toBeLessThan(70)
    // a button's label on the color itself: the near-black misses 4.5:1 on mid grey, pure black does not
    expect([inkOn('#2f6feb'), inkOn('#ffcc00'), inkOn('#777777')]).toEqual(['#ffffff', '#0b0b0b', '#000000'])
  })

  it('keeps an accent button readable under the pointer', () => {
    const lin = (c: number) => (c / 255 <= 0.03928 ? c / 255 / 12.92 : ((c / 255 + 0.055) / 1.055) ** 2.4)
    const lum = (hex: string) => [1, 3, 5].map((i) => lin(parseInt(hex.slice(i, i + 2), 16))).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0)
    const ratio = (a: string, b: string) => {
      const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p)
      return (x + 0.05) / (y + 0.05)
    }
    for (const c of ['#2f6feb', '#767676', '#777777', '#2270b8', '#ffcc00', '#34c759']) {
      const ink = inkOn(c)
      expect(ratio(ink, hoverOn(c)), c).toBeGreaterThan(ratio(ink, c))
      expect(ratio(ink, hoverOn(c)), c).toBeGreaterThanOrEqual(4.5)
    }
    expect(hoverOn('#2f6feb'), 'as the CSS default mixes it').toBe('#2a64d4')
  })
})
