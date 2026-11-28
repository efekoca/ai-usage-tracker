<script lang="ts">
  import { app } from '../lib/store.svelte'
  import { t } from '../lib/i18n.svelte'
  import LimitResume from '../components/LimitResume.svelte'
  import LimitHandoff from '../components/LimitHandoff.svelte'
  import WindowOpener from '../components/WindowOpener.svelte'
  import CacheRefreshCard from '../components/CacheRefreshCard.svelte'
  import AccountRouterCard from '../components/AccountRouterCard.svelte'

  const s = $derived(app.settings)
  const claude = $derived(!!s?.enabled_sources.includes('claude_code'))
  const claudePlan = $derived(claude && s?.plans.anthropic !== 'api')
  const codex = $derived(!!s?.enabled_sources.includes('codex'))
</script>

<header class="bar">
  <h1>{t('auto.title')}</h1>
</header>
<p class="subtle small help">{t('auto.help')}</p>

{#if claudePlan}
  <LimitResume />
{/if}
{#if claudePlan || codex}
  <LimitHandoff />
{/if}
{#if claudePlan}
  <WindowOpener />
{/if}
{#if claude}
  <CacheRefreshCard />
{/if}
<AccountRouterCard />

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 16px 0 8px;
  }
  .help {
    margin: 0 0 18px;
    max-width: 720px;
  }
</style>
