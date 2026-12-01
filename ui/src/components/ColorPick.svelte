<script lang="ts" module>
  /** A color and its name, which screen readers say instead of the hex code. */
  export type Swatch = [color: string, name: 'orange' | 'green' | 'blue' | 'purple' | 'pink' | 'gray']
</script>

<script lang="ts">
  import { listText, t } from '../lib/i18n.svelte'

  // '' is the theme's accent color
  let {
    value,
    label,
    defaultLabel,
    customLabel,
    swatches,
    onchange,
  }: { value: string; label: string; defaultLabel: string; customLabel: string; swatches: Swatch[]; onchange: (v: string) => void } = $props()
  const isCustom = $derived(!!value && !swatches.some(([c]) => c.toLowerCase() === value.toLowerCase()))
</script>

<div class="row pick" role="group" aria-label={label}>
  {#each [['', ''] as const, ...swatches] as [c, name] (c)}
    {@const said = name ? t(`color.${name}`) : defaultLabel}
    <button class="swatchbtn" class:sel={value.toLowerCase() === c} style="--c:{c || 'var(--accent)'}" aria-label={said} aria-pressed={value.toLowerCase() === c} title={said} onclick={() => onchange(c)}>
      {#if !c}<span aria-hidden="true">A</span>{/if}
    </button>
  {/each}
  <label class="swatchbtn custom" class:sel={isCustom} style={isCustom ? `--c:${value}` : undefined} title={customLabel}>
    <input type="color" class="picker" value={value || '#2f6feb'} aria-label={listText([label, customLabel])} onchange={(e) => onchange(e.currentTarget.value)} />
  </label>
</div>

<style>
  .pick {
    gap: 8px;
    flex: none;
  }
  .swatchbtn {
    position: relative;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    border: 2px solid var(--surface);
    outline: 1px solid var(--hairline-strong);
    background: var(--c);
    display: grid;
    place-items: center;
    color: var(--accent-ink);
    font-size: 10px;
    font-weight: 700;
    padding: 0;
  }
  .swatchbtn.custom {
    background: var(
      --c,
      conic-gradient(from 0deg, #eb6834, #f0b429, #1baf7a, #2f6feb, #8b5cf6, #e87ba4, #eb6834)
    );
  }
  .swatchbtn.sel {
    outline: 2px solid var(--ink);
  }
  /* the swatch's own ring would hide the app's focus ring */
  .swatchbtn:focus-visible,
  .swatchbtn.custom:has(:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .picker {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    border: 0;
    padding: 0;
    cursor: default;
  }
</style>
