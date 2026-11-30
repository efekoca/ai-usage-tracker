<script lang="ts">
  import type { Snippet } from 'svelte'
  import Explain from './Explain.svelte'

  /** One figure of a StatStrip: its name, its value and a line under it, given as text or as markup. */
  let { label, value, hint = '', sub = '', children }: { label: string; value: string; hint?: string; sub?: string; children?: Snippet } = $props()
</script>

<div class="cell">
  <span class="lab"><span class="lab-text" title={label}>{label}</span>{#if hint}<Explain text={hint} />{/if}</span>
  <b class="val">{value}</b>
  {#if children}<span class="sub">{@render children()}</span>{:else if sub}<span class="sub" title={sub}>{sub}</span>{/if}
</div>

<style>
  .cell {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    padding: 16px 18px;
  }
  /* one line each, so the four values stay level however long a name is */
  .lab {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .lab-text,
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lab-text {
    min-width: 0;
  }
  .lab,
  .sub {
    font-size: 12px;
    color: var(--ink-3);
  }
  .val {
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
