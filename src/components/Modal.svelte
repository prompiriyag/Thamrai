<script lang="ts">
  import { onMount } from "svelte";

  let {
    title,
    confirmLabel,
    danger = false,
    busy = false,
    onconfirm,
    oncancel,
    children,
  }: {
    title: string;
    confirmLabel: string;
    danger?: boolean;
    busy?: boolean;
    onconfirm: () => void;
    oncancel: () => void;
    children?: import("svelte").Snippet;
  } = $props();

  let cancelButton: HTMLButtonElement | undefined = $state();

  onMount(() => cancelButton?.focus());

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" && !busy) oncancel();
  }
</script>

<svelte:window onkeydown={onKey} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={() => !busy && oncancel()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="dlg-title" tabindex="-1" onclick={(e) => e.stopPropagation()}>
    <h2 id="dlg-title">{title}</h2>
    <div class="body">{@render children?.()}</div>
    <div class="actions">
      <button class="btn" bind:this={cancelButton} onclick={oncancel} disabled={busy}>Cancel</button>
      <button class="btn" class:danger class:solid={danger} class:primary={!danger} onclick={onconfirm} disabled={busy}>{busy ? "Working" : confirmLabel}</button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(5, 6, 7, 0.66);
    display: grid;
    place-items: center;
    padding: 20px;
    z-index: 50;
  }
  .dialog {
    width: min(440px, 100%);
    background: #1a1a1d;
    border: 1px solid #4a4a52;
    padding: 22px 24px 20px;
    box-shadow: 0 18px 60px rgba(0, 0, 0, 0.55);
  }
  h2 {
    font-family: var(--font-display);
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.015em;
    margin-bottom: 10px;
  }
  .body {
    color: var(--muted);
    display: grid;
    gap: 8px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    margin-top: 20px;
  }
</style>
