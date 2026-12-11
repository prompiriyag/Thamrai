<script lang="ts">
  import type { DayTotal } from "../lib/api";
  import { fmtDuration, fmtLongDate, monthName, parseYmd, pad, ymd } from "../lib/format";
  import { DAY_HEAT_STEPS, HEAT_COLORS, heatLevel } from "../lib/theme";
  import HeatLegend from "./HeatLegend.svelte";
  import { today as currentDay } from "../lib/daystart.svelte";

  /**
   * One square per day. `start` and `end` are the first and last day shown. The year view has a
   * column per week and a row per weekday. With `month` it is the usual calendar: a row per week,
   * a column per weekday, filling the width it is given. A day with nothing tracked and a day still
   * to come look the same: an outline with no fill.
   */
  let { start, end, days, month = false }: { start: string; end: string; days: DayTotal[]; month?: boolean } = $props();

  const NAMES = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
  const CELL = $derived(month ? 30 : 12);
  const GAP = $derived(month ? 4 : 3);
  const PITCH = $derived(CELL + GAP);
  const LEFT = $derived(month ? 0 : 34);
  const TOP = 22;

  const byDate = $derived(new Map(days.map((d) => [d.date, d.seconds])));
  const today = ymd(currentDay());

  const cells = $derived.by(() => {
    const out: { date: string; day: number; seconds: number; future: boolean; x: number; y: number }[] = [];
    const first = parseYmd(start);
    const offset = first.getDay();
    const d = new Date(first);
    for (let i = 0; ymd(d) <= end; i++) {
      const date = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
      const week = Math.floor((i + offset) / 7);
      const weekday = (i + offset) % 7;
      const x = LEFT + (month ? weekday : week) * PITCH;
      const y = TOP + (month ? week : weekday) * PITCH;
      out.push({ date, day: d.getDate(), seconds: byDate.get(date) ?? 0, future: date > today, x, y });
      d.setDate(d.getDate() + 1);
    }
    return out;
  });

  const width = $derived(month ? 7 * PITCH - GAP : Math.max(...cells.map((c) => c.x)) + CELL);
  const height = $derived(Math.max(...cells.map((c) => c.y)) + CELL);

  /** Month names above the first week of each month (year view only). */
  const monthLabels = $derived(
    month ? [] : cells.filter((c) => c.day === 1).map((c) => ({ x: c.x, text: monthName(Number(c.date.slice(5, 7)), "short") })),
  );

  let hover = $state<{ x: number; y: number; cell: (typeof cells)[number] } | null>(null);
  let box: HTMLDivElement | undefined = $state();

  function show(e: PointerEvent, cell: (typeof cells)[number]) {
    if (!box) return;
    const r = box.getBoundingClientRect();
    hover = { x: e.clientX - r.left, y: e.clientY - r.top, cell };
  }
</script>

<div class="wrap" bind:this={box}>
  <svg
    viewBox="0 0 {width} {height}"
    role="img"
    aria-label="Calendar of daily tracked time"
  >
    {#each monthLabels as m (m.text + m.x)}
      <text x={m.x} y="13" class="lbl">{m.text}</text>
    {/each}
    {#if month}
      {#each NAMES as n, i (n)}
        <text x={i * PITCH + CELL / 2} y="13" class="lbl mid">{n}</text>
      {/each}
    {:else}
      {#each [1, 3, 5] as r (r)}
        <text x="0" y={TOP + r * PITCH + CELL - 2} class="lbl">{NAMES[r]}</text>
      {/each}
    {/if}
    {#each cells as c (c.date)}
      {@const level = heatLevel(c.seconds, DAY_HEAT_STEPS)}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <rect
        class:empty={level === 0}
        x={level === 0 ? c.x + 0.5 : c.x}
        y={level === 0 ? c.y + 0.5 : c.y}
        width={level === 0 ? CELL - 1 : CELL}
        height={level === 0 ? CELL - 1 : CELL}
        fill={HEAT_COLORS[level]}
        onpointermove={(e) => show(e, c)}
        onpointerleave={() => (hover = null)}
      />
    {/each}
  </svg>

  <HeatLegend />

  {#if hover}
    <div class="tip" style:left="{hover.x}px" style:top="{hover.y}px">
      <strong>{fmtLongDate(parseYmd(hover.cell.date))}</strong>
      <span>{hover.cell.seconds > 0 ? fmtDuration(hover.cell.seconds) : hover.cell.future ? "Not yet" : "Nothing tracked"}</span>
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
  }
  svg {
    display: block;
    width: 100%;
    height: auto;
  }
  rect.empty {
    stroke: var(--line);
    stroke-width: 1;
  }
  .lbl {
    fill: var(--faint);
    font-size: 12px;
    font-family: var(--font);
  }
  .lbl.mid {
    text-anchor: middle;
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
