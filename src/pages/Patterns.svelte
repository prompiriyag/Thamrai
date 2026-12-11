<script lang="ts">
  import type { ChartConfiguration } from "chart.js";
  import { getPatterns, type PatternRange, type Patterns } from "../lib/api";
  import { fmtClock, fmtClockOfDay, fmtDuration, fmtLongDate, parseYmd } from "../lib/format";
  import { dayOf, dayStart, fmtDayHour } from "../lib/daystart.svelte";
  import { AXIS, BAR, BAR_HIGHLIGHT, GRID, TOOLTIP } from "../lib/theme";
  import Chart from "../components/Chart.svelte";
  import Empty from "../components/Empty.svelte";
  import HourHeatmap from "../components/HourHeatmap.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Section from "../components/Section.svelte";
  import Segmented from "../components/Segmented.svelte";

  let range = $state<PatternRange>("last30");
  let data = $state.raw<Patterns | null>(null);
  let error = $state<string | null>(null);
  let seq = 0;

  async function load() {
    const mine = ++seq;
    try {
      const d = await getPatterns(range);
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
    load();
    const timer = setInterval(load, 60000);
    window.addEventListener("focus", load);
    return () => {
      clearInterval(timer);
      window.removeEventListener("focus", load);
    };
  });

  const shortDate = (s: string) => parseYmd(s).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" });

  const switchConfig = $derived.by((): ChartConfiguration | null => {
    if (!data) return null;
    const d = data;
    return {
      type: "bar",
      data: {
        labels: d.switches_by_hour.map((_, h) => (h % 3 === 0 ? fmtDayHour(h) : "")),
        datasets: [
          {
            label: "Switches",
            data: d.switches_by_hour,
            backgroundColor: d.switches_by_hour.map((_, h) => (h === d.peak_switch_hour ? BAR_HIGHLIGHT : BAR)),
            borderSkipped: "bottom",
            maxBarThickness: 18,
          },
        ],
      },
      options: {
        responsive: true,
        maintainAspectRatio: false,
        animation: false,
        scales: {
          x: { grid: { display: false }, border: { color: AXIS }, ticks: { autoSkip: false, maxRotation: 0 } },
          y: { beginAtZero: true, grid: { color: GRID }, border: { display: false }, ticks: { maxTicksLimit: 5 } },
        },
        plugins: {
          legend: { display: false },
          tooltip: {
            ...TOOLTIP,
            callbacks: {
              title: (items) => fmtDayHour(items[0].dataIndex),
              label: (item) => ` ${item.parsed.y} ${item.parsed.y === 1 ? "switch" : "switches"}`,
            },
          },
        },
      },
    };
  });

  // The active part of an average day, drawn on a 24 hour strip that begins when the day starts.
  const rhythm = $derived(
    data && data.avg_first_active != null && data.avg_last_active != null
      ? { left: (data.avg_first_active / 86400) * 100, width: Math.max(0.8, ((data.avg_last_active - data.avg_first_active) / 86400) * 100) }
      : null,
  );
</script>

<div class="page">
  <PageHeader title="Patterns" subtitle={range === "last30" ? "How you have used the computer over the last 30 days" : "How you have used the computer since you started"}>
    <Segmented
      label="Range"
      value={range}
      options={[
        { value: "last30", label: "Last 30 days" },
        { value: "all", label: "All time" },
      ]}
      onchange={(v) => (range = v)}
    />
  </PageHeader>

  {#if error}
    <p class="error">Could not load patterns. {error}</p>
  {:else if !data}
    <p class="loading">Loading</p>
  {:else if !data.has_data}
    <Empty title="Nothing here yet">Patterns show up once Thamrai has recorded a few days of use.</Empty>
  {:else}
    <Section title="When you use the computer" description="Average time in each hour, by day of the week. Brighter squares are busier.">
      <div class="panel"><HourHeatmap cells={data.heatmap} counts={data.heatmap_days} /></div>
    </Section>

    <div class="columns">
      <Section title="Daily rhythm" description="When your day usually starts and ends.">
        <div class="panel">
          <div class="pair">
            <div>
              <span class="label">First active</span>
              <span class="value num">{data.avg_first_active != null ? fmtClockOfDay(data.avg_first_active + dayStart.hour * 3600) : "-"}</span>
            </div>
            <div>
              <span class="label">Last active</span>
              <span class="value num">{data.avg_last_active != null ? fmtClockOfDay(data.avg_last_active + dayStart.hour * 3600) : "-"}</span>
            </div>
          </div>
          {#if rhythm}
            <div class="strip" role="img" aria-label="Typical active hours of the day">
              <span class="span" style:left="{rhythm.left}%" style:width="{rhythm.width}%"></span>
            </div>
            <div class="strip-axis" aria-hidden="true">{#each [0, 6, 12, 18, 24] as h (h)}<span>{fmtDayHour(h)}</span>{/each}</div>
          {/if}
          <p class="note">Averages over {data.days_with_data} {data.days_with_data === 1 ? "day" : "days"} with activity.</p>
        </div>
      </Section>

      <Section title="Focus" description="25 minutes or more in one program.">
        <div class="panel">
          {#if data.focus_count > 0}
            <div class="trio">
              <div><span class="label">Sessions</span><span class="value num">{data.focus_count}</span></div>
              <div><span class="label">Total</span><span class="value num">{fmtDuration(data.focus_total)}</span></div>
              <div><span class="label">Average</span><span class="value num">{fmtDuration(data.focus_average)}</span></div>
            </div>
            {#if data.best_focus_day}
              <p class="note">Best focus day: {shortDate(data.best_focus_day.date)}, with {fmtDuration(data.best_focus_day.seconds)}.</p>
            {/if}
          {:else}
            <p class="note first">No focus sessions yet. One counts after 25 minutes in a single program.</p>
          {/if}
        </div>
      </Section>
    </div>

    <Section title="App switching" description="How often you changed program, by hour of the day.">
      <div class="panel">
        <p class="switch-head">
          <span class="value num">{data.switch_total.toLocaleString("en-US")}</span>
          <span class="note inline">
            switches, about {Math.round(data.switch_per_day)} per active day.
            {#if data.peak_switch_hour != null}Most often around {fmtDayHour(data.peak_switch_hour)}.{/if}
          </span>
        </p>
        {#if switchConfig}
          <Chart config={switchConfig} label="Number of app switches by hour of day" height={220} />
        {/if}
      </div>
    </Section>

    <Section title="Records" description={range === "all" ? "Your highs since you started." : "Your highs in the last 30 days."}>
      <dl class="records">
        <div>
          <dt>Longest day</dt>
          <dd>{#if data.longest_day}<strong class="num">{fmtDuration(data.longest_day.seconds)}</strong> on {shortDate(data.longest_day.date)}{:else}-{/if}</dd>
        </div>
        <div>
          <dt>Longest single session</dt>
          <dd>
            {#if data.longest_session}
              <strong class="num">{fmtDuration(data.longest_session.seconds)}</strong> in {data.longest_session.name}, on
              {fmtLongDate(parseYmd(dayOf(data.longest_session.start))).split(",").slice(1).join(",").trim()}, from {fmtClock(data.longest_session.start)}
            {:else}-{/if}
          </dd>
        </div>
        <div>
          <dt>{range === "all" ? "Top program of all time" : "Top program"}</dt>
          <dd>{#if data.top_app}<strong>{data.top_app.name}</strong>, <span class="num">{fmtDuration(data.top_app.seconds)}</span>{:else}-{/if}</dd>
        </div>
      </dl>
    </Section>
  {/if}
</div>

<style>
  .label {
    display: block;
    color: var(--muted);
    font-size: 13px;
    margin-bottom: 2px;
  }
  .trio .value {
    font-size: 24px;
    white-space: nowrap;
  }
  .value {
    font-family: var(--font-display);
    font-size: 30px;
    font-weight: 500;
    letter-spacing: -0.025em;
    line-height: 1.1;
  }
  .pair,
  .trio {
    display: grid;
    gap: 16px;
  }
  .pair {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .trio {
    grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
  }
  .note {
    color: var(--muted);
    font-size: 13px;
    margin-top: 16px;
  }
  .note.first {
    margin-top: 0;
  }
  .note.inline {
    margin: 0;
    font-size: 14px;
  }
  .strip {
    position: relative;
    height: 12px;
    margin-top: 22px;
    background: var(--raised);
  }
  .span {
    position: absolute;
    top: 0;
    bottom: 0;
    background: var(--accent);
  }
  .strip-axis {
    display: flex;
    justify-content: space-between;
    margin-top: 8px;
    font-size: 12px;
    color: var(--faint);
  }
  .switch-head {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px 14px;
    margin-bottom: 14px;
  }
  .records {
    margin: 0;
    display: grid;
    border-top: 1px solid var(--line-soft);
  }
  .records > div {
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr);
    gap: 12px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line-soft);
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  @media (max-width: 520px) {
    .records > div {
      grid-template-columns: minmax(0, 1fr);
      gap: 2px;
    }
  }
</style>
