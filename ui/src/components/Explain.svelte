<script lang="ts">
  import Icon from './Icon.svelte'
  import { t } from '../lib/i18n.svelte'
  import type { Snippet } from 'svelte'

  let { text = '', label = '', link = '', wide = false, children }: { text?: string; label?: string; link?: string; wide?: boolean; children?: Snippet } = $props()

  let hovered = $state(false)
  let pinned = $state(false)
  const open = $derived(hovered || pinned)
  let right = $state(false)
  let up = $state(false)
  let root: HTMLSpanElement | undefined = $state()
  let button: HTMLButtonElement | undefined = $state()
  let pop: HTMLSpanElement | undefined = $state()
  const id = `explain-${Math.random().toString(36).slice(2, 10)}`

  let openTimer: ReturnType<typeof setTimeout> | undefined
  let closeTimer: ReturnType<typeof setTimeout> | undefined
  const clearTimers = () => {
    clearTimeout(openTimer)
    clearTimeout(closeTimer)
  }
  $effect(() => () => clearTimers())

  // a note that would run past the window's edge moves back inside it; one that would run past the bottom opens upward
  $effect(() => {
    if (!open || !pop) return
    pop.style.translate = ''
    const r = pop.getBoundingClientRect()
    const b = bounds()
    const lo = b.left + 8
    const over = r.right - (b.right - 8)
    const shift = over > 0 ? -Math.min(over, r.left - lo) : r.left < lo ? lo - r.left : 0
    if (shift) pop.style.translate = `${Math.round(shift)}px 0`
    const top = root?.getBoundingClientRect().top ?? 0
    if (!up && r.bottom > b.bottom - 8 && top - b.top > b.bottom - r.top) up = true
  })

  /** The edges of the nearest area that clips the note: a scrolling pane or the window. */
  function bounds() {
    for (let el = root?.parentElement; el && el !== document.body; el = el.parentElement) {
      const st = getComputedStyle(el)
      if (st.overflowX !== 'visible' || st.overflowY !== 'visible') {
        // its inside, without a scrollbar
        const box = el.getBoundingClientRect()
        const left = box.left + el.clientLeft
        const top = box.top + el.clientTop
        return { left: Math.max(left, 0), right: Math.min(left + el.clientWidth, window.innerWidth), top: Math.max(top, 0), bottom: Math.min(top + el.clientHeight, window.innerHeight) }
      }
    }
    return { left: 0, right: window.innerWidth, top: 0, bottom: window.innerHeight }
  }
  function place() {
    // a button on the right half of its area opens its text toward the left
    if (!root) return
    const b = bounds()
    right = root.getBoundingClientRect().left > (b.left + b.right) / 2
    up = false
  }
  function enter() {
    clearTimeout(closeTimer)
    if (open) return
    openTimer = setTimeout(() => {
      place()
      hovered = true
    }, 100)
  }
  function leave() {
    clearTimeout(openTimer)
    if (!hovered) return
    closeTimer = setTimeout(() => (hovered = false), 180)
  }
  function toggle() {
    clearTimers()
    if (pinned) {
      pinned = false
      hovered = false
    } else {
      place()
      pinned = true
    }
  }
  function outside(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) {
      clearTimers()
      pinned = false
      hovered = false
    }
  }
  // the keyboard leaving the note closes it, as a pointer leaving it does; a click on the note's own text moves the focus nowhere and keeps it
  function focusOut(e: FocusEvent) {
    if (open && root && e.relatedTarget instanceof Node && !root.contains(e.relatedTarget)) {
      clearTimers()
      pinned = false
      hovered = false
    }
  }
  function key(e: KeyboardEvent) {
    if (open && e.key === 'Escape') {
      clearTimers()
      pinned = false
      hovered = false
      // the keyboard comes back from inside the note or from nowhere, never from another open menu
      const at = document.activeElement
      if (!at || at === document.body || root?.contains(at)) button?.focus()
    }
  }
</script>

<svelte:window onpointerdown={outside} onkeydown={key} />

<span class="explain" role="presentation" bind:this={root} onmouseenter={enter} onmouseleave={leave} onfocusout={focusOut}>
  {#if link}
    <button bind:this={button} type="button" class="q link" aria-expanded={open} aria-controls={open ? id : undefined} aria-describedby={open ? id : undefined} onclick={toggle}>{link}</button>
  {:else}
    <button bind:this={button} type="button" class="q" aria-expanded={open} aria-controls={open ? id : undefined} aria-describedby={open ? id : undefined} aria-label={label || t('explain.label')} onclick={toggle}>
      <Icon name="help" size={14} />
    </button>
  {/if}
  {#if open}
    <span bind:this={pop} class="pop" class:right class:up class:wide {id} role="note">
      {#if children}{@render children()}{:else}{text}{/if}
    </span>
  {/if}
</span>

<style>
  .explain {
    position: relative;
    display: inline-flex;
    vertical-align: middle;
  }
  .q {
    display: inline-grid;
    place-items: center;
    width: 20px;
    height: 20px;
    margin: -2px 0;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--ink-3);
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease);
  }
  .q:hover,
  .q[aria-expanded='true'] {
    background: var(--surface-hover);
    color: var(--ink);
  }
  .q.link {
    width: auto;
    height: auto;
    margin: 0;
    padding: 2px 0;
    border-radius: 4px;
    font: inherit;
    font-size: 12.5px;
    font-weight: 520;
    white-space: nowrap;
    color: var(--ink-2);
    text-decoration: underline;
    text-decoration-color: transparent;
    text-underline-offset: 3px;
  }
  .q.link:hover,
  .q.link[aria-expanded='true'] {
    background: transparent;
    color: var(--ink);
    text-decoration-color: var(--hairline-strong);
  }
  .pop {
    position: absolute;
    top: calc(100% + 6px);
    left: -8px;
    z-index: 30;
    width: max-content;
    max-width: min(340px, 80vw);
    padding: 10px 12px;
    border: 0.5px solid var(--hairline-strong);
    border-radius: 11px;
    background: var(--surface);
    box-shadow: var(--shadow-pop);
    color: var(--ink-2);
    font-size: 12.5px;
    font-weight: 400;
    line-height: 1.5;
    letter-spacing: normal;
    text-align: left;
    text-transform: none;
    white-space: normal;
  }
  .pop::before {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    top: -8px;
    height: 8px;
  }
  .pop.up {
    top: auto;
    bottom: calc(100% + 6px);
  }
  .pop.up::before {
    top: auto;
    bottom: -8px;
  }
  .pop.wide {
    max-width: min(390px, 84vw);
  }
  .pop.right {
    left: auto;
    right: -8px;
  }
  .pop :global(p) {
    margin: 0;
  }
  .pop :global(p + p) {
    margin-top: 6px;
  }
</style>
