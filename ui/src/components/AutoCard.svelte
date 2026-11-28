<script lang="ts">
  import type { Snippet } from 'svelte'
  import { t } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'
  import Toggle from './Toggle.svelte'

  // a card for something the app does by itself: what it is and whether it is on, its details folded away until asked for
  let {
    id,
    title,
    help,
    tag = '',
    on,
    disabled = false,
    onchange,
    icon,
    about,
    children,
    attention = false,
  }: {
    id?: string
    title: string
    help: string
    tag?: string
    on: boolean
    disabled?: boolean
    onchange: (v: boolean) => void
    icon: Snippet
    about?: Snippet
    children?: Snippet
    /** the body asks something of the user (a consent, an error, a setting that blocks it), so it shows */
    attention?: boolean
  } = $props()

  let open = $state(false)
  const shown = $derived(open || attention)
  const bodyId = `auto-${Math.random().toString(36).slice(2, 10)}`
  // switching it on is when its details matter, so the card opens with it
  function change(v: boolean) {
    if (v) open = true
    onchange(v)
  }
</script>

<section class="card auto" class:off={!on} {id}>
  <div class="head">
    <span class="tile" aria-hidden="true">{@render icon()}</span>
    <div class="what">
      <div class="line">
        <h2>{title}</h2>
        {#if tag}<span class="tag">{tag}</span>{/if}
      </div>
      {#if shown}
        <p class="subtle small">{help}</p>
        {@render about?.()}
      {/if}
      {#if !attention}
        <button class="fold" aria-expanded={open} aria-controls={bodyId} onclick={() => (open = !open)}>
          {t(open ? 'auto.less' : 'auto.more')}<span class="chev" class:up={open}><Icon name="chevron" size={11} /></span>
        </button>
      {/if}
    </div>
    <Toggle checked={on} {disabled} label={title} onchange={change} />
  </div>
  {#if shown}<div class="body" id={bodyId}>{@render children?.()}</div>{/if}
</section>

<style>
  .auto {
    --tint: color-mix(in srgb, var(--accent) 15%, transparent);
    --tint-edge: color-mix(in srgb, var(--accent) 38%, transparent);
    --tint-ink: color-mix(in srgb, var(--accent) 62%, var(--ink));
    display: flex;
    flex-direction: column;
    gap: 16px;
    margin-bottom: 16px;
    padding: 20px 22px 18px;
  }
  .head {
    display: flex;
    align-items: flex-start;
    gap: 14px;
  }
  .tile {
    flex: none;
    width: 38px;
    height: 38px;
    border-radius: 11px;
    display: grid;
    place-items: center;
    background: var(--tint);
    color: var(--tint-ink);
  }
  .off .tile {
    background: var(--surface-2);
    color: var(--ink-3);
  }
  .what {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 4px;
  }
  .line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px 10px;
  }
  .what p {
    margin: 0;
    max-width: 640px;
  }
  .fold {
    justify-self: start;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink-2);
    font: inherit;
    font-size: 12.5px;
    font-weight: 500;
    cursor: pointer;
  }
  .fold:hover {
    color: var(--ink);
  }
  .chev {
    display: inline-flex;
    transform: rotate(90deg);
    transition: transform var(--dur) var(--ease);
  }
  .chev.up {
    transform: rotate(-90deg);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .tag {
    padding: 2px 9px;
    border-radius: 999px;
    background: var(--tint);
    color: var(--tint-ink);
    font-size: 11.5px;
    font-weight: 600;
    white-space: nowrap;
  }
  /* the parts the cards share */
  .auto :global(.inset) {
    border-radius: 12px;
    background: var(--stage);
    border: 0.5px solid var(--hairline);
  }
  .auto :global(.inset > .row) {
    display: grid;
    align-items: center;
    gap: 14px;
    padding: 12px 16px;
    border-bottom: 0.5px solid var(--hairline);
  }
  .auto :global(.inset > .row:last-child) {
    border-bottom: 0;
  }
  .auto :global(.cap) {
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.02em;
    text-transform: uppercase;
    color: var(--ink-3);
  }
  .auto :global(.note) {
    display: flex;
    align-items: flex-start;
    gap: 9px;
    margin: 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--ink-3);
  }
  .auto :global(.note svg) {
    flex: none;
    margin-top: 1px;
  }
</style>
