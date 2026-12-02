<script lang="ts" module>
  export type SelectOption = { value: string; label: string; sub?: string; disabled?: boolean }
</script>

<script lang="ts">
  // The list floats above everything so a scrolling card never clips it.
  import { tick } from 'svelte'
  import Icon from './Icon.svelte'
  import { searchKey, t } from '../lib/i18n.svelte'

  // outside any container-query ancestor (which would anchor position: fixed) and outside the label
  function portal(node: HTMLElement) {
    document.body.appendChild(node)
    return { destroy: () => node.remove() }
  }

  let {
    value = $bindable(''),
    options,
    label,
    onchange,
    searchable = undefined,
    disabled = false,
    placeholder = '',
    minWidth = 0,
    id = undefined,
    prefix = '',
  }: {
    value?: string
    options: SelectOption[]
    /** Accessible name only; visible labels stay outside. */
    label: string
    onchange?: (value: string) => void
    searchable?: boolean
    disabled?: boolean
    placeholder?: string
    minWidth?: number
    id?: string
    /** A short visible word before the value, such as the filter's name. */
    prefix?: string
  } = $props()

  const uid = `sel-${Math.random().toString(36).slice(2, 9)}`
  let open = $state(false)
  let query = $state('')
  let active = $state(0)
  let trigger: HTMLButtonElement | undefined = $state()
  let list: HTMLUListElement | undefined = $state()
  let search: HTMLInputElement | undefined = $state()
  let pos = $state({ left: 0, top: 0, width: 0, maxHeight: 300, up: false })

  const withSearch = $derived(searchable ?? options.length > 8)
  const current = $derived(options.find((o) => o.value === value))
  const shown = $derived(query.trim() ? options.filter((o) => searchKey(`${o.label} ${o.sub ?? ''}`).includes(searchKey(query.trim()))) : options)

  function place() {
    if (!trigger) return
    const r = trigger.getBoundingClientRect()
    const below = window.innerHeight - r.bottom - 8
    const above = r.top - 8
    const up = below < 220 && above > below
    const width = Math.max(r.width, minWidth, 180)
    pos = {
      left: Math.max(8, Math.min(r.left, window.innerWidth - width - 8)),
      top: up ? r.top - 4 : r.bottom + 4,
      width,
      maxHeight: Math.max(140, Math.min(320, up ? above : below)),
      up,
    }
  }
  async function show() {
    if (disabled || open) return
    query = ''
    place()
    open = true
    // the chosen option, else the first that can be chosen
    const at = shown.findIndex((o) => o.value === value)
    active = at >= 0 ? at : usable(0, 1)
    await tick()
    // the list is as wide as its longest option: keep it inside the window
    const pop = document.getElementById(`${uid}-pop`)
    if (pop) {
      const w = pop.getBoundingClientRect().width
      if (pos.left + w > window.innerWidth - 8) pos = { ...pos, left: Math.max(8, window.innerWidth - 8 - w) }
    }
    if (withSearch) search?.focus()
    else list?.focus()
    scrollActive()
  }
  function hide(refocus = true) {
    if (!open) return
    open = false
    if (refocus) trigger?.focus()
  }
  function choose(o: SelectOption | undefined) {
    if (!o || o.disabled) return
    if (o.value !== value) {
      // with a handler the owner's value decides, so a pick it refuses or a failed save never shows as chosen
      if (onchange) onchange(o.value)
      else value = o.value
    }
    hide()
  }
  async function scrollActive() {
    await tick()
    list?.querySelector<HTMLElement>(`#${uid}-o${active}`)?.scrollIntoView({ block: 'nearest' })
  }
  /** The first option from `i` on in the direction of `step` that can be picked. */
  function usable(i: number, step: number) {
    for (; i >= 0 && i < shown.length; i += step) if (!shown[i].disabled) return i
    // none can be picked: stay on one that is there
    return Math.max(0, Math.min(active, shown.length - 1))
  }
  function move(step: number) {
    if (!shown.length) return
    let i = active
    for (let n = 0; n < shown.length; n++) {
      i = (i + step + shown.length) % shown.length
      if (!shown[i].disabled) break
    }
    active = i
    scrollActive()
  }

  let typed = ''
  let typedAt = 0
  function onListKey(e: KeyboardEvent) {
    // keys that finish an IME composition belong to the input method
    if (e.isComposing) return
    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault()
        move(1)
        break
      case 'ArrowUp':
        e.preventDefault()
        move(-1)
        break
      case 'Home':
        if (withSearch && e.target === search) return
        e.preventDefault()
        active = usable(0, 1)
        scrollActive()
        break
      case 'End':
        if (withSearch && e.target === search) return
        e.preventDefault()
        active = usable(shown.length - 1, -1)
        scrollActive()
        break
      case 'Enter':
        e.preventDefault()
        choose(shown[active])
        break
      case 'Escape':
        e.preventDefault()
        hide()
        break
      case 'Tab':
        // the list sits at the end of the page, so Tab moves on from the trigger instead
        hide()
        break
      default:
        if (!withSearch && e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
          const now = Date.now()
          typed = now - typedAt > 700 ? e.key : typed + e.key
          typedAt = now
          const i = shown.findIndex((o) => !o.disabled && searchKey(o.label).startsWith(searchKey(typed)))
          if (i >= 0) {
            active = i
            scrollActive()
          }
        }
    }
  }
  function onTriggerKey(e: KeyboardEvent) {
    if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(e.key)) {
      e.preventDefault()
      show()
    }
  }
  $effect(() => {
    if (!open) return
    const outside = (e: PointerEvent) => {
      const el = e.target as Node
      if (!trigger?.contains(el) && !document.getElementById(`${uid}-pop`)?.contains(el)) hide(false)
    }
    const away = (e: Event) => {
      if (!document.getElementById(`${uid}-pop`)?.contains(e.target as Node)) hide(false)
    }
    const resize = () => hide(false)
    // the keyboard going elsewhere (a dialog that opens over the page) takes the list away with it
    const focusAway = (e: FocusEvent) => {
      const el = e.target as Node
      if (!trigger?.contains(el) && !document.getElementById(`${uid}-pop`)?.contains(el)) hide(false)
    }
    document.addEventListener('pointerdown', outside, true)
    document.addEventListener('scroll', away, true)
    document.addEventListener('focusin', focusAway)
    window.addEventListener('resize', resize)
    return () => {
      document.removeEventListener('pointerdown', outside, true)
      document.removeEventListener('scroll', away, true)
      document.removeEventListener('focusin', focusAway)
      window.removeEventListener('resize', resize)
    }
  })
  // typing starts again from the first match, as in the command palette
  let searched = ''
  $effect(() => {
    if (query !== searched) {
      searched = query
      if (query.trim()) active = Math.max(0, shown.findIndex((o) => !o.disabled))
    }
    if (active >= shown.length) active = usable(shown.length - 1, -1)
  })
</script>

<button
  bind:this={trigger}
  {id}
  type="button"
  class="trigger"
  class:open
  role="combobox"
  aria-label={label}
  aria-haspopup="listbox"
  aria-expanded={open}
  aria-controls={open ? `${uid}-list` : undefined}
  {disabled}
  style:min-width={minWidth ? `${minWidth}px` : undefined}
  onclick={() => (open ? hide() : show())}
  onkeydown={onTriggerKey}
>
  {#if prefix}<span class="prefix">{prefix}</span>{/if}
  <span class="value" class:placeholder={!current}>{current ? current.label : placeholder || '—'}</span>
  <span class="chev" aria-hidden="true"><Icon name="chevron" size={14} /></span>
</button>

{#if open}
  <div
    use:portal
    id="{uid}-pop"
    class="pop"
    class:up={pos.up}
    style="left:{pos.left}px; top:{pos.top}px; min-width:{pos.width}px; max-height:{pos.maxHeight}px"
  >
    {#if withSearch}
      <div class="search">
        <Icon name="search" size={14} />
        <input
          bind:this={search}
          bind:value={query}
          type="text"
          placeholder={t('common.search')}
          role="combobox"
          aria-expanded="true"
          aria-autocomplete="list"
          aria-label={t('common.search')}
          aria-controls="{uid}-list"
          aria-activedescendant={shown.length ? `${uid}-o${active}` : undefined}
          onkeydown={onListKey}
          autocomplete="off"
          spellcheck="false"
        />
      </div>
    {/if}
    <ul
      bind:this={list}
      id="{uid}-list"
      role="listbox"
      aria-label={label}
      tabindex="-1"
      aria-activedescendant={shown.length ? `${uid}-o${active}` : undefined}
      onkeydown={onListKey}
    >
      {#each shown as o, i (o.value)}
        <!-- keys are handled by the listbox (aria-activedescendant); a click picks the option -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          id="{uid}-o{i}"
          role="option"
          aria-selected={o.value === value}
          aria-disabled={o.disabled || undefined}
          class:active={i === active}
          class:selected={o.value === value}
          class:disabled={o.disabled}
          onpointerenter={() => !o.disabled && (active = i)}
          onpointerdown={(e) => e.preventDefault()}
          onclick={() => choose(o)}
        >
          <span class="check" aria-hidden="true">{#if o.value === value}<Icon name="check" size={14} />{/if}</span>
          <span class="txt">
            <span class="lbl">{o.label}</span>
            {#if o.sub}<span class="sub">{o.sub}</span>{/if}
          </span>
        </li>
      {:else}
        <li class="none" role="presentation">{t('common.noResults')}</li>
      {/each}
    </ul>
  </div>
{/if}

<style>
  .prefix {
    flex: none;
    color: var(--ink-3);
  }
  .trigger {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 30px;
    max-width: 100%;
    padding: 0 8px 0 11px;
    border-radius: 8px;
    border: 0.5px solid var(--hairline-strong);
    background: var(--surface);
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    text-align: left;
    box-shadow: 0 0.5px 1px rgba(0, 0, 0, 0.04);
    transition:
      border-color var(--dur) var(--ease),
      background var(--dur) var(--ease);
  }
  .trigger:hover:not(:disabled) {
    background: var(--surface-2);
    border-color: var(--axis);
  }
  .trigger.open {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 22%, transparent);
  }
  .trigger:disabled {
    opacity: 0.5;
  }
  .value {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .placeholder {
    color: var(--ink-3);
  }
  .chev {
    display: grid;
    place-items: center;
    color: var(--ink-3);
    transform: rotate(90deg);
    transition: transform var(--dur) var(--ease);
  }
  .open .chev {
    transform: rotate(-90deg);
  }
  .pop {
    position: fixed;
    width: max-content;
    max-width: min(420px, calc(100vw - 16px));
    /* above the page's own menus, below the dialogs */
    z-index: 40;
    display: flex;
    flex-direction: column;
    background: var(--surface);
    border: 0.5px solid var(--hairline-strong);
    border-radius: 11px;
    box-shadow: var(--shadow-pop);
    overflow: hidden;
    animation: drop 120ms var(--ease);
  }
  .pop.up {
    transform: translateY(-100%);
    animation-name: lift;
  }
  @keyframes drop {
    from {
      opacity: 0;
      margin-top: -4px;
    }
  }
  @keyframes lift {
    from {
      opacity: 0;
      margin-top: 4px;
    }
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    border-bottom: 0.5px solid var(--hairline);
    color: var(--ink-3);
    flex: none;
  }
  .search input {
    flex: 1;
    min-width: 0;
    height: 36px;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--ink);
    font-size: 13px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 4px;
    overflow-y: auto;
    outline: none;
    flex: 1;
    min-height: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 30px;
    padding: 5px 8px 5px 4px;
    border-radius: 7px;
    font-size: 13px;
    color: var(--ink);
  }
  li.active {
    background: var(--surface-hover);
  }
  li.selected .lbl {
    font-weight: 600;
  }
  li.disabled {
    opacity: 0.45;
  }
  .check {
    width: 16px;
    flex: none;
    display: grid;
    place-items: center;
    color: var(--accent-text);
  }
  .txt {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .lbl,
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    font-size: 11.5px;
    color: var(--ink-3);
  }
  li.none {
    color: var(--ink-3);
    padding: 8px 10px;
  }
  @media (prefers-reduced-motion: reduce) {
    .pop {
      animation: none;
    }
  }
</style>
