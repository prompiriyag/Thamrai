<script lang="ts" generics="T extends string">
  let {
    options,
    value,
    label,
    onchange,
  }: { options: { value: T; label: string }[]; value: T; label: string; onchange: (v: T) => void } = $props();
</script>

<div class="seg" role="group" aria-label={label}>
  {#each options as o (o.value)}
    <button class:on={value === o.value} aria-pressed={value === o.value} onclick={() => onchange(o.value)}>{o.label}</button>
  {/each}
</div>

<style>
  .seg {
    display: inline-flex;
    border: 1px solid var(--line);
    padding: 0;
    gap: 0;
  }
  button {
    all: unset;
    box-sizing: border-box;
    cursor: pointer;
    padding: 8px 18px;
    color: var(--muted);
    border-right: 1px solid var(--line);
  }
  button:last-child {
    border-right: 0;
  }
  button:hover:not(.on) {
    color: var(--text);
    background: var(--hover);
  }
  button.on {
    background: var(--accent);
    color: var(--ink);
    font-weight: 600;
  }
  button:focus-visible {
    outline: 2px solid var(--white);
    outline-offset: 1px;
  }
</style>
