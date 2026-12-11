<script lang="ts">
  let { title, children }: { title: string; children?: import("svelte").Snippet } = $props();
</script>

<div class="empty">
  <span class="mark" aria-hidden="true"></span>
  <h2>{title}</h2>
  <p>{@render children?.()}</p>
</div>

<style>
  .empty {
    display: grid;
    justify-items: center;
    text-align: center;
    gap: 6px;
    padding: 64px 24px;
    border: 1px dashed var(--line);
    color: var(--muted);
  }
  .mark {
    width: 40px;
    height: 4px;
    margin-bottom: 14px;
    background: var(--accent);
  }
  h2 {
    font-family: var(--font-display);
    font-size: 21px;
    font-weight: 700;
    letter-spacing: -0.018em;
    color: var(--text);
  }
  p {
    max-width: 46ch;
  }
</style>
