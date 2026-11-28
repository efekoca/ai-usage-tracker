<script lang="ts">
  import { app, latest, navigate, saveSettings } from '../../lib/store.svelte'
  import { api, providersOf, type ProjectChoice, type Provider } from '../../lib/api'
  import { t } from '../../lib/i18n.svelte'
  import { ensureRefresh, loadRefreshInfo, refresh as hook, removeRefresh } from '../../lib/refresh.svelte'
  import Segmented from '../../components/Segmented.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import Icon from '../../components/Icon.svelte'
  import HooksOff from '../../components/HooksOff.svelte'
  import BrandIcon from '../../components/BrandIcon.svelte'
  import ColorPick, { type Swatch } from '../../components/ColorPick.svelte'

  let { guard }: { guard: (fn: () => Promise<void>) => Promise<void> } = $props()

  const s = $derived(app.settings!)
  const barKey = $derived(app.info?.platform === 'macos' ? 'settings.cacheTimer.menubar' : 'settings.cacheTimer.taskbar')
  const TOOL_SWATCHES: Swatch[] = [['#d97757', 'orange'], ['#10a37f', 'green'], ['#4285f4', 'blue'], ['#8b5cf6', 'purple'], ['#e87ba4', 'pink'], ['#52514e', 'gray']]

  function setTint(p: Provider, color: string) {
    saveSettings((c) => {
      const next = { ...c.provider_colors }
      if (color) next[p] = color
      else delete next[p]
      return { provider_colors: next }
    })
  }

  let cacheChoices: ProjectChoice[] | null = $state(null)
  const listShown = $derived(s.cache_timer && s.cache_projects === 'picked')
  const hideNames = $derived(s.hide_project_names)
  $effect(() => {
    if (!listShown) return
    void hideNames
    return latest(
      () => api.cacheProjectChoices(),
      (c) => (cacheChoices = c),
      () => (cacheChoices = []),
    )
  })
  const follow = (path: string, on: boolean) => saveSettings((c) => ({ cache_picked: on ? [...new Set([...c.cache_picked, path])] : c.cache_picked.filter((p) => p !== path) }))
  $effect(() => {
    if (s.cache_timer) loadRefreshInfo()
  })
  async function setAuto(on: boolean) {
    if (on && !(await ensureRefresh())) return
    saveSettings({ cache_auto: on })
  }
</script>

<section class="card group" id="settings-appearance">
  <h2>{t('settings.appearance')}</h2>
  <div class="item">
    <div><span>{t('settings.toolColors')}</span><div class="subtle small">{t('settings.toolColors.help')}</div></div>
    <div class="tints">
      {#each providersOf(s.enabled_sources) as p (p)}
        <div class="tint">
          <span class="brandname tname"><BrandIcon provider={p} color={s.tint_icons ? s.provider_colors?.[p] || null : null} />{t(`provider.${p}`)}</span>
          <ColorPick value={s.provider_colors?.[p] ?? ''} label={t(`provider.${p}`)} defaultLabel={t('settings.toolColors.accent')} customLabel={t('ws.accent.custom')} swatches={TOOL_SWATCHES} onchange={(v) => setTint(p, v)} />
        </div>
      {/each}
    </div>
  </div>
  <div class="item">
    <div><span>{t('settings.showIcons')}</span><div class="subtle small">{t('settings.showIcons.help')}</div></div>
    <Toggle checked={s.show_icons} label={t('settings.showIcons')} onchange={(v) => saveSettings({ show_icons: v })} />
  </div>
  <div class="item">
    <div><span>{t('settings.tintIcons')}</span><div class="subtle small">{t('settings.tintIcons.help')}</div></div>
    <Toggle checked={s.tint_icons} label={t('settings.tintIcons')} onchange={(v) => saveSettings({ tint_icons: v })} />
  </div>
  <div class="item">
    <span>{t('settings.primaryMetric')}</span>
    <Segmented label={t('settings.primaryMetric')} value={s.primary_metric} options={[{ value: 'tokens', label: t('metric.tokens') }, { value: 'cost', label: t('metric.cost') }]} onchange={(v) => saveSettings({ primary_metric: v })} />
  </div>
  <div class="item" id="settings-appearance-display">
    <div><span>{t('limits.mode')}</span><div class="subtle small">{t('limits.mode.help')}</div></div>
    <Segmented label={t('limits.mode')} value={s.limit_display} options={[{ value: 'used', label: t('limits.mode.used') }, { value: 'remaining', label: t('limits.mode.remaining') }]} onchange={(v) => saveSettings({ limit_display: v })} />
  </div>
  <div class="bundle" id="settings-cache">
    <div class="item">
      <div><span>{t('settings.cacheTimer')}</span><div class="subtle small">{t('settings.cacheTimer.help')}</div></div>
      <Toggle checked={s.cache_timer} label={t('settings.cacheTimer')} onchange={(v) => saveSettings({ cache_timer: v })} />
    </div>
    {#if s.cache_timer}
      <span class="choices-title">{t('settings.cacheTimer.where')}</span>
      <div class="choices">
        <div class="choice">
          <span class="glyph"><Icon name="widget" size={16} /></span>
          <span class="label">{t('settings.cacheTimer.widget')}</span>
          <Toggle small checked={s.cache_widget} label="{t('settings.cacheTimer')}: {t('settings.cacheTimer.widget')}" onchange={(v) => saveSettings({ cache_widget: v })} />
        </div>
        <div class="choice">
          <span class="glyph"><Icon name="menubar" size={16} /></span>
          <span class="label">{t(barKey)}<span class="subtle small">{t('settings.cacheTimer.menubar.help')}</span></span>
          <Toggle small checked={s.cache_menubar} label="{t('settings.cacheTimer')}: {t(barKey)}" onchange={(v) => saveSettings({ cache_menubar: v })} />
        </div>
        <div class="choice">
          <span class="glyph"><Icon name="terminal" size={16} /></span>
          <span class="label">{t('settings.cacheTimer.statusline')}<span class="subtle small">{s.capture.statusline ? t('settings.cacheTimer.statusline.help') : t('settings.cacheTimer.statusline.off')}</span></span>
          {#if !s.capture.statusline}<button class="btn ghost small" onclick={() => navigate('sources:statusline', { from: true })}>{t('settings.cacheTimer.statusline.open')}</button>{/if}
          <Toggle small checked={s.cache_statusline && s.capture.statusline} disabled={!s.capture.statusline} label="{t('settings.cacheTimer')}: {t('settings.cacheTimer.statusline')}" onchange={(v) => saveSettings({ cache_statusline: v })} />
        </div>
      </div>
      <span class="choices-title">{t('settings.cacheTimer.projects')}</span>
      <div class="choices">
        <div class="choice plain">
          <span class="label">{t('settings.cacheTimer.followed')}</span>
          <Segmented label={t('settings.cacheTimer.followed')} value={s.cache_projects} options={[{ value: 'all', label: t('settings.cacheTimer.all') }, { value: 'picked', label: t('settings.cacheTimer.picked') }]} onchange={(v) => saveSettings({ cache_projects: v })} />
        </div>
        {#if s.cache_projects === 'picked' && cacheChoices}
          {#each cacheChoices as p (p.path)}
            {@const hidden = p.hidden || s.hide_project_names}
            {@const name = hidden ? `${t('projects.hidden')} #${p.id}` : p.name}
            <div class="choice plain">
              <span class="label" title={hidden ? undefined : p.path}>{name}</span>
              <Toggle small checked={s.cache_picked.includes(p.path)} label={t('settings.cacheTimer.follow', { name })} onchange={(v) => follow(p.path, v)} />
            </div>
          {:else}
            <div class="choice plain"><span class="label subtle small">{t('settings.cacheTimer.noProjects')}</span></div>
          {/each}
        {/if}
      </div>
      <span class="choices-title">{t('settings.cacheTimer.refresh')}</span>
      <div class="choices">
        <div class="choice plain">
          <span class="label">{t('settings.cacheTimer.auto')}<span class="subtle small">{t('settings.cacheTimer.auto.help')}</span></span>
          <Toggle small checked={s.cache_auto && !!hook.info?.installed} label={t('settings.cacheTimer.auto')} onchange={setAuto} />
        </div>
        {#if s.cache_auto && hook.info?.installed}
          <div class="choice plain">
            <span class="label">{t('settings.cacheTimer.lead')}</span>
            <Segmented label={t('settings.cacheTimer.lead')} value={String(s.cache_lead)} options={['1', '2', '5'].map((n) => ({ value: n, label: t('settings.cacheTimer.lead.n', { n }) }))} onchange={(v) => saveSettings({ cache_lead: Number(v) as 1 | 2 | 5 })} />
          </div>
        {/if}
      </div>
      <p class="refresh-note subtle small">
        {t('settings.cacheTimer.limit')}
        <span class="hook">
          {#if hook.info?.installed}
            <span title={hook.info.settings_file}>{t('settings.cacheTimer.hook')}</span>
            <button class="btn ghost small" onclick={() => guard(removeRefresh)}>{t('settings.cacheTimer.hook.remove')}</button>
          {:else if hook.info}
            <span>{t('settings.cacheTimer.hook.none')}</span>
            <button class="btn ghost small" onclick={() => ensureRefresh()}>{t('settings.cacheTimer.hook.add')}</button>
          {/if}
        </span>
      </p>
      {#if hook.info?.installed}<HooksOff setting={hook.info.hooks_off} />{/if}
    {/if}
  </div>
</section>

<style>
  .tints {
    flex: none;
    max-width: 100%;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .tint {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 14px;
  }
  .tname {
    min-width: 110px;
  }
  .refresh-note {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: -6px 2px 14px;
    line-height: 1.5;
  }
  .hook {
    display: flex;
    align-items: center;
    gap: 4px;
  }
</style>
