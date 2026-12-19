<script lang="ts">
  import type { Snippet } from 'svelte'
  import { t } from '../lib/i18n.svelte'
  import ErrorDetails from './ErrorDetails.svelte'

  // shared five-question in-card consent panel for features that edit files, send requests or run in the background
  let {
    title,
    when,
    scope,
    files,
    paths = [],
    filesExtra,
    requests,
    off,
    okLabel,
    busy = false,
    error = '',
    errorDetail = null,
    errorLink = null,
    errorLinkLabel = null,
    onconfirm,
    oncancel,
  }: {
    title: string
    when: string
    scope: string
    files?: string
    paths?: string[]
    filesExtra?: Snippet
    requests: string
    off: string
    okLabel: string
    busy?: boolean
    error?: string
    errorDetail?: string | null
    errorLink?: string | null
    errorLinkLabel?: string | null
    onconfirm: (e: MouseEvent) => void
    oncancel: (e: MouseEvent) => void
  } = $props()
</script>

<div class="inset ask" role="group" aria-label={title}>
  <div class="ask-head">
    <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" /><path d="M14 3v5h5M12 12v5M9.5 14.5h5" /></svg>
    <b>{title}</b>
  </div>
  <dl class="facts">
    <div class="fact">
      <dt>{t('consent.q.when')}</dt>
      <dd>{when}</dd>
    </div>
    <div class="fact">
      <dt>{t('consent.q.scope')}</dt>
      <dd>{scope}</dd>
    </div>
    <div class="fact">
      <dt>{t('consent.q.files')}</dt>
      <dd>
        {#if files}<span>{files}</span>{/if}
        {#each paths as p (p)}<code>{p}</code>{/each}
        {@render filesExtra?.()}
      </dd>
    </div>
    <div class="fact">
      <dt>{t('consent.q.requests')}</dt>
      <dd>{requests}</dd>
    </div>
    <div class="fact">
      <dt>{t('consent.q.off')}</dt>
      <dd>{off}</dd>
    </div>
  </dl>
  {#if error}
    {#if errorDetail || errorLink}
      <ErrorDetails summary={error} detail={errorDetail} link={errorLink} linkLabel={errorLinkLabel} variant="callout" role="alert" />
    {:else}
      <p class="error small" role="alert">{error}</p>
    {/if}
  {/if}
  <div class="actions">
    <button class="btn" disabled={busy} onclick={oncancel}>{t('common.cancel')}</button>
    <button class="btn primary" disabled={busy} onclick={onconfirm}>{okLabel}</button>
  </div>
</div>

<style>
  .ask {
    display: grid;
    gap: 14px;
    padding: 18px 20px;
    border-radius: 12px;
    background: var(--stage);
    border: 0.5px solid var(--hairline-strong);
  }
  .ask-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .ask-head svg {
    flex: none;
    color: var(--tint-ink, var(--accent));
  }
  .ask-head b {
    font-size: 14px;
    font-weight: 600;
  }
  .facts {
    margin: 0;
    display: grid;
    gap: 10px;
  }
  .fact {
    display: grid;
    grid-template-columns: minmax(150px, 210px) minmax(0, 1fr);
    gap: 4px 14px;
    font-size: 12.5px;
    line-height: 1.45;
  }
  dt {
    color: var(--ink-3);
    font-weight: 500;
  }
  dd {
    margin: 0;
    color: var(--ink-2);
    display: grid;
    gap: 6px;
    justify-items: start;
    min-width: 0;
  }
  code {
    max-width: 100%;
    padding: 3px 9px;
    border-radius: 7px;
    background: var(--surface-2);
    color: var(--ink-2);
    font: 12px ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
    overflow-wrap: anywhere;
  }
  .error {
    margin: 0;
    color: var(--bad-ink);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .actions {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    justify-self: end;
    gap: 8px;
  }
  .actions .btn {
    justify-content: center;
  }
  @container main (max-width: 680px) {
    .fact {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
