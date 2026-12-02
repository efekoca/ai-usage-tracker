import { tick } from 'svelte'
import { api, on, type Account, type AppInfo, type Filter, type LimitView, type Period, type Provider, type Report, type ScanStatus, type Settings, type UpdateStatus } from './api'
import { i18n, localDate, named, resolveLang, t } from './i18n.svelte'
import { scrollPageBack, scrollPageTo } from './scroll'
import { lastMonthRange, lastWeekRange } from './periods'

const VIEWS = ['overview', 'limits', 'usage', 'sessions', 'efficiency', 'share', 'automations', 'sources', 'widget', 'settings'] as const
export type View = (typeof VIEWS)[number]
export type LimitsTab = 'current' | 'history' | 'plans'
export type UsageTab = 'time' | 'models' | 'projects'
export type EfficiencyTab = 'cache' | 'context' | 'experiments' | 'tips'
export type SessionsTab = 'list' | 'turns'
export type ShareTab = 'cards' | 'pdf' | 'export'
export type WidgetTab = 'widget' | 'menubar'
export type SettingsTab = 'general' | 'appearance' | 'notify' | 'pricing' | 'data' | 'about'

export const app = $state({
  ready: false,
  info: null as AppInfo | null,
  settings: null as Settings | null,
  view: 'overview' as View,
  period: { kind: 'days7' } as Period,
  /** "Last week" or "Last month" when the range was picked as one, so midnight moves it on; a range typed in stays. */
  periodPreset: null as 'lastWeek' | 'lastMonth' | null,
  filter: {} as Filter,
  report: null as Report | null,
  /** The report shown was read for another period or filter, and the new one is on its way. */
  stale: false,
  limits: [] as LimitView[],
  /** Codex and Claude accounts; a provider has none while it has only one, and then nothing about accounts shows. */
  accounts: [] as Account[],
  loading: false,
  error: '',
  scan: null as ScanStatus | null,
  update: null as UpdateStatus | null,
  limitsTab: 'current' as LimitsTab,
  usageTab: 'time' as UsageTab,
  efficiencyTab: 'cache' as EfficiencyTab,
  sessionsTab: 'list' as SessionsTab,
  shareTab: 'cards' as ShareTab,
  widgetTab: 'widget' as WidgetTab,
  settingsTab: 'general' as SettingsTab,
  /** A session the Sessions page opens once it loads (`tool` + `session_id`), set from the command palette. */
  openSession: null as string | null,
  /** Folders "Delete all data" could not empty, for the first setup to name. */
  wipeLeft: [] as string[],
  /** Shows a brief first-run hint card right after setup finishes. */
  justOnboarded: false,
  /** bumps whenever backend data changes, so views can refetch their own data */
  tick: 0,
  /** The local date (YYYY-MM-DD); it moves on at midnight, so "today" and the periods do too. */
  today: localDate(),
})

/** A page and tab a link inside the app left, with where it was scrolled to. */
export type Trip = { view: View; tab: string; top: number }
/** The pages links inside the app came from, newest last, so each can offer the way back in turn. */
export const back = $state({ trail: [] as Trip[] })

const TABS: Partial<Record<View, 'limitsTab' | 'usageTab' | 'efficiencyTab' | 'sessionsTab' | 'shareTab' | 'widgetTab' | 'settingsTab'>> = {
  limits: 'limitsTab',
  usage: 'usageTab',
  efficiency: 'efficiencyTab',
  sessions: 'sessionsTab',
  share: 'shareTab',
  widget: 'widgetTab',
  settings: 'settingsTab',
}
/** The tab a page is on; '' for a page without tabs. */
export const tabOf = (view: View): string => {
  const key = TABS[view]
  return key ? app[key] : ''
}

const pageEl = () => document.querySelector<HTMLElement>('main.content > .page')

/**
 * Opens a page, or one part of it as `view:part`; that part's element has the id `view-part`.
 * `from` marks a link inside a page: the page it leaves is kept for the way back.
 */
const SETTINGS_TABS: Record<string, SettingsTab> = {
  general: 'general',
  budget: 'general',
  appearance: 'appearance',
  cache: 'appearance',
  notify: 'notify',
  pricing: 'pricing',
  data: 'data',
  privacy: 'data',
  report: 'data',
  about: 'about',
  updates: 'about',
}

const VIEW_ALIASES: Record<string, [View, string?]> = {
  daily: ['usage', 'time'],
  breakdown: ['usage', 'models'],
  projects: ['usage', 'projects'],
  tips: ['efficiency', 'tips'],
  cache: ['efficiency', 'cache'],
  context: ['efficiency', 'context'],
  experiments: ['efficiency', 'experiments'],
  turns: ['sessions', 'turns'],
  cards: ['share', 'cards'],
  report: ['share', 'pdf'],
  export: ['share', 'export'],
  menubar: ['widget', 'menubar'],
}

export function navigate(target: string, { from = false } = {}) {
  const trip: Trip = { view: app.view, tab: tabOf(app.view), top: pageEl()?.scrollTop ?? 0 }
  if (!open(target, from)) return
  // a link to another page, or to another tab of the same one, leaves a way back; the sidebar and the tray do not
  if (!from) back.trail = []
  else if (trip.view !== app.view || trip.tab !== tabOf(app.view)) back.trail = [...back.trail.slice(-9), trip]
}

function open(target: string, from: boolean): boolean {
  const [rawView, rawPart] = target.split(':')
  const alias = VIEW_ALIASES[rawView]
  const settingsShare = rawView === 'settings' && rawPart === 'report'
  const view = settingsShare ? 'share' : rawView === 'settings' && (rawPart === 'widget' || rawPart === 'hotkey') ? 'widget' : (alias?.[0] ?? rawView)
  const part = settingsShare ? 'pdf' : (rawPart ?? alias?.[1])
  if (!(VIEWS as readonly string[]).includes(view)) return false
  // a part still looked for from an earlier link gives way to this one
  revealing++
  const same = view === app.view
  app.view = view as View
  const done = () => {
    // a link to another tab of the page that is open starts that tab at its top, as a new page would
    if (same && part) pageEl()?.scrollTo({ top: 0 })
    if (from) focusHeading()
    return true
  }
  // the Limits page opens on its limits; a part lives on one of its tabs ("plans-budget" on "plans", and "plans" is that tab's plan picker)
  if (view === 'limits') {
    const tab = part?.split('-')[0] ?? 'current'
    app.limitsTab = tab === 'history' || tab === 'plans' ? tab : 'current'
    if (!part || part === 'current' || part === 'history') return done()
  }
  if (view === 'usage') {
    const tab = part?.split('-')[0] ?? 'time'
    app.usageTab = tab === 'models' || tab === 'projects' ? tab : 'time'
    if (!part || part === 'time' || part === 'models' || part === 'projects') return done()
  }
  if (view === 'efficiency') {
    const tab = part?.split('-')[0] ?? 'cache'
    app.efficiencyTab = tab === 'tips' || tab === 'context' || tab === 'experiments' ? tab : 'cache'
    if (!part || part === 'cache' || part === 'context' || part === 'experiments' || part === 'tips') return done()
  }
  if (view === 'sessions') {
    const tab = part?.split('-')[0] ?? 'list'
    app.sessionsTab = tab === 'turns' ? 'turns' : 'list'
    if (!part || part === 'list' || part === 'turns') return done()
  }
  if (view === 'share') {
    const tab = part?.split('-')[0] ?? 'cards'
    app.shareTab = tab === 'pdf' || tab === 'export' ? tab : 'cards'
    if (!part || part === 'cards' || part === 'pdf' || part === 'export') return done()
  }
  if (view === 'settings') {
    const head = part?.split('-')[0] ?? 'general'
    app.settingsTab = SETTINGS_TABS[head] ?? 'general'
    // these tabs start with the card they are named after; "notify", "data" and "about" name the card under the first
    if (!part || part === 'general' || part === 'appearance' || part === 'pricing') return done()
  }
  if (view === 'widget') {
    const tab = part?.split('-')[0] ?? 'widget'
    app.widgetTab = tab === 'menubar' ? 'menubar' : 'widget'
    if (part === 'hotkey') reveal('widget-hotkey')
    else if (!part || part === 'widget' || part === 'menubar') return done()
    else reveal(`${view}-${part}`)
    return true
  }
  if (part) reveal(`${view}-${part}`)
  else done()
  return true
}

function focusHeading() {
  tick().then(() => {
    if (typeof requestAnimationFrame !== 'function' || typeof document === 'undefined') return
    requestAnimationFrame(() => {
      if (typeof document === 'undefined') return
      const h = document.querySelector<HTMLElement>('.content h1')
      if (!h) return
      if (!h.hasAttribute('tabindex')) h.tabIndex = -1
      h.focus({ preventScroll: true })
    })
  })
}

/** A page's display label in the sidebar, header, and command palette. */
export const navLabel = (view: View) => t(view === 'widget' ? 'nav.widgetBar' : `nav.${view}`)

/** Back to the page and tab the newest link came from, scrolled where it was left. */
export function goBack() {
  const trip = back.trail.at(-1)
  if (!trip) return
  back.trail = back.trail.slice(0, -1)
  revealing++
  app.view = trip.view
  const key = TABS[trip.view]
  if (key) (app as unknown as Record<string, string>)[key] = trip.tab
  tick().then(() => requestAnimationFrame(() => scrollPageBack(trip.top)))
  // the back link goes with the trip, so the focus goes to the page's heading, as on the way there
  focusHeading()
}

/** Bumped by each move between pages, so a part still being looked for from an earlier link stops. */
let revealing = 0

// a part that waits for its data is looked for again for a while
function reveal(id: string, tries = 15, gen = revealing) {
  tick().then(() => {
    if (typeof requestAnimationFrame !== 'function' || typeof document === 'undefined') return
    requestAnimationFrame(() => {
      if (typeof document === 'undefined' || gen !== revealing) return
      const el = document.getElementById(id)
      if (!el) {
        if (tries > 0) setTimeout(() => reveal(id, tries - 1, gen), 100)
        return
      }
      // a part that folds (an automation card, a fold on Sources) opens for the link
      el.dispatchEvent(new CustomEvent('reveal'))
      scrollPageTo(() => document.getElementById(id))
      const heading = el.querySelector<HTMLElement>('h1, h2, h3') ?? el
      if (!heading.hasAttribute('tabindex')) heading.tabIndex = -1
      heading.focus({ preventScroll: true })
      // a part the page cannot bring to its top still shows which one was meant
      if (!matchMedia('(prefers-reduced-motion: reduce)').matches) {
        el.animate([{ boxShadow: '0 0 0 2px var(--accent)' }, { boxShadow: '0 0 0 2px transparent' }], { duration: 1800, delay: 300, easing: 'ease-in' })
      }
    })
  })
}

export function applyAppearance(s: Settings, info: AppInfo | null) {
  const root = document.documentElement
  if (s.theme === 'system') delete root.dataset.theme
  else root.dataset.theme = s.theme
  root.dataset.mica = String(!!info?.supports_mica && !root.classList.contains('widget'))
  if (s.accent === 'system' && /^#[0-9a-f]{6}$/i.test(info?.accent_color ?? '')) {
    const color = info!.accent_color!
    root.style.setProperty('--accent', color)
    root.style.setProperty('--accent-ink', inkOn(color))
    root.style.setProperty('--accent-hover', hoverOn(color))
    // a light system color (yellow, green) is darkened, a dark one lightened, until its text reads at
    // 4.5:1 on the surfaces it sits on, a row under the pointer (the darkest in light, the lightest in dark) included
    root.style.setProperty('--accent-share-light', `${readableShare(color, '#0e1220', '#e9eaee', 85)}%`)
    root.style.setProperty('--accent-share-dark', `${readableShare(color, '#ffffff', '#2b2f3a', 70)}%`)
  } else {
    for (const v of ['--accent', '--accent-ink', '--accent-hover', '--accent-share-light', '--accent-share-dark']) root.style.removeProperty(v)
  }
  i18n.lang = resolveLang(s.language)
  i18n.currency = s.currency || 'USD'
  i18n.fx = s.fx_rate || 1
  root.lang = i18n.lang
}

const rgb = (hex: string) => {
  const n = parseInt(hex.slice(1, 7), 16)
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255]
}
function luminance([r, g, b]: number[]): number {
  const lin = (c: number) => {
    const v = c / 255
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4
  }
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}
const contrast = (a: number[], b: number[]) => {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p)
  return (x + 0.05) / (y + 0.05)
}

/** The app's near-black or white text, whichever reads better on a hex background; pure black where neither reaches 4.5:1. */
export function inkOn(hex: string): string {
  const bg = rgb(hex)
  const best = ['#0b0b0b', '#ffffff'].map((c) => [c, contrast(rgb(c), bg)] as const).sort((x, y) => y[1] - x[1])[0]
  return best[1] >= 4.5 || contrast([0, 0, 0], bg) <= best[1] ? best[0] : '#000000'
}

/** An accent button under the pointer: a tenth of the way from its text's color, so the text only reads better. */
export function hoverOn(hex: string): string {
  const away = inkOn(hex) === '#ffffff' ? 0 : 255
  return `#${rgb(hex).map((c) => Math.round(c * 0.9 + away * 0.1).toString(16).padStart(2, '0')).join('')}`
}

/** The largest share of `accent`, at most `most` %, that mixed with `ink` (as CSS color-mix in srgb) reads at 4.5:1 on `bg`. */
export function readableShare(accent: string, ink: string, bg: string, most: number): number {
  const [a, k, b] = [rgb(accent), rgb(ink), rgb(bg)]
  for (let p = most; p > 0; p -= 5) {
    if (contrast(a.map((c, i) => (c * p + k[i] * (100 - p)) / 100), b) >= 4.5) return p
  }
  return 0
}

let refreshTimer: ReturnType<typeof setTimeout> | undefined
let refreshGen = 0
let refreshedAt = 0
/** New data not yet passed on through `app.tick`; a newer refresh that replaces this one passes it on. */
let fresh = false

export function refresh() {
  return reload(true)
}

/** The period and filter the shown report was read for. */
let reportScope = ''
/** How long a report read for another period or filter may stay up while the new one is read. */
const STALE_MS = 400

/** `data` is false when only the period or filter changed: views that read them reload on their own, so the tick stays. */
async function reload(data: boolean) {
  if (!app.settings?.onboarded) return
  if (data) fresh = true
  refreshedAt = Date.now()
  const gen = ++refreshGen
  app.loading = true
  // "today" is another day after midnight, so the scope holds the date too
  const scope = JSON.stringify([$state.snapshot(app.period), $state.snapshot(app.filter), app.today])
  const mine = () => gen === refreshGen
  // the figures of another period or filter stand under the new one only for a moment, so a quick answer does not flicker
  app.stale = reportScope !== scope && app.report !== null
  const stale = reportScope !== scope
    ? setTimeout(() => {
        if (mine() && reportScope !== scope) {
          app.report = null
          app.stale = false
        }
      }, STALE_MS)
    : undefined
  try {
    // each read lands as soon as it comes: a slow or failed limits read does not hold back the usage report
    const results = await Promise.allSettled([
      api.report($state.snapshot(app.period), $state.snapshot(app.filter)).then(
        (r) => {
          if (!mine()) return
          app.report = r
          app.stale = false
          reportScope = scope
        },
        (e) => {
          // the figures of another period or filter never stand under the new one
          if (mine() && reportScope !== scope) {
            app.report = null
            app.stale = false
          }
          throw e
        },
      ),
      api.limits().then((l) => {
        if (mine()) app.limits = l
      }),
      api.accounts().then((a) => {
        if (mine()) app.accounts = a
      }),
    ])
    if (!mine()) return
    const failed = results.find((x): x is PromiseRejectedResult => x.status === 'rejected')
    app.error = failed ? String(failed.reason) : ''
  } finally {
    clearTimeout(stale)
    if (gen === refreshGen) {
      app.loading = false
      if (fresh) app.tick++
      fresh = false
    }
  }
}

/** A period this long reads the whole archive again on every refresh. */
function longPeriod(p: Period): boolean {
  if (p.kind === 'custom') return Date.parse(p.to) - Date.parse(p.from) > 92 * 86_400_000
  return p.kind === 'months6' || p.kind === 'year1' || p.kind === 'all'
}

/** When the first change still waiting for a refresh came; 0 when none waits. */
let waitingSince = 0

/** While a tool writes, data changes every second or two; a long period then refreshes at most every 15 s. A steady
 * stream of changes still refreshes: at the latest a second after the first that waits, 15 s for a long period. */
export function refreshSoon() {
  clearTimeout(refreshTimer)
  const now = Date.now()
  waitingSince ||= now
  const long = longPeriod(app.period)
  const settled = long ? Math.max(now + 250, refreshedAt + 15_000) : now + 250
  const at = Math.min(settled, waitingSince + (long ? 15_000 : 1_000))
  refreshTimer = setTimeout(
    () => {
      waitingSince = 0
      refresh()
    },
    Math.max(0, at - now),
  )
}

/** Runs `load` and passes its result on only while the caller still wants it; returns the cancel. */
export function latest<T>(load: () => Promise<T>, done: (v: T) => void, fail?: (e: unknown) => void): () => void {
  let live = true
  load().then(
    (v) => live && done(v),
    (e) => live && fail?.(e),
  )
  return () => {
    live = false
  }
}

export type SettingsPatch = Partial<Settings> | ((s: Settings) => Partial<Settings>)
let saving: Promise<unknown> = Promise.resolve()
/** Bumped when "Delete all data" sends the app back to onboarding: a save answered after it is stale. */
let restarts = 0
/** How many times "Delete all data" started the app over, so a draft kept across pages knows it is gone. */
export const restartCount = () => restarts

/** One save at a time, each patch applied to the newest settings, so quick changes never undo each other. */
export function saveSettings(patch: SettingsPatch): Promise<void> {
  const run = async () => {
    if (!app.settings) return
    const cur = $state.snapshot(app.settings) as Settings
    const next = { ...cur, ...(typeof patch === 'function' ? patch(cur) : patch) } as Settings
    const at = restarts
    // only what this page changed is saved over what the tray or a shortcut changed meanwhile
    const saved = await api.saveSettings(next, cur)
    // a reply from before "Delete all data" would take the app back out of onboarding
    if (at !== restarts) return
    app.settings = saved
    applyAppearance(app.settings, app.info)
  }
  const p = saving.then(run)
  saving = p.catch(() => {})
  return p
}

export async function init() {
  const [info, settings] = await Promise.all([api.appInfo(), api.getSettings()])
  app.info = info
  app.settings = settings
  applyAppearance(settings, info)
  // the tray panel opens a new window straight on a page
  navigate(decodeURIComponent(location.hash.slice(1)))
  app.scan = await api.scanStatus()
  app.ready = true

  await on('data-changed', () => refreshSoon())
  await on<Settings>('settings-changed', (s) => {
    const wasOnboarded = app.settings?.onboarded
    app.settings = s
    applyAppearance(s, app.info)
    if (!wasOnboarded && s.onboarded) {
      // the notice about a wipe's leftovers belongs to that one setup
      app.wipeLeft = []
      refreshSoon()
    }
    // "Delete all data" starts over: project ids are handed out again, so a kept filter could name another project
    if (wasOnboarded && !s.onboarded) {
      // a refresh asked for before the data went must not bring it back, nor a settings reply
      refreshGen++
      restarts++
      clearTimeout(refreshTimer)
      waitingSince = 0
      fresh = false
      app.loading = false
      app.error = ''
      app.filter = {}
      app.report = null
      app.stale = false
      app.limits = []
      app.accounts = []
      app.openSession = null
      app.justOnboarded = false
      back.trail = []
    }
  })
  await on<{ done: number; total: number }>('scan-progress', (p) => {
    app.scan = { ...(app.scan ?? ({} as ScanStatus)), running: true, done: p.done, total: p.total }
  })
  await on<ScanStatus>('scan-finished', (s) => {
    app.scan = s
  })
  await on<UpdateStatus>('update-status', (u) => {
    app.update = u
  })
  // the tray menu and panel open pages in a window that is already open
  let asked = 0
  await on<{ view: string; id: number }>('navigate', ({ view, id }) => {
    asked++
    navigate(view)
    // the page is shown, so it is not kept for this window to open again should it reload; a newer one is
    void api.pendingView(id).catch(() => null)
  })
  // one asked for while this window was loading went out before the line above listened; a page
  // asked for since then is newer and stays
  const before = asked
  const waiting = await api.pendingView().catch(() => null)
  if (waiting && asked === before) navigate(waiting)
  app.update = await api.updateStatus().catch(() => null)
  // follow OS light/dark switches live
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => app.tick++)
  // a window left open overnight gets no new data to reload on
  const checkDay = () => {
    const d = localDate()
    if (d === app.today) return
    // "last week" and "last month" are kept as dates, so they move on with the day
    app.today = d
    if (app.periodPreset === 'lastWeek') app.period = { kind: 'custom', ...lastWeekRange(d) }
    else if (app.periodPreset === 'lastMonth') app.period = { kind: 'custom', ...lastMonthRange(d) }
    refresh()
  }
  // nor does a running day's hourly chart when a new hour starts
  const checkHour = () => {
    const last = app.report?.hourly.at(-1)
    if (!app.settings?.onboarded || !last || Date.now() >= (app.report?.range.to_ms ?? 0) || last.hour >= new Date().getHours()) return false
    reload(false)
    return true
  }
  const checkTime = () => {
    checkDay()
    return checkHour()
  }
  window.addEventListener('focus', checkTime)
  document.addEventListener('visibilitychange', () => document.visibilityState === 'visible' && checkTime())
  // limit states (reset/stale, countdowns) move with time
  setInterval(() => {
    if (checkTime() || !app.settings?.onboarded) return
    const gen = refreshGen
    api
      .limits()
      .then((l) => {
        if (gen === refreshGen) app.limits = l
      })
      .catch(() => {})
  }, 60_000)

  await refresh()
}

export function setPeriod(p: Period, preset: 'lastWeek' | 'lastMonth' | null = null) {
  app.period = p
  app.periodPreset = preset
  reload(false)
}

export function setFilter(f: Filter) {
  app.filter = f
  reload(false)
}

/** The account a provider's limit or series belongs to, named beside the provider; empty while that provider has one account. */
export function accountOf(v: { provider: Provider; account: string | null }): string {
  if (!app.accounts.some((a) => a.provider === v.provider)) return ''
  return v.account === null ? t('accounts.unknown') : nameAccount(v.account, v.provider, app.accounts, app.settings?.account_names, true)
}

/** An account in a list of several providers' accounts: "Codex (İş)", "Claude (Hesap 2)". */
export const providerAccount = (provider: Provider, id: string | null) => named(t(`provider.${provider}`), accountOf({ provider, account: id }))

/** The user's name for an account, else its number among its provider's accounts in order of first use. */
export function accountName(id: string | null, provider: Provider): string {
  if (id === null) return t('accounts.unknown')
  return nameAccount(id, provider, app.accounts, app.settings?.account_names)
}

/** `accountName` for windows without the account list: `known` holds the accounts in order of first use. */
export function nameAccount(id: string, provider: Provider, known: { provider: Provider; id: string | null }[], names: Record<string, string> | undefined, short = false): string {
  const own = names?.[id]
  if (own) return own
  const n = known.filter((a) => a.provider === provider && a.id !== null).findIndex((a) => a.id === id)
  return t(short ? 'accounts.short' : 'accounts.numbered', { name: t(`provider.${provider}`), n: n < 0 ? '?' : n + 1 })
}

/** How the usage filter names an account (`Filter.accounts`). */
export const accountKey = (provider: Provider, id: string | null) => `${provider}:${id ?? ''}`

/** Series color per tool — follows the entity, never its rank. */
export const toolColor: Record<string, string> = {
  codex: 'var(--s1)',
  claude_code: 'var(--s2)',
  claude_desktop: 'var(--s3)',
  antigravity: 'var(--s4)',
  opencode: 'var(--s5)',
}

/** The color the user picked for a tool's limits and mark, if any. */
export const tint = (p: Provider): string | null => app.settings?.provider_colors?.[p] || null
/** Marks stay in the text color unless the user also colors them. */
export const markTint = (p: Provider): string | null => (app.settings?.tint_icons ? tint(p) : null)

export const providerColor: Record<string, string> = {
  openai: 'var(--s1)',
  anthropic: 'var(--s2)',
  google: 'var(--s4)',
}
