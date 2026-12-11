<script lang="ts">
  import type { CategoryTotal } from "../lib/api";
  import { fmtDuration } from "../lib/format";
  import { categoryColor } from "../lib/theme";

  let { categories }: { categories: CategoryTotal[] } = $props();
  const total = $derived(categories.reduce((s, c) => s + c.seconds, 0));
  const present = $derived(categories.filter((c) => c.seconds > 0));
</script>

<div class="wrap">
  <div class="stack" role="img" aria-label="Time by category">
    {#each present as c (c.category)}
      <span class="seg" style:flex-grow={c.seconds} style:background={categoryColor(c.category)} title="{c.category}: {fmtDuration(c.seconds)}"></span>
    {/each}
  </div>
  <ul>
    {#each present as c (c.category)}
      <li>
        <span class="sq" style:background={categoryColor(c.category)}></span>
        <span class="name">{c.category}</span>
        <span class="time num">{fmtDuration(c.seconds)}</span>
        <span class="pct num">{total > 0 ? Math.round((c.seconds / total) * 100) : 0}%</span>
      </li>
    {/each}
  </ul>
</div>

<style>
  .wrap {
    display: grid;
    gap: 14px;
  }
  .stack {
    display: flex;
    gap: 2px;
    height: 18px;
  }
  .seg {
    min-width: 6px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 8px 28px;
  }
  li {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .sq {
    width: 10px;
    height: 10px;
    align-self: center;
  }
  .time {
    color: var(--muted);
  }
  .pct {
    color: var(--faint);
    font-size: 14px;
  }
</style>
