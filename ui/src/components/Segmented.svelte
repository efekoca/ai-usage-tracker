<script lang="ts" generics="T extends string">
  let {
    options,
    value = $bindable(),
    label,
    tabs = false,
    id,
    onchange,
  }: {
    options: { value: T; label: string; swatch?: string }[]
    value: T
    label: string
    tabs?: boolean
    /** With `tabs`: each tab is `{id}-tab-{value}` and controls the panel `{id}-panel`. */
    id?: string
    onchange?: (v: T) => unknown
  } = $props()

  let buttons: HTMLButtonElement[] = $state([])
  let root: HTMLDivElement | undefined = $state()
  // with a handler the owner's value decides; a choice it is still saving shows meanwhile, and a failed save puts the saved one back
  let pending: T | null = $state(null)
  const current = $derived(pending ?? value)
  const index = $derived(Math.max(0, options.findIndex((o) => o.value === current)))

  // segments can differ in width (labels vary by language), so the thumb follows the real button
  let thumb = $state({ left: 2, width: 0 })
  function measure() {
    const b = buttons[index]
    if (b) thumb = { left: b.offsetLeft, width: b.offsetWidth }
  }
  $effect(() => {
    void index
    void options.length
    measure()
    if (!root) return
    const ro = new ResizeObserver(measure)
    ro.observe(root)
    return () => ro.disconnect()
  })

  function select(i: number, focus = false) {
    const n = (i + options.length) % options.length
    const o = options[n]
    if (focus) buttons[n]?.focus()
    if (o.value === current) return
    if (!onchange) {
      value = o.value
      return
    }
    const saved = onchange(o.value)
    if (typeof (saved as PromiseLike<unknown> | undefined)?.then !== 'function') return
    pending = o.value
    const done = () => {
      if (pending === o.value) pending = null
    }
    ;(saved as PromiseLike<unknown>).then(done, done)
  }

  // tabs run across, so the up and down keys stay with the page
  function key(e: KeyboardEvent) {
    if (e.key === 'ArrowRight' || (!tabs && e.key === 'ArrowDown')) {
      e.preventDefault()
      select(index + 1, true)
    } else if (e.key === 'ArrowLeft' || (!tabs && e.key === 'ArrowUp')) {
      e.preventDefault()
      select(index - 1, true)
    } else if (e.key === 'Home') {
      e.preventDefault()
      select(0, true)
    } else if (e.key === 'End') {
      e.preventDefault()
      select(options.length - 1, true)
    }
  }
</script>

<div class="seg" role={tabs ? 'tablist' : 'radiogroup'} aria-label={label} tabindex="-1" onkeydown={key} bind:this={root} style="--n:{options.length}">
  <span class="thumb" aria-hidden="true" style="width:{thumb.width}px;transform:translateX({thumb.left - 2}px)"></span>
  {#each options as o, i (o.value)}
    <button
      bind:this={buttons[i]}
      type="button"
      id={tabs && id ? `${id}-tab-${o.value}` : undefined}
      role={tabs ? 'tab' : 'radio'}
      aria-selected={tabs ? o.value === current : undefined}
      aria-checked={tabs ? undefined : o.value === current}
      aria-controls={tabs && id ? `${id}-panel` : undefined}
      tabindex={i === index ? 0 : -1}
      class:on={o.value === current}
      onclick={() => select(i)}>{#if o.swatch}<i class="swatch" style="background:{o.swatch}" aria-hidden="true"></i>{/if}{o.label}</button
    >
  {/each}
</div>

<style>
  .seg {
    position: relative;
    display: inline-grid;
    grid-template-columns: repeat(var(--n), 1fr);
    padding: 2px;
    border-radius: 9px;
    background: var(--surface-hover);
    border: 0.5px solid var(--hairline);
    min-width: max-content;
  }
  /* where room is short each segment takes only its own label's width */
  @container main (max-width: 640px) {
    .seg {
      grid-template-columns: repeat(var(--n), auto);
    }
  }
  .thumb {
    position: absolute;
    top: 2px;
    bottom: 2px;
    left: 2px;
    border-radius: 7px;
    background: var(--surface);
    box-shadow: 0 0.5px 1px rgba(0, 0, 0, 0.12), 0 2px 6px rgba(0, 0, 0, 0.06);
    transition: transform var(--dur) var(--ease);
  }
  button {
    position: relative;
    border: 0;
    background: transparent;
    height: 26px;
    padding: 0 12px;
    border-radius: 7px;
    font-size: 13px;
    font-weight: 500;
    color: var(--ink-2);
    white-space: nowrap;
  }
  .swatch {
    display: inline-block;
    width: 10px;
    height: 10px;
    margin-right: 7px;
    border-radius: 50%;
    vertical-align: -1px;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ink) 35%, transparent);
  }
  button.on {
    color: var(--ink);
  }
  button:not(.on):hover {
    color: var(--ink);
  }
</style>
