<script lang="ts">
  import { getDay, type DayData } from "../lib/api";
  import { addDays, fmtClock, fmtDuration, fmtLongDate, parseYmd, ymd } from "../lib/format";
  import BarList from "../components/BarList.svelte";
  import CategoryBreakdown from "../components/CategoryBreakdown.svelte";
  import Duration from "../components/Duration.svelte";
  import Empty from "../components/Empty.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Section from "../components/Section.svelte";
  import Timeline from "../components/Timeline.svelte";
  import { dayStart, fmtDayHour, today } from "../lib/daystart.svelte";

  let date = $state(ymd(today()));
  let day = $state.raw<DayData | null>(null);
  let error = $state<string | null>(null);
  let seq = 0;

  const todayKey = () => ymd(today());
  const isToday = $derived(date === todayKey() || (day?.is_today ?? false));

  async function load() {
    const mine = ++seq;
    try {
      const d = await getDay(date);
      if (mine === seq) {
        day = d;
        error = null;
      }
    } catch (e) {
      if (mine === seq) error = String(e);
    }
  }

  // Reload when the date changes; while looking at today, keep it fresh.
  $effect(() => {
    void date;
    load();
    const timer = date === todayKey() ? setInterval(load, 15000) : undefined;
    window.addEventListener("focus", load);
    return () => {
      if (timer) clearInterval(timer);
      window.removeEventListener("focus", load);
    };
  });

  function step(n: number) {
    const next = ymd(addDays(parseYmd(date), n));
    if (next <= todayKey()) date = next;
  }

  const heading = $derived.by(() => {
    if (!day) return "Today";
    if (day.is_today) return "Today";
    const days = Math.round((parseYmd(todayKey()).getTime() - parseYmd(day.date).getTime()) / 86_400_000);
    return days === 1 ? "Yesterday" : `${days} days ago`;
  });

  // One plain sentence about where the time went.
  const story = $derived.by(() => {
    if (!day || day.apps.length === 0) return "";
    const [a, b] = day.apps;
    return b ? `Mostly ${a.name} and ${b.name}.` : `All of it in ${a.name}.`;
  });

  // Today is compared with what the recent days had tracked by this same time of day, so a
  // half-finished day is not set against whole days. Too early in the day to say, nothing is shown.
  const versus = $derived.by(() => {
    if (!day || day.usual_by_now == null || day.usual_by_now < 300) return null;
    const pct = ((day.total - day.usual_by_now) / day.usual_by_now) * 100;
    const rounded = Math.round(Math.abs(pct));
    const dir = rounded < 3 ? "flat" : pct > 0 ? "up" : "down";
    const text =
      dir === "flat"
        ? "In line with your usual for this time of day"
        : `${rounded}% ${dir === "up" ? "above" : "below"} your usual for this time of day`;
    return { dir, text, usual: fmtDuration(day.usual_by_now) };
  });
</script>

<div class="page">
  <PageHeader title={heading} subtitle={day ? fmtLongDate(parseYmd(day.date)) : " "}>
    {#if !isToday}
      <button class="btn" onclick={() => (date = todayKey())}>Back to today</button>
    {/if}
    <button class="btn icon" aria-label="Previous day" onclick={() => step(-1)}>
      <svg width="16" height="16" viewBox="0 0 14 14" aria-hidden="true"><path d="M9 2 4 7l5 5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="square" /></svg>
    </button>
    <button class="btn icon" aria-label="Next day" disabled={date >= todayKey()} onclick={() => step(1)}>
      <svg width="16" height="16" viewBox="0 0 14 14" aria-hidden="true"><path d="m5 2 5 5-5 5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="square" /></svg>
    </button>
  </PageHeader>

  {#if error}
    <p class="error">Could not load this day. {error}</p>
  {:else if !day}
    <p class="loading">Loading</p>
  {:else if !day.has_any_data}
    <Empty title="Nothing here yet">
      Thamrai notes which program is in front of you. Use your computer as usual and your day will start to fill in within a few minutes.
    </Empty>
  {:else if day.total === 0}
    <Empty title="Nothing tracked on this day">The app was not recording, or the computer was not in use.</Empty>
  {:else}
    <section class="summary">
      <div class="main">
        <span class="caption">{day.is_today ? "Tracked so far today" : "Tracked this day"}</span>
        <span class="total"><Duration secs={day.total} /></span>
        <p class="story">{story}</p>
        {#if versus}
          <p class="versus">
            <span class="mark" aria-hidden="true"></span>
            {versus.text}
          </p>
          <p class="aside num">Usually {versus.usual} by now{#if day.daily_average != null && day.daily_average > 0}. Daily average {fmtDuration(day.daily_average)}{/if}.</p>
        {/if}
      </div>

      <dl class="stats">
        <div>
          <dt>First active</dt>
          <dd class="num">{day.first_active ? fmtClock(day.first_active) : "-"}</dd>
        </div>
        <div>
          <dt>Longest focus</dt>
          <dd class="num">{day.longest_focus ? fmtDuration(day.longest_focus.seconds) : "None yet"}</dd>
          <dd class="sub">{day.longest_focus ? day.longest_focus.name : "A focus needs 25 minutes in one program"}</dd>
        </div>
        <div>
          <dt>App switches</dt>
          <dd class="num">{day.app_switches}</dd>
        </div>
      </dl>
    </section>

    <CategoryBreakdown categories={day.categories} />

    <Section
      title="Your day"
      description="{dayStart.hour === 0 ? 'Midnight to midnight' : `${fmtDayHour(0)} to ${fmtDayHour(0)}`}, colored by category. Hover over it for details."
    >
      <div class="panel"><Timeline {day} /></div>
    </Section>

    <Section title="Programs" description="Where the time went, longest first.">
      <div class="panel"><BarList apps={day.apps} limit={10} /></div>
    </Section>
  {/if}
</div>

<style>
  .summary {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(250px, 340px);
    gap: 32px 56px;
    align-items: start;
  }
  .main {
    display: grid;
    gap: 6px;
    min-width: 0;
  }
  .caption {
    color: var(--muted);
  }
  .total {
    font-family: var(--font-display);
    font-size: clamp(64px, 9vw, 104px);
    font-weight: 700;
    line-height: 0.95;
    letter-spacing: -0.05em;
    margin-bottom: 12px;
  }
  .story {
    font-family: var(--font-display);
    font-size: 24px;
    font-weight: 600;
    letter-spacing: -0.02em;
    line-height: 1.2;
  }
  .versus {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 4px;
  }
  .mark {
    flex: none;
    width: 10px;
    height: 10px;
    background: var(--accent);
  }
  .aside {
    color: var(--muted);
    font-size: 14px;
  }
  .stats {
    margin: 0;
    border-top: 1px solid var(--line);
  }
  .stats > div {
    display: grid;
    gap: 1px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  dt {
    color: var(--muted);
    font-size: 14px;
  }
  dd {
    margin: 0;
    font-family: var(--font-display);
    font-size: 26px;
    font-weight: 600;
    letter-spacing: -0.02em;
    line-height: 1.2;
  }
  dd.sub {
    font-family: var(--font);
    font-size: 14px;
    font-weight: 400;
    letter-spacing: 0;
    color: var(--muted);
  }
  @media (max-width: 900px) {
    .summary {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
