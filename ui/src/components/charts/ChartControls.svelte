<script lang="ts">
  import type { ScaleMode } from '../../lib/chartZoom'
  import { t } from '../../lib/i18n.svelte'
  import Icon from '../Icon.svelte'

  let {
    scaleMode = 'zero',
    onscale,
    showScale = true,
    canZoom = true,
    zoomed = false,
    canZoomIn = true,
    rangeText = '',
    onzoomin,
    onzoomout,
    onreset,
  }: {
    scaleMode?: ScaleMode
    onscale?: (mode: ScaleMode) => void
    showScale?: boolean
    canZoom?: boolean
    zoomed?: boolean
    canZoomIn?: boolean
    /** Exact visible slice shown beside the zoom buttons when zoomed in. */
    rangeText?: string
    onzoomin?: () => void
    onzoomout?: () => void
    onreset?: () => void
  } = $props()
</script>

{#if showScale || canZoom}
  <div class="ctrls">
    {#if zoomed && rangeText}
      <span class="range" title={t('chart.zoom.nav')}>{rangeText}</span>
    {/if}
    {#if showScale}
      <div class="pill" role="group" aria-label={t('chart.scale.label')}>
        <button
          type="button"
          class="seg"
          class:on={scaleMode === 'zero'}
          aria-pressed={scaleMode === 'zero'}
          title={t('chart.scale.zeroHelp')}
          onclick={() => onscale?.('zero')}
        >{t('chart.scale.zero')}</button>
        <button
          type="button"
          class="seg"
          class:on={scaleMode === 'fit'}
          aria-pressed={scaleMode === 'fit'}
          title={t('chart.scale.fitHelp')}
          onclick={() => onscale?.('fit')}
        >{t('chart.scale.fit')}</button>
      </div>
    {/if}
    {#if canZoom}
      <div class="pill" role="group" aria-label={t('chart.zoom.hint')}>
        <button
          type="button"
          class="zbtn"
          disabled={!zoomed}
          aria-label={t('chart.zoom.out')}
          title={t('chart.zoom.out')}
          onclick={() => onzoomout?.()}
        ><Icon name="minus" size={12} /></button>
        <button
          type="button"
          class="zbtn"
          disabled={!canZoomIn}
          aria-label={t('chart.zoom.in')}
          title={t('chart.zoom.in')}
          onclick={() => onzoomin?.()}
        ><Icon name="plus" size={12} /></button>
        {#if zoomed}
          <button
            type="button"
            class="zbtn reset"
            aria-label={t('chart.zoom.reset')}
            title={t('chart.zoom.resetHelp')}
            onclick={() => onreset?.()}
          >{t('chart.zoom.reset')}</button>
        {/if}
      </div>
    {/if}
  </div>
{/if}

<style>
  .ctrls {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    margin-left: auto;
  }
  .range {
    display: inline-flex;
    align-items: center;
    height: 24px;
    padding: 0 8px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--accent) 10%, var(--surface-2));
    border: 0.5px solid color-mix(in srgb, var(--accent) 30%, var(--hairline));
    color: var(--ink);
    font-size: 11px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .pill {
    display: inline-flex;
    align-items: center;
    padding: 2px;
    border-radius: 7px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    gap: 1px;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 20px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--ink-2);
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    line-height: 1;
    white-space: nowrap;
    cursor: pointer;
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease);
  }
  button:hover:not(:disabled) {
    color: var(--ink);
    background: var(--surface-hover);
  }
  button:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .seg {
    padding: 0 7px;
  }
  .seg.on {
    background: var(--surface);
    color: var(--ink);
    box-shadow: 0 0.5px 1.5px rgba(0, 0, 0, 0.08);
  }
  .zbtn {
    width: 22px;
    padding: 0;
  }
  .zbtn.reset {
    width: auto;
    padding: 0 7px;
    color: var(--accent-text);
  }
</style>
