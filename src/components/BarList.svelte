<script lang="ts">
  import type { AppTotal } from "../lib/api";
  import { fmtDuration } from "../lib/format";
  import { categoryColor } from "../lib/theme";

  /** Programs as a ruled table: name, category, time and a bar for the share of the biggest. */
  let { apps, limit = 8 }: { apps: AppTotal[]; limit?: number } = $props();
  const shown = $derived(apps.slice(0, limit));
  const max = $derived(Math.max(1, ...shown.map((a) => a.seconds)));
</script>

<table>
  <thead>
    <tr>
      <th class="name">Program</th>
      <th class="cat">Category</th>
      <th class="time">Time</th>
      <th class="share" aria-label="Share of the longest"></th>
    </tr>
  </thead>
  <tbody>
    {#each shown as a (a.app)}
      {@const color = categoryColor(a.category)}
      <tr>
        <td class="name"><span class="sq" style:background={color}></span><span class="text">{a.name}</span></td>
        <td class="cat">{a.category}</td>
        <td class="time num">{fmtDuration(a.seconds)}</td>
        <td class="share"><span class="track"><span class="fill" style:width="{(a.seconds / max) * 100}%" style:background={color}></span></span></td>
      </tr>
    {/each}
  </tbody>
</table>
{#if apps.length > limit}
  <p class="more">and {apps.length - limit} more</p>
{/if}

<style>
  table {
    width: 100%;
    border-collapse: collapse;
    table-layout: fixed;
  }
  th {
    text-align: left;
    font-weight: 600;
    font-size: 14px;
    color: var(--muted);
    padding: 0 12px 10px 0;
    border-bottom: 2px solid var(--line);
  }
  td {
    padding: 12px 12px 12px 0;
    border-bottom: 1px solid var(--line-soft);
    vertical-align: middle;
  }
  tr:last-child td {
    border-bottom: 0;
    padding-bottom: 0;
  }
  .name {
    width: 38%;
  }
  .name .text {
    display: inline-block;
    max-width: calc(100% - 24px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    vertical-align: bottom;
  }
  .sq {
    display: inline-block;
    width: 10px;
    height: 10px;
    margin-right: 12px;
  }
  .cat {
    width: 18%;
    color: var(--muted);
  }
  .time {
    width: 14%;
    text-align: right;
    padding-right: 24px;
    white-space: nowrap;
  }
  th.time {
    text-align: right;
  }
  .share {
    width: 30%;
  }
  .track {
    display: block;
    height: 8px;
    background: var(--raised);
  }
  .fill {
    display: block;
    height: 100%;
  }
  .more {
    margin-top: 16px;
    color: var(--faint);
    font-size: 14px;
  }
  @media (max-width: 640px) {
    .cat,
    .share {
      display: none;
    }
    .name {
      width: 70%;
    }
    .time {
      width: 30%;
      padding-right: 0;
    }
  }
</style>
