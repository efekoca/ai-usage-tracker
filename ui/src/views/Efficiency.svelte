<script lang="ts">
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Tips from './Tips.svelte'
  import Cache from './Cache.svelte'
  import Context from './Context.svelte'
  import Experiments from '../components/Experiments.svelte'
</script>

<!-- Before and after hides the shared Toolbar, so only that tab shows the page title here -->
<header class="bar" class:titled={app.efficiencyTab === 'experiments'}>
  {#if app.efficiencyTab === 'experiments'}
    <h1>{t('nav.efficiency')}</h1>
  {/if}
  <Segmented
    tabs
    label={t('nav.efficiency')}
    bind:value={app.efficiencyTab}
    options={[
      { value: 'cache', label: t('efficiency.tab.cache') },
      { value: 'context', label: t('efficiency.tab.context') },
      { value: 'experiments', label: t('efficiency.tab.experiments') },
      { value: 'tips', label: t('efficiency.tab.tips') },
    ]}
  />
</header>

<div role="tabpanel">
  {#if app.efficiencyTab === 'tips'}
    <Tips />
  {:else if app.efficiencyTab === 'cache'}
    <Cache />
  {:else if app.efficiencyTab === 'context'}
    <Context />
  {:else}
    <Experiments />
  {/if}
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin-bottom: 16px;
  }
  .bar.titled {
    justify-content: space-between;
    padding: 16px 0 14px;
    margin-bottom: 0;
  }
</style>
