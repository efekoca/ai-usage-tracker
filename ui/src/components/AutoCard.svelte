<script lang="ts">
  import type { Snippet } from 'svelte'
  import { t } from '../lib/i18n.svelte'
  import Explain from './Explain.svelte'
  import Icon from './Icon.svelte'
  import Toggle from './Toggle.svelte'

  // a card for something the app does by itself: always shows what it does, folds active settings/status until asked for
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
    aboutLabel = '',
    children,
    attention = false,
    inline = false,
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
    aboutLabel?: string
    children?: Snippet
    /** the body asks something of the user (a consent, an error, a setting that blocks it), so it shows */
    attention?: boolean
    /** compact cards open directly when turned on instead of hiding behind a chevron */
    inline?: boolean
  } = $props()

  let open = $state(false)
  const expandable = $derived(on && !attention && !inline)
  const shown = $derived((on && (inline || open)) || attention)
  const bodyId = `auto-${Math.random().toString(36).slice(2, 10)}`
  // switching it on opens its settings/status; turning it off folds the empty body away
  function change(v: boolean) {
    open = v
    onchange(v)
  }
  // a link to this card (a notification) shows the card's details
  let card: HTMLElement | undefined = $state()
  $effect(() => {
    const el = card
    const show = () => (open = true)
    el?.addEventListener('reveal', show)
    return () => el?.removeEventListener('reveal', show)
  })
</script>

<section class="card auto" class:off={!on} {id} bind:this={card}>
  <div class="head">
    <span class="tile" aria-hidden="true">{@render icon()}</span>
    <div class="what">
      <div class="line">
        <div class="with-help">
          <h2>{title}</h2>
          {#if about}
            <Explain wide label={aboutLabel || t('limits.resume.how')}>
              {@render about()}
            </Explain>
          {/if}
        </div>
        {#if tag}<span class="tag">{tag}</span>{/if}
      </div>
      <p class="subtle small">{help}</p>
    </div>
    <div class="head-actions">
      {#if expandable}
        <button
          type="button"
          class="fold"
          aria-expanded={open}
          aria-controls={bodyId}
          aria-label="{title}: {t(open ? 'auto.less' : 'auto.more')}"
          title={t(open ? 'auto.less' : 'auto.more')}
          onclick={() => (open = !open)}
        >
          <span class="chev" class:up={open}><Icon name="chevron" size={12} /></span>
        </button>
      {/if}
      <Toggle checked={on} {disabled} label={title} onchange={change} />
    </div>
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
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink-2);
  }
  .off .tile {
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
    gap: 4px 8px;
  }
  .what p {
    margin: 0;
    max-width: 640px;
  }
  .head-actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding-top: 4px;
  }
  .fold {
    display: inline-grid;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0.5px solid var(--hairline);
    border-radius: 8px;
    background: var(--surface-2);
    color: var(--ink-2);
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease),
      border-color var(--dur) var(--ease);
  }
  .fold:hover {
    background: var(--surface-hover);
    border-color: var(--hairline-strong);
    color: var(--ink);
  }
  .fold:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .chev {
    display: inline-flex;
    transform: rotate(90deg);
    transition: transform var(--dur) var(--ease);
  }
  .chev.up {
    transform: rotate(-90deg);
  }
  .auto :global(.how-list) {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 8px;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--ink-2);
  }
  .auto :global(.how-list li) {
    display: flex;
    align-items: flex-start;
    gap: 9px;
  }
  .auto :global(.how-list svg) {
    flex: none;
    margin-top: 2px;
    color: var(--ink-3);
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
