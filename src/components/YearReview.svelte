<script lang="ts">
  import { getYearReview, type YearReview } from "../lib/api";
  import { fmtClock, fmtDuration, fmtLongDate, monthName, parseYmd } from "../lib/format";
  import { dayOf, fmtDayHour } from "../lib/daystart.svelte";
  import { categoryColor } from "../lib/theme";
  import BarList from "./BarList.svelte";
  import CategoryBreakdown from "./CategoryBreakdown.svelte";
  import Duration from "./Duration.svelte";
  import Empty from "./Empty.svelte";
  import Section from "./Section.svelte";

  let { year, onback }: { year: number; onback: () => void } = $props();

  let r = $state.raw<YearReview | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    r = null;
    error = null;
    getYearReview(year)
      .then((v) => (r = v))
      .catch((e) => (error = String(e)));
  });

  const shortDate = (s: string) => parseYmd(s).toLocaleDateString("en-US", { month: "short", day: "numeric" });
</script>

<div class="review">
  <button class="btn back" onclick={onback}>
    <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true"><path d="M9 2 4 7l5 5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
    Back to {year}
  </button>

  {#if error}
    <p class="error">Could not load the review. {error}</p>
  {:else if !r}
    <p class="loading">Loading</p>
  {:else if !r.has_data}
    <Empty title="Nothing to review for {year}">There is no tracked time in this year yet.</Empty>
  {:else}
    <header class="hero">
      <span class="kicker">Your {year} on the computer</span>
      <div class="total"><Duration secs={r.total} /></div>
      <p class="lede">
        across {r.active_days} {r.active_days === 1 ? "day" : "days"}, about {fmtDuration(r.avg_per_active_day)} on a day you used it.
      </p>
    </header>

    <div class="tiles">
      {#if r.top_apps[0]}
        <div class="tile wide">
          <span class="label">Most used program</span>
          <span class="big">{r.top_apps[0].name}</span>
          <span class="sub">{fmtDuration(r.top_apps[0].seconds)} in {r.top_apps[0].category}</span>
        </div>
      {/if}
      {#if r.top_category}
        <div class="tile">
          <span class="label">Top category</span>
          <span class="big"><i class="dot" style:background={categoryColor(r.top_category.category)}></i>{r.top_category.category}</span>
          <span class="sub">{fmtDuration(r.top_category.seconds)}</span>
        </div>
      {/if}
      {#if r.busiest_month}
        <div class="tile">
          <span class="label">Busiest month</span>
          <span class="big">{monthName(r.busiest_month.month)}</span>
          <span class="sub">{fmtDuration(r.busiest_month.seconds)}</span>
        </div>
      {/if}
      {#if r.busiest_day}
        <div class="tile">
          <span class="label">Busiest day</span>
          <span class="big">{shortDate(r.busiest_day.date)}</span>
          <span class="sub">{fmtDuration(r.busiest_day.seconds)}, a {fmtLongDate(parseYmd(r.busiest_day.date)).split(",")[0]}</span>
        </div>
      {/if}
      {#if r.peak_hour}
        <div class="tile">
          <span class="label">Peak hour</span>
          <span class="big">{fmtDayHour(r.peak_hour.hour)}</span>
          <span class="sub">{fmtDuration(r.peak_hour.seconds)} spent in that hour over the year</span>
        </div>
      {/if}
      <div class="tile wide">
        <span class="label">Focus</span>
        {#if r.focus_count > 0}
          <span class="big">{fmtDuration(r.focus_total)}</span>
          <span class="sub">
            in {r.focus_count} focus {r.focus_count === 1 ? "session" : "sessions"}.
            {#if r.longest_focus}Longest: {fmtDuration(r.longest_focus.seconds)} in {r.longest_focus.name} on {shortDate(dayOf(r.longest_focus.start))}, starting at {fmtClock(r.longest_focus.start)}.{/if}
          </span>
        {:else}
          <span class="big">None</span>
          <span class="sub">A focus session needs 25 minutes in one program.</span>
        {/if}
      </div>
    </div>

    <CategoryBreakdown categories={r.categories} />

    <Section title="Top programs" description="The five you spent the most time in.">
      <div class="panel"><BarList apps={r.top_apps} limit={5} /></div>
    </Section>
  {/if}
</div>

<style>
  .review {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 34px;
  }
  .back {
    width: fit-content;
  }
  .hero {
    display: grid;
    gap: 8px;
  }
  .kicker {
    color: var(--muted);
  }
  .total {
    font-family: var(--font-display);
    font-size: clamp(68px, 12vw, 128px);
    font-weight: 500;
    line-height: 0.92;
    letter-spacing: -0.045em;
  }
  .lede {
    color: var(--muted);
    max-width: 60ch;
    font-size: 15px;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 14px;
  }
  .tile {
    display: grid;
    gap: 4px;
    align-content: start;
    padding: 20px 22px;
    border: 1px solid var(--line-soft);
    background: var(--surface);
    min-width: 0;
  }
  .tile.wide {
    grid-column: span 2;
  }
  .label {
    color: var(--muted);
    font-size: 13px;
  }
  .big {
    font-family: var(--font-display);
    font-size: 30px;
    font-weight: 500;
    letter-spacing: -0.025em;
    line-height: 1.15;
    display: flex;
    align-items: center;
    gap: 10px;
    overflow-wrap: anywhere;
  }
  .dot {
    width: 12px;
    height: 12px;
    display: inline-block;
    flex: none;
  }
  .sub {
    color: var(--muted);
    font-size: 13px;
  }
  @media (max-width: 520px) {
    .tile.wide {
      grid-column: span 1;
    }
  }
</style>
