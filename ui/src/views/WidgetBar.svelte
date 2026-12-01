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
</header>
<!-- the tabs sit under the title, as on the pages with a period bar -->
<div class="tabs">
  <Segmented
    tabs
    id="widgets"
    label={navLabel('widget')}
    bind:value={app.widgetTab}
    options={[
      { value: 'widget', label: t('nav.widget') },
      { value: 'menubar', label: barLabel },
    ]}
  />
</div>

<div role="tabpanel" id="widgets-panel" aria-labelledby="widgets-tab-{app.widgetTab}">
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
    padding: 12px 0 16px;
  }
  .tabs {
    margin-bottom: 16px;
  }
</style>
