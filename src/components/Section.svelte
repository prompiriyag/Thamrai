<script lang="ts">
  let { title, description, children }: { title: string; description?: string; children?: import("svelte").Snippet } = $props();
</script>

<section class="section">
  <header>
    <h2>{title}</h2>
    {#if description}<p>{description}</p>{/if}
  </header>
  {@render children?.()}
</section>
