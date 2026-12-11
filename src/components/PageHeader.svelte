<script lang="ts">
  let { title, subtitle, children }: { title: string; subtitle?: string; children?: import("svelte").Snippet } = $props();
</script>

<header class="page-head">
  <div>
    <h1>{title}</h1>
    {#if subtitle}<p class="lede">{subtitle}</p>{/if}
  </div>
  {#if children}<div class="actions">{@render children()}</div>{/if}
</header>
