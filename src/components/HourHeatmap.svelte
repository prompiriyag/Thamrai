<script lang="ts">
  import { fmtDuration } from "../lib/format";
  import { fmtDayHour } from "../lib/daystart.svelte";
  import { HEAT_COLORS, HOUR_HEAT_STEPS, heatLevel } from "../lib/theme";
  import HeatLegend from "./HeatLegend.svelte";

  /** Hour 0 is the hour the day starts at. `cells[weekday][hour]` is seconds in total; `counts[weekday][hour]` how many days went into it. */
  let { cells, counts }: { cells: number[][]; counts: number[][] } = $props();

  const names = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

  /** Average seconds in that hour on that weekday. */
  const avg = $derived(cells.map((row, wd) => row.map((s, h) => (counts[wd][h] > 0 ? s / counts[wd][h] : 0))));

  let hover = $state<{ wd: number; h: number; x: number; y: number } | null>(null);
  let box: HTMLDivElement | undefined = $state();

  function show(e: PointerEvent, wd: number, h: number) {
    if (!box) return;
    const r = box.getBoundingClientRect();
    hover = { wd, h, x: e.clientX - r.left, y: e.clientY - r.top };
  }
</script>

<div class="wrap" bind:this={box}>
  <div class="grid" role="img" aria-label="Average time by weekday and hour of day">
    <span></span>
    {#each Array(24) as _, h (h)}
      <span class="hl">{h % 3 === 0 ? fmtDayHour(h) : ""}</span>
    {/each}
    {#each avg as row, wd (wd)}
      <span class="dl">{names[wd].slice(0, 3)}</span>
      {#each row as v, h (h)}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <span class="cell" class:empty={heatLevel(v, HOUR_HEAT_STEPS) === 0} style:background={HEAT_COLORS[heatLevel(v, HOUR_HEAT_STEPS)]} onpointermove={(e) => show(e, wd, h)} onpointerleave={() => (hover = null)}></span>
      {/each}
    {/each}
  </div>

  <HeatLegend />

  {#if hover}
    <div class="tip" style:left="{hover.x}px" style:top="{hover.y}px">
      <strong>{names[hover.wd]}, {fmtDayHour(hover.h)}</strong>
      <span>{avg[hover.wd][hover.h] > 0 ? `${fmtDuration(avg[hover.wd][hover.h])} on average` : "Nothing tracked"}</span>
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
  }
  .grid {
    display: grid;
    grid-template-columns: 40px repeat(24, minmax(0, 1fr));
    gap: 3px;
  }
  .hl {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: visible;
    height: 18px;
  }
  .dl {
    font-size: 13px;
    color: var(--muted);
    align-self: center;
  }
  .cell {
    aspect-ratio: 1;
    min-height: 12px;
  }
  .cell.empty {
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .tip {
    position: absolute;
    transform: translate(-50%, calc(-100% - 14px));
    display: grid;
    gap: 2px;
    padding: 8px 12px;
    background: var(--tip);
    border: 1px solid var(--tip-line);
    font-size: 13px;
    white-space: nowrap;
    pointer-events: none;
    z-index: 5;
  }
  .tip span {
    color: var(--muted);
  }
</style>
