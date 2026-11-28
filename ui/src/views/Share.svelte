<script lang="ts">
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import Segmented from '../components/Segmented.svelte'
  import Cards from './Cards.svelte'
  import ReportCard from '../components/ReportCard.svelte'
  import ExportCard from '../components/ExportCard.svelte'
</script>

<header class="bar">
  <h1>{t('nav.share')}</h1>
  <Segmented
    tabs
    label={t('nav.share')}
    bind:value={app.shareTab}
    options={[
      { value: 'cards', label: t('share.tab.cards') },
      { value: 'pdf', label: t('share.tab.pdf') },
      { value: 'export', label: t('share.tab.export') },
    ]}
  />
</header>

<div role="tabpanel">
  {#if app.shareTab === 'pdf'}
    <ReportCard />
  {:else if app.shareTab === 'export'}
    <ExportCard />
  {:else}
    <Cards embedded />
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
