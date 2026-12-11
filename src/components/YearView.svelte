<script lang="ts">
  import type { ChartConfiguration } from "chart.js";
  import type { YearData } from "../lib/api";
  import { fmtDuration, monthName } from "../lib/format";
  import { AXIS, BAR, GRID, TOOLTIP } from "../lib/theme";
  import CalendarHeatmap from "./CalendarHeatmap.svelte";
  import Chart from "./Chart.svelte";
  import Empty from "./Empty.svelte";
  import Section from "./Section.svelte";

  let { data, onreview }: { data: YearData; onreview: () => void } = $props();

  const busiest = $derived.by(() => {
    let best = -1;
    data.months.forEach((s, i) => {
      if (s > 0 && (best < 0 || s > data.months[best])) best = i;
    });
    return best < 0 ? null : { name: monthName(best + 1), seconds: data.months[best] };
  });

  const config = $derived.by(
    (): ChartConfiguration => ({
      type: "bar",
      data: {
        labels: data.months.map((_, i) => monthName(i + 1, "short")),
        datasets: [
          { label: "Tracked time", data: data.months.map((s) => s / 3600), backgroundColor: BAR, borderSkipped: "bottom", maxBarThickness: 24 },
        ],
      },
      options: {
        responsive: true,
        maintainAspectRatio: false,
        animation: false,
        scales: {
          x: { grid: { display: false }, border: { color: AXIS } },
          y: { beginAtZero: true, grid: { color: GRID }, border: { display: false }, ticks: { callback: (v) => `${v}h`, maxTicksLimit: 6 } },
        },
        plugins: {
          legend: { display: false },
          tooltip: {
            ...TOOLTIP,
            callbacks: {
              title: (items) => monthName(items[0].dataIndex + 1),
              label: (item) => ` ${fmtDuration(data.months[item.dataIndex])}`,
            },
          },
        },
      },
    }),
  );
</script>

{#if !data.has_data}
  <Empty title={data.has_any_data ? `Nothing tracked in ${data.year}` : "Nothing here yet"}>
    {#if data.has_any_data}
      Use the arrows to move to a year with activity.
    {:else}
      Your year will fill in as Thamrai records time. Check back after a few days of use.
    {/if}
  </Empty>
{:else}
  <div class="facts">
    <div class="fact">
      <span class="label">Total in {data.year}</span>
      <span class="value num">{fmtDuration(data.total)}</span>
    </div>
    <div class="fact">
      <span class="label">Busiest month</span>
      <span class="value">{busiest?.name ?? "-"}</span>
      {#if busiest}<span class="note num">{fmtDuration(busiest.seconds)}</span>{/if}
    </div>
    <div class="fact">
      <span class="label">Days with activity</span>
      <span class="value num">{data.days.length}</span>
    </div>
  </div>

  <button class="review" onclick={onreview}>
    <span class="text">
      <span class="title">Year in Review</span>
      <span class="sub">A summary of {data.year}: your top programs, busiest day, focus time and more.</span>
    </span>
    <span class="go">
      Open
      <svg width="16" height="16" viewBox="0 0 14 14" aria-hidden="true"><path d="m5 2 5 5-5 5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
    </span>
  </button>

  <Section title="Every day of {data.year}" description="Brighter days are the days you spent more time on the computer.">
    <div class="panel"><CalendarHeatmap start="{data.year}-01-01" end="{data.year}-12-31" days={data.days} /></div>
  </Section>

  <Section title="Each month" description="Total tracked time per month.">
    <div class="panel"><Chart {config} label="Bar chart of tracked time per month" /></div>
  </Section>
{/if}

<style>
  .review {
    all: unset;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    cursor: pointer;
    padding: 22px 26px;
    background: #0f2a1b;
    color: var(--text);
    border: 1px solid #1f5a3a;
    border-left: 8px solid var(--accent);
  }
  .review:hover {
    background: #14391f;
    border-color: var(--accent);
  }
  .review:focus-visible {
    outline: 2px solid var(--white);
    outline-offset: 3px;
  }
  .text {
    display: grid;
    gap: 2px;
  }
  .title {
    font-family: var(--font-display);
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .sub {
    color: #b5d4c2;
  }
  .go {
    color: var(--accent);
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: 600;
    white-space: nowrap;
  }
</style>
