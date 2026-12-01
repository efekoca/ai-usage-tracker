<script lang="ts">
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Tips from './Tips.svelte'
  import Cache from './Cache.svelte'
  import Context from './Context.svelte'
  import Experiments from '../components/Experiments.svelte'
</script>

<header class="bar">
  <Segmented
    tabs
    id="efficiency"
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

<div role="tabpanel" id="efficiency-panel" aria-labelledby="efficiency-tab-{app.efficiencyTab}">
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
</style>
