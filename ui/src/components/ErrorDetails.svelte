<script lang="ts">
  import { api } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'

  let {
    summary = '',
    detail = null,
    link = null,
    linkLabel = null,
    variant = 'inline',
    tone = 'bad',
    role,
  }: {
    summary?: string
    detail?: string | null
    link?: string | null
    linkLabel?: string | null
    variant?: 'inline' | 'callout'
    tone?: 'bad' | 'subtle'
    role?: 'alert' | 'status'
  } = $props()

  let open = $state(false)
  $effect(() => {
    void detail
    open = false
  })
</script>

{#if variant === 'callout'}
  <div class="err-box small" role={role ?? 'alert'}>
    <span class="err-icon" aria-hidden="true"><Icon name="warning" size={15} /></span>
    <div class="err-body">
      {#if summary}<p class="err-text">{summary}</p>{/if}
      {#if link || detail}
        <div class="err-actions">
          {#if link}
            <button type="button" class="btn small" onclick={() => Promise.resolve(api.openUrl(link)).catch(() => {})}><Icon name="external" size={13} />{linkLabel ?? t('cap.err.openLink')}</button>
          {/if}
          {#if detail}
            <button type="button" class="btn small ghost" aria-expanded={open} onclick={() => (open = !open)}>
              {t(open ? 'cap.err.hideDetails' : 'cap.err.details')}
            </button>
          {/if}
        </div>
        {#if detail && open}
          <pre class="err-detail">{detail}</pre>
        {/if}
      {/if}
    </div>
  </div>
{:else}
  <div class="err-inline small" role={summary ? role : undefined}>
    {#if summary || link || detail}
      <div class="err-line">
        {#if summary}<span class="err-summary" class:bad={tone === 'bad'} class:subtle={tone === 'subtle'}>{summary}</span>{/if}
        {#if link}
          <button type="button" class="err-toggle" onclick={() => Promise.resolve(api.openUrl(link)).catch(() => {})}><Icon name="external" size={12} />{linkLabel ?? t('cap.err.openLink')}</button>
        {/if}
        {#if detail}
          <button type="button" class="err-toggle" aria-expanded={open} onclick={() => (open = !open)}>
            {t(open ? 'cap.err.hideDetails' : 'cap.err.details')}
          </button>
        {/if}
      </div>
    {/if}
    {#if detail && open}
      <pre class="err-detail">{detail}</pre>
    {/if}
  </div>
{/if}

<style>
  .err-box {
    padding: 10px 12px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--serious) 10%, transparent);
    border: 0.5px solid color-mix(in srgb, var(--serious) 28%, transparent);
    display: flex;
    align-items: flex-start;
    gap: 9px;
    min-width: 0;
  }
  .err-icon {
    flex: none;
    color: var(--warn-ink);
    margin-top: 2px;
    display: grid;
  }
  .err-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .err-text {
    margin: 0;
    line-height: 1.45;
    color: var(--ink);
    overflow-wrap: anywhere;
  }
  .err-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }
  .err-inline {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .err-line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 10px;
    min-width: 0;
  }
  .err-summary {
    min-width: 0;
    overflow-wrap: anywhere;
    line-height: 1.45;
  }
  .err-summary.bad {
    color: var(--bad-ink);
  }
  .err-toggle {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: 12px;
    font-weight: 520;
    color: var(--ink-2);
    white-space: nowrap;
    text-decoration: underline;
    text-decoration-color: transparent;
    text-underline-offset: 3px;
    transition:
      color var(--dur) var(--ease),
      text-decoration-color var(--dur) var(--ease);
  }
  .err-toggle:hover {
    color: var(--ink);
    text-decoration-color: var(--hairline-strong);
  }
  .err-detail {
    margin: 0;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--surface-2);
    border: 0.5px solid var(--hairline);
    color: var(--ink-2);
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 11px;
    line-height: 1.45;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 150px;
    overflow: auto;
  }
</style>
