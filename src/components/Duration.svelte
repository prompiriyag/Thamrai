<script lang="ts">
  import { durationParts } from "../lib/format";

  let { secs }: { secs: number } = $props();
  const parts = $derived(durationParts(secs));
</script>

<span class="num" aria-label={parts.map((p) => p.n + p.u).join(" ")}>
  {#each parts as p, i (i)}<span class="n">{p.n}</span><span class="u">{p.u}</span>{#if i < parts.length - 1}<span class="gap"></span>{/if}{/each}
</span>

<style>
  .u {
    font-size: 0.4em;
    font-weight: 500;
    color: var(--muted);
    margin-left: 0.18em;
    letter-spacing: 0;
  }
  .gap {
    display: inline-block;
    width: 0.2em;
  }
</style>
