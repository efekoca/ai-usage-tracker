<script lang="ts">
  import { app, saveSettings } from '../../lib/store.svelte'
  import { api, type NotifySettings } from '../../lib/api'
  import { fmtPct, t } from '../../lib/i18n.svelte'
  import Segmented from '../../components/Segmented.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import Icon from '../../components/Icon.svelte'

  const s = $derived(app.settings!)
  const saveNotify = (patch: Partial<NotifySettings>) => saveSettings((c) => ({ notify: { ...c.notify, ...patch } }))

  let warn = $state(app.settings?.widget.warn_at ?? 70)
  let high = $state(app.settings?.widget.high_at ?? 90)
  $effect(() => {
    warn = s.widget.warn_at
    high = s.widget.high_at
  })
  function setThreshold(which: 'warn_at' | 'high_at', v: number) {
    const nextWarn = which === 'warn_at' ? v : Math.min(warn, v)
    const nextHigh = which === 'high_at' ? v : Math.max(high, v)
    warn = nextWarn
    high = nextHigh
    saveSettings((c) => ({ widget: { ...c.widget, warn_at: nextWarn, high_at: nextHigh } }))
  }

  let testing = $state(false)
  let testResult = $state<'shown' | 'denied' | 'failed' | null>(null)
  async function sendTest() {
    testing = true
    testResult = null
    try {
      testResult = await api.testNotification()
    } catch {
      testResult = 'failed'
    } finally {
      testing = false
    }
  }
</script>

<section class="card group" id="settings-notify-thresholds">
  <h2>{t('ws.thresholds')}</h2>
  <p class="subtle small prose">{t('settings.thresholds.all')}</p>
  <div class="item">
    <span><i class="dot warn"></i>{t('ws.warn')}</span>
    <div class="row slider">
      <input type="range" min="1" max="100" step="1" value={warn} aria-label={t('ws.warn')} oninput={(e) => (warn = Number(e.currentTarget.value))} onchange={(e) => setThreshold('warn_at', Number(e.currentTarget.value))} />
      <span class="num val">{fmtPct(warn)}</span>
    </div>
  </div>
  <div class="item">
    <span><i class="dot high"></i>{t('ws.high')}</span>
    <div class="row slider">
      <input type="range" min="1" max="100" step="1" value={high} aria-label={t('ws.high')} oninput={(e) => (high = Number(e.currentTarget.value))} onchange={(e) => setThreshold('high_at', Number(e.currentTarget.value))} />
      <span class="num val">{fmtPct(high)}</span>
    </div>
  </div>
</section>

<section class="card group" id="settings-notify">
  <h2>{t('settings.notify.title')}</h2>
  <div class="item">
    <div><span>{t('settings.notify')}</span><div class="subtle small">{t('settings.notify.help')}</div></div>
    <Toggle checked={s.notify.enabled} label={t('settings.notify')} onchange={(v) => saveNotify({ enabled: v })} />
  </div>
  {#if s.notify.enabled}
    <div class="item">
      <div><span>{t('settings.notify.early')}</span><div class="subtle small">{t('settings.notify.early.help')}</div></div>
      <Segmented
        label={t('settings.notify.early')}
        value={s.notify.early}
        options={[
          { value: 'warn', label: `${t('ws.warn')} ${fmtPct(warn)}` },
          { value: 'high', label: `${t('ws.high')} ${fmtPct(high)}` },
          { value: 'off', label: t('settings.notify.off') },
        ]}
        onchange={(v) => saveNotify({ early: v })}
      />
    </div>
    <div class="item">
      <span>{t('settings.notify.full')}</span>
      <Toggle checked={s.notify.full} label={t('settings.notify.full')} onchange={(v) => saveNotify({ full: v })} />
    </div>
    <div class="item">
      <span>{t('settings.notify.reset')}</span>
      <Toggle checked={s.notify.reset} label={t('settings.notify.reset')} onchange={(v) => saveNotify({ reset: v })} />
    </div>
    <div class="item">
      <span>{t('settings.notify.fiveHour')}</span>
      <Toggle checked={s.notify.five_hour} label={t('settings.notify.fiveHour')} onchange={(v) => saveNotify({ five_hour: v })} />
    </div>
    <div class="item">
      <span>{t('settings.notify.weekly')}</span>
      <Toggle checked={s.notify.seven_day} label={t('settings.notify.weekly')} onchange={(v) => saveNotify({ seven_day: v })} />
    </div>
    <div class="item">
      <div><span>{t('settings.notify.unused')}</span><div class="subtle small">{t('settings.notify.unused.help')}</div></div>
      <Toggle checked={s.notify.unused} label={t('settings.notify.unused')} onchange={(v) => saveNotify({ unused: v })} />
    </div>
    {#if s.monthly_budget_usd > 0}
      <div class="item">
        <span>{t('settings.notify.budget')}</span>
        <Toggle checked={s.notify.budget} label={t('settings.notify.budget')} onchange={(v) => saveNotify({ budget: v })} />
      </div>
    {/if}
    {#if s.limit_resume}
      <div class="item">
        <span>{t('settings.notify.resume')}</span>
        <Toggle checked={s.notify.resume} label={t('settings.notify.resume')} onchange={(v) => saveNotify({ resume: v })} />
      </div>
    {/if}
    {#if s.limit_handoff || s.codex_handoff}
      <div class="item">
        <span>{t('settings.notify.handoff')}</span>
        <Toggle checked={s.notify.handoff} label={t('settings.notify.handoff')} onchange={(v) => saveNotify({ handoff: v })} />
      </div>
    {/if}
    {#if s.cache_timer}
      <div class="item">
        <div><span>{t('settings.cacheTimer.notify')}</span><div class="subtle small">{t('settings.cacheTimer.notify.help')}</div></div>
        <Toggle checked={s.notify.cache} label={t('settings.cacheTimer.notify')} onchange={(v) => saveNotify({ cache: v })} />
      </div>
    {/if}
    <div class="item">
      <div><span>{t('settings.notify.signIn')}</span><div class="subtle small">{t('settings.notify.signIn.help')}</div></div>
      <Toggle checked={s.notify.sign_in} label={t('settings.notify.signIn')} onchange={(v) => saveNotify({ sign_in: v })} />
    </div>
    <div class="item">
      <div>
        <span>{t('settings.notify.test')}</span>
        <div class="subtle small" aria-live="polite">
          {#if testResult === 'denied' && app.info?.platform === 'windows'}{t('settings.notify.test.deniedWindows')}{:else if testResult}{t(`settings.notify.test.${testResult}`)}{:else}{t('settings.notify.test.help')}{/if}
        </div>
      </div>
      <button class="btn" onclick={sendTest} disabled={testing}>{testing ? t('settings.notify.test.sending') : t('settings.notify.test.send')}</button>
    </div>
  {/if}
  <div class="bundle">
    <div class="item">
      <div><span>{t('settings.router')}</span><div class="subtle small">{t('settings.router.help')}</div></div>
      <Toggle checked={s.account_router} label={t('settings.router')} onchange={(v) => saveSettings({ account_router: v })} />
    </div>
    {#if s.account_router}
      <div class="choices">
        <div class="choice">
          <span class="glyph"><Icon name="limits" size={16} /></span>
          <span class="label">{t('settings.router.page')}</span>
          <Toggle small checked={s.router_page} label="{t('settings.router')}: {t('settings.router.page')}" onchange={(v) => saveSettings({ router_page: v })} />
        </div>
        <div class="choice">
          <span class="glyph"><Icon name="bell" size={16} /></span>
          <span class="label">{t('settings.router.notify')}{#if !s.notify.enabled}<span class="subtle small">{t('settings.notifyOff')}</span>{/if}</span>
          <Toggle small checked={s.notify.route} disabled={!s.notify.enabled} label="{t('settings.router')}: {t('settings.router.notify')}" onchange={(v) => saveNotify({ route: v })} />
        </div>
      </div>
    {/if}
  </div>
</section>

<style>
  .slider input {
    width: 170px;
    accent-color: var(--accent);
  }
  .val {
    min-width: 48px;
    text-align: right;
    color: var(--ink-2);
    font-size: 13px;
  }
  .dot {
    display: inline-block;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    margin-right: 8px;
  }
  .dot.warn {
    background: var(--serious);
  }
  .dot.high {
    background: var(--critical);
  }
</style>
