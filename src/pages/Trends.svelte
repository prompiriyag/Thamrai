<script lang="ts">
  import type { ChartConfiguration } from "chart.js";
  import { getRange, getYear, type RangeData, type YearData } from "../lib/api";
  import { addDays, fmtDuration, fmtShortDate, parseYmd, ymd } from "../lib/format";
  import { AXIS, categoryColor, GRID, SURFACE, TOOLTIP } from "../lib/theme";
  import BarList from "../components/BarList.svelte";
  import CategoryBreakdown from "../components/CategoryBreakdown.svelte";
  import Chart from "../components/Chart.svelte";
  import Empty from "../components/Empty.svelte";
  import CalendarHeatmap from "../components/CalendarHeatmap.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Section from "../components/Section.svelte";
  import Segmented from "../components/Segmented.svelte";
  import YearReviewView from "../components/YearReview.svelte";
  import YearView from "../components/YearView.svelte";
  import { today } from "../lib/daystart.svelte";

  type Mode = "week" | "month" | "year";

  let mode = $state<Mode>("week");
  let anchor = $state(today()); // any day inside the range being shown
  let data = $state.raw<RangeData | null>(null);
  let year = $state(today().getFullYear());
  let yearData = $state.raw<YearData | null>(null);
  let showReview = $state(false);
  let error = $state<string | null>(null);
  let seq = 0;


  /** Weeks start on Sunday. */
  const range = $derived.by(() => {
    if (mode === "week") {
      const start = addDays(anchor, -anchor.getDay());
      return { start, end: addDays(start, 6) };
    }
    const start = new Date(anchor.getFullYear(), anchor.getMonth(), 1, 12);
    const end = new Date(anchor.getFullYear(), anchor.getMonth() + 1, 0, 12);
    return { start, end };
  });

  const label = $derived(
    mode === "year"
      ? String(year)
      : mode === "week"
        ? `${fmtShortDate(range.start)} to ${fmtShortDate(range.end)}, ${range.end.getFullYear()}`
        : range.start.toLocaleDateString("en-US", { month: "long", year: "numeric" }),
  );

  const atPresent = $derived(mode === "year" ? year >= today().getFullYear() : ymd(range.end) >= ymd(today()));
  const atStart = $derived(mode === "year" && yearData?.first_year != null && year <= yearData.first_year);
  const prevName = $derived(mode);

  async function load() {
    const mine = ++seq;
    try {
      if (mode === "year") {
        const y = await getYear(year);
        if (mine === seq) {
          yearData = y;
          error = null;
        }
        return;
      }
      const d = await getRange(ymd(range.start), ymd(range.end));
      if (mine === seq) {
        data = d;
        error = null;
      }
    } catch (e) {
      if (mine === seq) error = String(e);
    }
  }

  $effect(() => {
    void range;
    void mode;
    void year;
    load();
    // Keep a range that includes today fresh.
    const timer = atPresent ? setInterval(load, 30000) : undefined;
    window.addEventListener("focus", load);
    return () => {
      if (timer) clearInterval(timer);
      window.removeEventListener("focus", load);
    };
  });

  function step(n: number) {
    if (mode === "year") year += n;
    else if (mode === "week") anchor = addDays(anchor, 7 * n);
    else anchor = new Date(anchor.getFullYear(), anchor.getMonth() + n, 1, 12);
  }

  function setMode(m: Mode) {
    mode = m;
    anchor = today();
    year = today().getFullYear();
    showReview = false;
    data = null;
    yearData = null;
  }

  const change = $derived.by(() => {
    if (!data?.previous) return null;
    if (data.change_pct == null) return { text: "No earlier data", dir: "none" as const };
    const r = Math.round(Math.abs(data.change_pct));
    if (r < 1) return { text: "No change", dir: "flat" as const };
    return { text: `${r}% ${data.change_pct > 0 ? "more" : "less"}`, dir: data.change_pct > 0 ? ("up" as const) : ("down" as const) };
  });

  const compareNote = $derived.by(() => {
    const p = data?.previous;
    if (!p) return "";
    const full = data!.days.length;
    return p.compared_days < full
      ? `than the first ${p.compared_days} ${p.compared_days === 1 ? "day" : "days"} of the previous ${prevName}`
      : `than the previous ${prevName}`;
  });

  const chartConfig = $derived.by((): ChartConfiguration | null => {
    if (!data) return null;
    const d = data;
    const labels = d.days.map((row) => {
      const date = parseYmd(row.date);
      return mode === "week" ? [date.toLocaleDateString("en-US", { weekday: "short" }), String(date.getDate())] : String(date.getDate());
    });
    return {
      type: "bar",
      data: {
        labels,
        datasets: d.categories.map((c, i) => ({
          label: c,
          data: d.days.map((row) => row.by_category[i] / 3600),
          backgroundColor: categoryColor(c),
          borderColor: SURFACE,
          borderWidth: 2,
          borderSkipped: false,
          maxBarThickness: 24,
          stack: "day",
        })),
      },
      options: {
        responsive: true,
        maintainAspectRatio: false,
        animation: false,
        interaction: { mode: "index", intersect: false },
        scales: {
          x: { stacked: true, grid: { display: false }, border: { color: AXIS }, ticks: { maxRotation: 0, autoSkip: mode === "month", maxTicksLimit: 16 } },
          y: {
            stacked: true,
            beginAtZero: true,
            grid: { color: GRID },
            border: { display: false },
            ticks: { callback: (v) => `${v}h`, maxTicksLimit: 6 },
          },
        },
        plugins: {
          legend: { display: false },
          tooltip: {
            ...TOOLTIP,
            filter: (item) => (item.parsed.y ?? 0) > 0,
            itemSort: (a, b) => b.datasetIndex - a.datasetIndex,
            callbacks: {
              title: (items) => {
                const row = d.days[items[0].dataIndex];
                return `${parseYmd(row.date).toLocaleDateString("en-US", { weekday: "long", month: "short", day: "numeric" })}, ${fmtDuration(row.total)}`;
              },
              label: (item) => ` ${item.dataset.label}  ${fmtDuration((item.parsed.y ?? 0) * 3600)}`,
            },
          },
        },
      },
    };
  });
</script>

<div class="page">
  <PageHeader title="Trends" subtitle={label}>
    <Segmented
      label="Range"
      value={mode}
      options={[
        { value: "week", label: "Week" },
        { value: "month", label: "Month" },
        { value: "year", label: "Year" },
      ]}
      onchange={setMode}
    />
    <button class="btn icon" aria-label="Previous {prevName}" disabled={atStart} onclick={() => step(-1)}>
      <svg width="16" height="16" viewBox="0 0 14 14" aria-hidden="true"><path d="M9 2 4 7l5 5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
    </button>
    <button class="btn icon" aria-label="Next {prevName}" disabled={atPresent} onclick={() => step(1)}>
      <svg width="16" height="16" viewBox="0 0 14 14" aria-hidden="true"><path d="m5 2 5 5-5 5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
    </button>
  </PageHeader>

  {#if error}
    <p class="error">Could not load this range. {error}</p>
  {:else if mode === "year"}
    {#if showReview}
      <YearReviewView {year} onback={() => (showReview = false)} />
    {:else if !yearData}
      <p class="loading">Loading</p>
    {:else}
      <YearView data={yearData} onreview={() => (showReview = true)} />
    {/if}
  {:else if !data}
    <p class="loading">Loading</p>
  {:else if !data.has_data}
    <Empty title={data.has_any_data ? "Nothing tracked in this range" : "Nothing here yet"}>
      {#if data.has_any_data}
        Use the arrows to move to a range with activity.
      {:else}
        Trends appear once Thamrai has recorded some time. Use your computer as usual and check back soon.
      {/if}
    </Empty>
  {:else}
    <div class="facts">
      <div class="fact">
        <span class="label">Total</span>
        <span class="value num">{fmtDuration(data.total)}</span>
      </div>
      <div class="fact">
        <span class="label">Daily average</span>
        <span class="value num">{fmtDuration(data.daily_average)}</span>
        <span class="note">over {data.average_days} {data.average_days === 1 ? "day" : "days"}</span>
      </div>
      <div class="fact">
        <span class="label">Change since last {prevName}</span>
        {#if change}
          <span class="value delta {change.dir}" class:text={change.dir === "none" || change.dir === "flat"}>
            {#if change.dir === "up" || change.dir === "down"}<i class="arrow" aria-hidden="true"></i>{/if}{change.text}
          </span>
          {#if change.dir !== "none"}<span class="note">{compareNote}</span>{/if}
        {:else}
          <span class="value">-</span>
        {/if}
      </div>
    </div>

    <CategoryBreakdown categories={data.category_totals} />

    {#if mode === "month"}
      <div class="month-row">
        <Section title="Every day of the month" description="Brighter days are the days you spent more time on the computer.">
          <div class="panel">
            <CalendarHeatmap start={data.start_date} end={data.end_date} days={data.days.map((d) => ({ date: d.date, seconds: d.total }))} month />
          </div>
        </Section>
        <Section title="Programs" description="Where the time went in this month, longest first.">
          <div class="panel"><BarList apps={data.apps} limit={10} /></div>
        </Section>
      </div>
    {/if}

    <Section title={mode === "week" ? "Each day" : "Each day, by category"} description="Time per day, split by category.">
      <div class="panel">
        {#if chartConfig}
          <Chart config={chartConfig} label="Stacked bars of daily time by category" />
        {/if}
        <details class="table-view">
          <summary>Show as a table</summary>
          <div class="scroll">
            <table>
              <thead>
                <tr><th>Day</th><th>Total</th>{#each data.categories as c (c)}<th>{c}</th>{/each}</tr>
              </thead>
              <tbody>
                {#each data.days as row (row.date)}
                  <tr>
                    <td>{parseYmd(row.date).toLocaleDateString("en-US", { weekday: "short", month: "short", day: "numeric" })}</td>
                    <td class="num">{fmtDuration(row.total)}</td>
                    {#each row.by_category as s, i (i)}<td class="num">{s > 0 ? fmtDuration(s) : "-"}</td>{/each}
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </details>
      </div>
    </Section>

    {#if mode !== "month"}
      <Section title="Programs" description="Where the time went in this {mode}, longest first.">
        <div class="panel"><BarList apps={data.apps} limit={10} /></div>
      </Section>
    {/if}
  {/if}
</div>

<style>
  /* The month calendar and the program list side by side; stacked when the window is narrow. */
  .month-row {
    display: grid;
    grid-template-columns: minmax(300px, 330px) minmax(0, 1fr);
    gap: 32px;
    align-items: start;
  }
  .month-row :global(.section > header) {
    min-height: 80px;
  }
  /* The calendar never stretches past its own width, side by side or stacked. */
  .month-row > :global(.section:first-child) {
    max-width: 330px;
  }
  @media (max-width: 1240px) {
    .month-row {
      grid-template-columns: minmax(0, 1fr);
    }
    .month-row :global(.section > header) {
      min-height: 0;
    }
  }
  .arrow {
    width: 0;
    height: 0;
    border-left: 5px solid transparent;
    border-right: 5px solid transparent;
    flex: none;
  }
  .delta {
    display: inline-flex;
    align-items: center;
    gap: 9px;
  }
  .delta.up .arrow {
    border-bottom: 8px solid var(--text);
  }
  .delta.down .arrow {
    border-top: 8px solid var(--text);
  }
  .value.text {
    font-family: var(--font);
    font-size: 16px;
    font-weight: 500;
    color: var(--muted);
    padding-top: 8px;
  }
  .table-view {
    margin-top: 16px;
    font-size: 13px;
    color: var(--muted);
  }
  .table-view summary {
    cursor: pointer;
    width: fit-content;
  }
  .scroll {
    overflow-x: auto;
    margin-top: 10px;
  }
  table {
    border-collapse: collapse;
    min-width: 100%;
  }
  th {
    text-align: left;
    font-weight: 500;
    color: var(--faint);
    padding: 4px 16px 4px 0;
    white-space: nowrap;
  }
  td {
    padding: 3px 16px 3px 0;
    color: var(--text);
    white-space: nowrap;
  }
</style>
