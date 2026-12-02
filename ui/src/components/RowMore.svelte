<script lang="ts" module>
  /** One value of a row; `col` matches the `data-col` of its column's heading. */
  export type MoreItem = { col: string; label: string; value: string; extra?: string }
</script>

<script lang="ts">
  // The values of a row whose columns a narrow page has dropped, behind a button at the row's end.
  import { tick } from 'svelte'
  import Icon from './Icon.svelte'
  import { t } from '../lib/i18n.svelte'

  // above everything, so a scrolling table never clips it, and outside any container-query ancestor
  function portal(node: HTMLElement) {
    document.body.appendChild(node)
    return { destroy: () => node.remove() }
  }

  let { title, sub = '', items }: { title: string; sub?: string; items: MoreItem[] } = $props()

  const id = `more-${Math.random().toString(36).slice(2, 9)}`
  let open = $state(false)
  // it fades out for a moment after closing instead of vanishing
  let leaving = $state(false)
  let leaveTimer: ReturnType<typeof setTimeout> | undefined
  $effect(() => () => clearTimeout(leaveTimer))
  let button: HTMLButtonElement | undefined = $state()
  let hidden = $state<string[]>([])
  let pos = $state({ right: 0, top: 0, up: false, room: 0 })
  // only what the table has dropped at this width; a column in view needs no second place, but a box never opens empty
  const shown = $derived.by(() => {
    const dropped = items.filter((i) => hidden.includes(i.col))
    return dropped.length ? dropped : items
  })

  function dropped() {
    const heads = button?.closest('table')?.querySelectorAll<HTMLElement>('thead th[data-col]') ?? []
    return [...heads].filter((th) => getComputedStyle(th).display === 'none').map((th) => th.dataset.col ?? '')
  }
  function show() {
    if (!button) return
    hidden = dropped()
    const r = button.getBoundingClientRect()
    const below = window.innerHeight - r.bottom
    // about its height: the title lines and a row per value
    const need = (sub ? 64 : 46) + shown.length * 31
    const up = below < need && r.top > below
    // in a short window it keeps 8 px off the edge and scrolls inside instead of running off screen
    const room = Math.max(80, (up ? r.top : below) - 12)
    pos = { right: Math.max(8, window.innerWidth - r.right), top: up ? r.top - 4 : r.bottom + 4, up, room }
    clearTimeout(leaveTimer)
    leaving = false
    open = true
    // a box with more than the window shows takes the focus, so the arrow keys scroll it instead of the page
    void tick().then(() => {
      const box = document.getElementById(id)
      if (open && box && box.scrollHeight > box.clientHeight) box.focus({ preventScroll: true })
    })
  }
  function hide(refocus = false) {
    if (!open) return
    open = false
    leaving = true
    clearTimeout(leaveTimer)
    leaveTimer = setTimeout(() => (leaving = false), 120)
    if (refocus) giveBack()
  }
  // the keyboard goes back to the button, or to the row's first other control once a wider table hides its column
  function giveBack() {
    const cell = button?.closest<HTMLElement>('td, th')
    if (!cell || getComputedStyle(cell).display !== 'none') return button?.focus()
    const controls = button?.closest('tr')?.querySelectorAll<HTMLElement>('a[href], button:not([disabled]), input:not([disabled]), select, textarea, [tabindex]:not([tabindex="-1"])') ?? []
    ;[...controls].find((c) => !cell.contains(c))?.focus()
  }
  $effect(() => {
    if (!open) return
    const inside = (el: EventTarget | null) => el instanceof Node && (button?.contains(el) || document.getElementById(id)?.contains(el))
    const outside = (e: PointerEvent) => {
      if (!inside(e.target)) hide()
    }
    const away = (e: Event) => {
      if (!document.getElementById(id)?.contains(e.target as Node)) hide()
    }
    const focusAway = (e: FocusEvent) => {
      if (!inside(e.target)) hide()
    }
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        hide(true)
      } else if (e.key === 'Tab' && document.getElementById(id)?.contains(document.activeElement)) {
        // the box sits at the page's end but belongs right after its button: Tab goes on from the
        // button, Shift+Tab back to it
        if (e.shiftKey) e.preventDefault()
        hide(true)
      }
    }
    // the box closes as the window changes size; a keyboard in it is not dropped to the page's start
    const resize = () => hide(!!document.getElementById(id)?.contains(document.activeElement))
    document.addEventListener('pointerdown', outside, true)
    document.addEventListener('scroll', away, true)
    document.addEventListener('focusin', focusAway)
    document.addEventListener('keydown', key)
    window.addEventListener('resize', resize)
    return () => {
      document.removeEventListener('pointerdown', outside, true)
      document.removeEventListener('scroll', away, true)
      document.removeEventListener('focusin', focusAway)
      document.removeEventListener('keydown', key)
      window.removeEventListener('resize', resize)
    }
  })
</script>

<button
  bind:this={button}
  type="button"
  class="dots"
  aria-label="{t('table.more')}: {title}{sub ? `, ${sub}` : ''}"
  aria-expanded={open}
  aria-controls={open ? id : undefined}
  aria-describedby={open ? id : undefined}
  onclick={() => (open ? hide() : show())}
>
  <Icon name="more" size={16} />
</button>

{#if open || leaving}
  <div use:portal {id} class="pop" class:up={pos.up} class:leaving={!open} role="note" tabindex="-1" style="right:{pos.right}px; top:{pos.top}px; max-height:{pos.room}px; --room-x:{pos.right + 8}px">
    <span class="title">{title}</span>
    {#if sub}<span class="sub">{sub}</span>{/if}
    <dl>
      {#each shown as i (i.col)}
        <div>
          <dt>{i.label}</dt>
          <dd>{i.value}{#if i.extra}<span class="extra">{i.extra}</span>{/if}</dd>
        </div>
      {/each}
    </dl>
  </div>
{/if}

<style>
  .dots {
    display: inline-grid;
    place-items: center;
    width: 26px;
    height: 26px;
    margin: -4px 0;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink-3);
    vertical-align: middle;
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease);
  }
  .dots:hover,
  .dots[aria-expanded='true'] {
    background: var(--surface-hover);
    color: var(--ink);
  }
  .pop {
    position: fixed;
    width: max-content;
    /* never past the window's left edge, however far from the right it opens */
    min-width: min(220px, calc(100vw - var(--room-x, 16px)));
    max-width: min(320px, calc(100vw - var(--room-x, 16px)));
    box-sizing: border-box;
    /* above the page's own menus, below the dialogs */
    z-index: 40;
    display: flex;
    flex-direction: column;
    padding: 11px 13px 6px;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    border-radius: 11px;
    box-shadow: var(--shadow-pop);
    font-size: 12.5px;
    color: var(--ink);
    text-align: left;
    white-space: normal;
    overflow-y: auto;
    overscroll-behavior: contain;
    /* it grows softly out of the corner by its button */
    transform-origin: top right;
    animation: drop var(--dur) var(--ease);
  }
  .pop.up {
    transform: translateY(-100%);
    transform-origin: bottom right;
    animation-name: lift;
  }
  .pop.leaving {
    pointer-events: none;
    animation: leave 120ms ease-in forwards;
  }
  @keyframes drop {
    from {
      opacity: 0;
      scale: 0.96;
      margin-top: -6px;
    }
  }
  @keyframes lift {
    from {
      opacity: 0;
      scale: 0.96;
      margin-top: 6px;
    }
  }
  @keyframes leave {
    to {
      opacity: 0;
      scale: 0.98;
    }
  }
  .title {
    font-size: 13px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .sub {
    margin-top: 2px;
    font-size: 12px;
    color: var(--ink-3);
  }
  dl {
    margin: 8px 0 0;
  }
  dl > div {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 16px;
    padding: 6px 0;
    border-top: 0.5px solid var(--hairline);
  }
  dt {
    color: var(--ink-3);
  }
  dd {
    margin: 0;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .extra {
    margin-left: 6px;
    color: var(--ink-3);
  }
</style>
