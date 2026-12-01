<script lang="ts">
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Daily from './Daily.svelte'
  import Breakdown from './Breakdown.svelte'
  import Projects from './Projects.svelte'
</script>

<div class="tabs">
  <Segmented
    tabs
    id="usage"
    label={t('nav.usage')}
    bind:value={app.usageTab}
    options={[
      { value: 'time', label: t('usage.tab.time') },
      { value: 'models', label: t('usage.tab.models') },
      { value: 'projects', label: t('usage.tab.projects') },
    ]}
  />
</div>

<div role="tabpanel" id="usage-panel" aria-labelledby="usage-tab-{app.usageTab}">
  {#if app.usageTab === 'time'}
    <Daily />
  {:else if app.usageTab === 'models'}
    <Breakdown />
  {:else}
    <Projects />
  {/if}
</div>

<style>
  .tabs {
    margin-bottom: 16px;
  }
</style>
