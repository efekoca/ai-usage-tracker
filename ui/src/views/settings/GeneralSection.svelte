<script lang="ts">
  import { app, navigate, saveSettings } from '../../lib/store.svelte'
  import { fmtInput, parseNumber, t } from '../../lib/i18n.svelte'
  import Segmented from '../../components/Segmented.svelte'
  import Select from '../../components/Select.svelte'
  import Toggle from '../../components/Toggle.svelte'

  let { guard }: { guard: (fn: () => Promise<void>) => Promise<unknown> } = $props()

  const s = $derived(app.settings!)
  const autostartKey = $derived(app.info && app.info.platform !== 'windows' ? 'settings.autostart.mac' : 'settings.autostart')

  let newCurrency = $state('')
  function pickCurrency(c: string) {
    newCurrency = c === s.currency || c === 'USD' ? '' : c
    if (c === 'USD' && s.currency !== 'USD') guard(() => saveSettings({ currency: c }))
  }
  function setRate(el: HTMLInputElement) {
    const n = parseNumber(el.value)
    if (n === null || n <= 0) {
      el.value = newCurrency ? '' : fmtInput(s.fx_rate)
      return
    }
    guard(() => saveSettings(newCurrency ? { currency: newCurrency, fx_rate: n } : { fx_rate: n }))
    newCurrency = ''
  }
</script>

<section class="card group" id="settings-general">
  <h2>{t('settings.general')}</h2>
  <div class="item">
    <span>{t('settings.language')}</span>
    <Select label={t('settings.language')} value={s.language} minWidth={170} options={[{ value: 'system', label: t('settings.language.system') }, { value: 'tr', label: 'Türkçe' }, { value: 'en', label: 'English' }]} onchange={(v) => guard(() => saveSettings({ language: v as 'system' | 'tr' | 'en' }))} />
  </div>
  <div class="item">
    <span>{t('settings.theme')}</span>
    <Segmented label={t('settings.theme')} value={s.theme} options={[{ value: 'system', label: t('settings.theme.system') }, { value: 'light', label: t('settings.theme.light') }, { value: 'dark', label: t('settings.theme.dark') }]} onchange={(v) => guard(() => saveSettings({ theme: v }))} />
  </div>
  {#if app.info?.accent_color}
    <div class="item">
      <div><span>{t('settings.accent')}</span><div class="subtle small">{t('settings.accent.help')}</div></div>
      <Segmented label={t('settings.accent')} value={s.accent} options={[{ value: 'app', label: t('settings.accent.app') }, { value: 'system', label: t('settings.accent.system') }]} onchange={(v) => guard(() => saveSettings({ accent: v }))} />
    </div>
  {/if}
  <div class="item">
    <div>
      <span>{t('settings.currency')}</span>
      <div class="subtle small">{t('settings.currency.help')}</div>
      {#if newCurrency}<div class="small err" role="alert">{t('settings.fxRate.needed', { c: newCurrency, old: s.currency })}</div>{/if}
    </div>
    <div class="row">
      <Select label={t('settings.currency')} value={newCurrency || s.currency} minWidth={110} options={['USD', 'TRY', 'EUR', 'GBP'].map((c) => ({ value: c, label: c }))} onchange={pickCurrency} />
      {#if (newCurrency || s.currency) !== 'USD'}
        <label class="row small muted">{t('settings.fxRate')}
          <input class="field rate" inputmode="decimal" value={newCurrency ? '' : fmtInput(s.fx_rate)} aria-invalid={!!newCurrency || undefined} onchange={(e) => setRate(e.currentTarget)} />
          {newCurrency || s.currency}</label>
      {/if}
    </div>
  </div>
  <div class="item">
    <div><span>{t(autostartKey)}</span><div class="subtle small">{t('settings.autostart.help')}</div></div>
    <Toggle checked={s.autostart} label={t(autostartKey)} onchange={(v) => guard(async () => { await saveSettings({ autostart: v }) })} />
  </div>
  {#if app.info?.platform === 'macos'}
    <div class="item">
      <div><span>{t('settings.dock')}</span><div class="subtle small">{t('settings.dock.help')}</div></div>
      <Toggle checked={s.show_in_dock} label={t('settings.dock')} onchange={(v) => guard(() => saveSettings({ show_in_dock: v }))} />
    </div>
  {/if}
  <div class="item" id="settings-budget">
    <div><span>{t('limits.tab.plans')}</span><div class="subtle small">{t('settings.plans.moved')}</div></div>
    <button class="btn small" onclick={() => navigate('limits:plans', { from: true })}>{t('settings.plans.open')}</button>
  </div>
</section>

<style>
  .rate {
    width: 90px;
  }
  .err {
    color: var(--bad-ink);
    margin-top: 4px;
  }
</style>
