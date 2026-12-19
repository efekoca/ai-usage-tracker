import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import { clientLabel, dicts, fmtInput, i18n, limitWindow, parseNumber, t, warningText } from './i18n.svelte'

const langs = ['tr', 'en'] as const
afterEach(() => {
  i18n.lang = 'en'
})

describe('parseNumber', () => {
  it.each(langs)('reads both notations and rejects malformed amounts (%s)', (lang) => {
    i18n.lang = lang
    const cases: [string, number | null][] = [
      ['2', 2],
      ['-3', -3],
      ['0.5', 0.5],
      ['0,5', 0.5],
      ['.5', 0.5],
      ['12,5', 12.5],
      ['1.250,50', 1250.5],
      ['1,250.50', 1250.5],
      ['5.000.000', 5_000_000],
      ['5,000,000', 5_000_000],
      ['1.234.567,89', 1_234_567.89],
      ['$ 1,234.5', 1234.5],
      ['0.075', 0.075],
      ['0,075', 0.075],
      ['', null],
      ['-', null],
      ['...', null],
      [',,', null],
      ['1.2.3', null],
      ['1,2,3', null],
      ['1.25.50', null],
      ['12,5.25', null],
      ['1.2,5', null],
      ['abc', null],
    ]
    for (const [raw, want] of cases) expect(parseNumber(raw), raw).toBe(want)
  })

  it('groups thousands with a single separator in the language of the app', () => {
    i18n.lang = 'tr'
    expect(parseNumber('1.250')).toBe(1250)
    expect(parseNumber('1,250')).toBe(1.25)
    i18n.lang = 'en'
    expect(parseNumber('1,250')).toBe(1250)
    expect(parseNumber('1.250')).toBe(1.25)
  })

  it.each(langs)('reads back what a price field shows (%s)', (lang) => {
    i18n.lang = lang
    for (const v of [0.075, 0.926, 1.875, 6.25, 12.5, 1250, 3]) expect(parseNumber(fmtInput(v))).toBe(v)
  })
})

describe('t', () => {
  it('picks the singular form only for one', () => {
    expect(t('days.streakValue', { n: 1 })).toBe('1 day')
    expect(t('days.streakValue', { n: 2 })).toBe('2 days')
    expect(t('rep.valueLine', { c: '$1', s: '$2', n: 1 })).toContain('for this day')
    expect(t('rep.valueLine', { c: '$1', s: '$2', n: 3 })).toContain('for these 3 days')
  })

  it('puts a value in as it is, dollar signs and all', () => {
    expect(t('common.error', { e: "unexpected '$' here" })).toContain("unexpected '$' here")
    expect(t('common.error', { e: "a$'b $& $$" })).toContain("a$'b $& $$")
  })
})

describe('limitWindow', () => {
  it("lowers the window's first letter but keeps a model's name", () => {
    i18n.lang = 'tr'
    expect([limitWindow('Claude', 'seven_day'), limitWindow('Claude', 'seven_day_fable'), limitWindow('Claude', 'seven_day_opus')]).toEqual(['Claude haftalık limit', 'Claude Fable haftalık limiti', 'Claude haftalık Opus limiti'])
    i18n.lang = 'en'
    expect([limitWindow('Claude', 'seven_day'), limitWindow('Claude', 'seven_day_fable')]).toEqual(['Claude weekly limit', 'Claude Fable weekly limit'])
  })
})

describe('clientLabel', () => {
  it.each(langs)('maps raw Codex, Claude, K2 and T3 client slugs (%s)', (lang) => {
    i18n.lang = lang
    for (const slug of [
      'k2-code',
      't3-code',
      'codex_cli_rs',
      'codex_vscode',
      'codex_exec',
      'Codex Desktop',
      'codex_work_desktop',
      'sdk-ts',
      'sdk-cli',
      'claude-desktop-3p',
      'local-agent',
    ]) {
      expect(clientLabel(`tool:${slug}`, slug), slug).not.toBe(slug)
    }
  })
})

describe('warningText', () => {
  it('translates coded and legacy diagnostic warnings and leaves unknown text as it came', () => {
    i18n.lang = 'tr'
    expect(warningText('opencode_old_sessions:3')).toBe("OpenCode 1.3.16'dan eski 3 konuşma sayıma girmiyor.")
    expect(warningText('invalid_json_at:12')).toBe('12. baytta okunamayan JSON kaydı atlandı.')
    expect(warningText('undated_lines:3')).toBe('Zamanı okunamayan 3 satır atlandı.')
    expect(warningText('opencode_damaged_records:2:ses_1')).toBe('ses_1 konuşmasında bozuk 2 kayıt atlandı.')
    expect(warningText('invalid JSON at byte 12')).toBe('12. baytta okunamayan JSON kaydı atlandı.')
    expect(warningText('session 4: a part with unexpected fields was skipped')).toBe('4 konuşmasında beklenmeyen alanlı bir parça atlandı.')
    // the text 1.7.4 saved stays in the read checkpoints until the file changes
    expect(warningText('3 sessions from OpenCode before 1.3.16 are not counted')).toBe("OpenCode 1.3.16'dan eski 3 konuşma sayıma girmiyor.")
    expect(warningText('unknown plan-usage-history version Some(7); parsing best-effort')).toBe('Plan geçmişi dosya biçimi tanınmıyor (7), okunabilen kısım alındı.')
    expect(warningText('unknown plan-usage-history version None; parsing best-effort')).toBe('Plan geçmişi dosya biçimi tanınmıyor (none), okunabilen kısım alındı.')
    expect(warningText('step: Invalid column type Text at index: 2')).toBe('Beklenmeyen alan türü nedeniyle bir satır atlandı (step: Invalid column type Text at index: 2).')
    expect(warningText('generation -1: no model id')).not.toContain('Beklenmeyen')
    i18n.lang = 'en'
    expect(warningText('opencode_old_sessions:1')).toBe('1 session made with OpenCode before 1.3.16 is left out.')
    expect(warningText('undated_lines:1')).toBe('1 line skipped because the timestamp could not be read.')
    expect(warningText('undated_lines:2')).toBe('2 lines skipped because the timestamp could not be read.')
    expect(warningText('opencode_damaged_records:1:ses_1')).toBe('1 damaged record in session ses_1 was skipped.')
    expect(warningText('opencode_session_skipped:ses_1:locked: busy')).toBe('Session ses_1 was skipped (locked: busy).')
    expect(warningText('future_records')).toBe('Records dated ahead of the clock will be read once the clock reaches them.')
    expect(warningText('unknown warning from a newer core')).toBe('unknown warning from a newer core')
  })
})

describe('dictionaries', () => {
  const params = (s: string) => new Set([...s.matchAll(/\{(\w+)[|}]/g)].map((m) => m[1]))

  it('have the same keys in both languages', () => {
    expect(Object.keys(dicts.tr).filter((k) => !(k in dicts.en))).toEqual([])
    expect(Object.keys(dicts.en).filter((k) => !(k in dicts.tr))).toEqual([])
  })

  it('use the same placeholders in both languages', () => {
    const differ = Object.keys(dicts.en).filter((k) => k in dicts.tr && [...params(dicts.en[k])].sort().join() !== [...params(dicts.tr[k])].sort().join())
    expect(differ).toEqual([])
  })

  it('give English counts a singular form', () => {
    // averages and rates are never exactly one
    const fractional = new Set(['forecast.rate', 'subcache.reqPerRun'])
    const missing = Object.entries(dicts.en)
      .filter(([k, s]) => !fractional.has(k) && /\{n\} [a-z]+s\b/.test(s.replace(/\{\w+\|[^{}]*(?:\{\w+\}[^{}]*)*\}/g, '')))
      .map(([k]) => k)
    expect(missing).toEqual([])
  })

  it('hold every key the code asks for', () => {
    const files = (dir: string): string[] =>
      readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name)) : /\.(svelte|ts)$/.test(e.name) && !/\.test\.ts$|^devmock\.ts$/.test(e.name) ? [join(dir, e.name)] : []))
    const used = new Set<string>()
    for (const f of files(join(import.meta.dirname, '..'))) {
      for (const m of readFileSync(f, 'utf8').matchAll(/\b(?:t|has)\(\s*(['"])([\w.-]+)\1/g)) used.add(m[2])
    }
    expect(used.size).toBeGreaterThan(300)
    expect([...used].filter((k) => !(k in dicts.tr) || !(k in dicts.en))).toEqual([])
  })

  it('keep UX copy free of semicolons, middots, em-dashes, and retired Turkish terms', () => {
    for (const lang of langs) {
      const entries = Object.entries(dicts[lang])
      expect(entries.filter(([k, v]) => k !== 'settings.data.csvSemicolon' && v.includes(';')).map(([k]) => k)).toEqual([])
      expect(entries.filter(([, v]) => /[·—]/.test(v)).map(([k]) => k)).toEqual([])
    }
    expect(Object.entries(dicts.tr).filter(([, v]) => /oturum/i.test(v)).map(([k]) => k)).toEqual([])
  })
})
