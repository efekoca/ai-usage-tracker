<script lang="ts">
  import type { Snippet } from 'svelte'

  /** A row of figures in one card, split by thin lines: four across, two by two, then one under another. */
  let { label = '', children }: { label?: string; children: Snippet } = $props()
</script>

<!-- nothing is clipped here, so a cell's help note can open past the card's edge -->
<section class="card strip" aria-label={label || undefined}>
  <div class="cells">{@render children()}</div>
</section>

<style>
  .strip {
    padding: 0;
    margin-bottom: 16px;
  }
  .cells {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
  }
  .cells > :global(.cell + .cell) {
    border-left: 0.5px solid var(--hairline);
  }
  @container main (max-width: 880px) {
    .cells {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .cells > :global(.cell:nth-child(odd)) {
      border-left: 0;
    }
    .cells > :global(.cell:nth-child(n + 3)) {
      border-top: 0.5px solid var(--hairline);
    }
  }
  @container main (max-width: 420px) {
    .cells {
      grid-template-columns: minmax(0, 1fr);
    }
    .cells > :global(.cell + .cell) {
      border-left: 0;
      border-top: 0.5px solid var(--hairline);
    }
  }
</style>
