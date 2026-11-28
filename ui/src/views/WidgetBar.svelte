<script lang="ts">
  import { app, navLabel } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import WidgetStudio from './WidgetStudio.svelte'
  import MenuBar from './MenuBar.svelte'

  const barLabel = $derived(t(app.info?.platform === 'macos' ? 'nav.menubar' : 'nav.taskbar'))
</script>

<header class="bar">
  <h1>{navLabel('widget')}</h1>
  <Segmented
    tabs
    label={navLabel('widget')}
    bind:value={app.widgetTab}
    options={[
      { value: 'widget', label: t('nav.widget') },
      { value: 'menubar', label: barLabel },
    ]}
  />
</header>

<div role="tabpanel">
  {#if app.widgetTab === 'menubar'}
    <MenuBar embedded />
  {:else}
    <WidgetStudio embedded />
  {/if}
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    padding: 16px 0 14px;
  }
</style>
