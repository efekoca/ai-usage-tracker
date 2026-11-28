<script lang="ts">
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Daily from './Daily.svelte'
  import Breakdown from './Breakdown.svelte'
  import Projects from './Projects.svelte'
</script>

<header class="bar">
  <h1>{t('nav.usage')}</h1>
  <Segmented
    tabs
    label={t('nav.usage')}
    bind:value={app.usageTab}
    options={[
      { value: 'time', label: t('usage.tab.time') },
      { value: 'models', label: t('usage.tab.models') },
      { value: 'projects', label: t('usage.tab.projects') },
    ]}
  />
</header>

<div role="tabpanel">
  {#if app.usageTab === 'time'}
    <Daily />
  {:else if app.usageTab === 'models'}
    <Breakdown />
  {:else}
    <Projects />
  {/if}
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    margin-bottom: 16px;
  }
</style>
