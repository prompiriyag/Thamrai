<script lang="ts">
  import type { ChartConfiguration } from "chart.js";
  import { getAppDetail, listApps, updateApp, type AppDetail, type AppRow } from "../lib/api";
  import { fmtDuration, parseYmd } from "../lib/format";
  import { fmtDayHour } from "../lib/daystart.svelte";
  import { AXIS, CATEGORY_ORDER, categoryColor, GRID, TOOLTIP } from "../lib/theme";
  import Chart from "../components/Chart.svelte";
  import Empty from "../components/Empty.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Section from "../components/Section.svelte";
  import Toggle from "../components/Toggle.svelte";

  let apps = $state.raw<AppRow[] | null>(null);
  let query = $state("");
  let selected = $state<string | null>(null);
  let detail = $state.raw<AppDetail | null>(null);
  let error = $state<string | null>(null);
  let saveError = $state<string | null>(null);
  let seq = 0;

  const shown = $derived(
    (apps ?? []).filter((a) => {
      const q = query.trim().toLowerCase();
      return q === "" || a.name.toLowerCase().includes(q) || a.app.toLowerCase().includes(q);
    }),
  );

  const shortDate = (d: string) => parseYmd(d).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" });

  async function loadList() {
    try {
      apps = await listApps();
      error = null;
    } catch (e) {
      error = String(e);
    }
  }

  async function loadDetail(app: string) {
    const mine = ++seq;
    try {
      const d = await getAppDetail(app);
      if (mine === seq) detail = d;
    } catch (e) {
      if (mine === seq) {
        detail = null;
        error = String(e);
      }
    }
  }

  $effect(() => {
    loadList();
  });

  $effect(() => {
    if (selected) loadDetail(selected);
    else detail = null;
  });

  async function save(app: string, category: string, excluded: boolean) {
    saveError = null;
    // Show the change right away; the reload below confirms what was stored.
    if (apps) apps = apps.map((a) => (a.app === app ? { ...a, category, excluded } : a));
    if (detail && detail.app === app) detail = { ...detail, category, excluded };
    try {
      await updateApp(app, category, excluded);
    } catch (e) {
      saveError = `Could not save the change. ${e}`;
    }
    await loadList();
    if (selected) await loadDetail(selected);
  }

  type TitleFn = (items: { dataIndex: number }[]) => string;

  function chartOptions(title: TitleFn, seconds: (i: number) => number, thinTicks: boolean): ChartConfiguration["options"] {
    return {
      responsive: true,
      maintainAspectRatio: false,
      animation: false,
      scales: {
        x: { grid: { display: false }, border: { color: AXIS }, ticks: { autoSkip: thinTicks, maxTicksLimit: 10, maxRotation: 0 } },
        y: { beginAtZero: true, grid: { color: GRID }, border: { display: false }, ticks: { callback: (v) => `${v}h`, maxTicksLimit: 5 } },
      },
      plugins: {
        legend: { display: false },
        tooltip: { ...TOOLTIP, callbacks: { title: (items) => title(items), label: (item) => ` ${fmtDuration(seconds(item.dataIndex))}` } },
      },
    };
  }

  const dayConfig = $derived.by((): ChartConfiguration | null => {
    if (!detail) return null;
    const d = detail;
    return {
      type: "bar",
      data: {
        labels: d.last30.map((x) => String(parseYmd(x.date).getDate())),
        datasets: [{ label: "Time", data: d.last30.map((x) => x.seconds / 3600), backgroundColor: categoryColor(d.category), borderSkipped: "bottom", maxBarThickness: 14 }],
      },
      options: chartOptions(
        (items) => parseYmd(d.last30[items[0].dataIndex].date).toLocaleDateString("en-US", { weekday: "short", month: "short", day: "numeric" }),
        (i) => d.last30[i].seconds,
        true,
      ),
    };
  });

  const hourConfig = $derived.by((): ChartConfiguration | null => {
    if (!detail) return null;
    const d = detail;
    return {
      type: "bar",
      data: {
        labels: d.hours.map((_, h) => (h % 3 === 0 ? fmtDayHour(h) : "")),
        datasets: [{ label: "Time", data: d.hours.map((s) => s / 3600), backgroundColor: categoryColor(d.category), borderSkipped: "bottom", maxBarThickness: 18 }],
      },
      options: chartOptions((items) => fmtDayHour(items[0].dataIndex), (i) => d.hours[i], false),
    };
  });
</script>

<div class="page">
  <PageHeader title="Apps" subtitle="Every program Thamrai has seen. Pick one to set its category or stop tracking it." />

  {#if error}
    <p class="error">Could not load programs. {error}</p>
  {:else if !apps}
    <p class="loading">Loading</p>
  {:else if apps.length === 0}
    <Empty title="No programs yet">Programs appear here as soon as Thamrai sees them in front of you.</Empty>
  {:else}
    <div class="layout" class:has-selection={selected !== null}>
      <div class="list">
        <input class="search" type="search" placeholder="Search programs" aria-label="Search programs" bind:value={query} />
        {#if shown.length === 0}
          <p class="none">No program matches "{query}".</p>
        {:else}
          <ul>
            {#each shown as a (a.app)}
              {@const color = categoryColor(a.category)}
              <li>
                <button class="row" class:active={selected === a.app} onclick={() => (selected = a.app)}>
                  <span class="sq" style:background={color} aria-hidden="true"></span>
                  <span class="names">
                    <span class="name">{a.name}</span>
                    <span class="exe">{a.category}{a.excluded ? ", not tracked" : ""}</span>
                  </span>
                  <span class="time num">{fmtDuration(a.total)}</span>
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      <div class="detail">
        {#if !detail}
          <div class="placeholder">Select a program to see how you use it.</div>
        {:else}
          <div class="head">
            <button class="btn small back" onclick={() => (selected = null)}>Back to the list</button>
            <div class="title">
              <span class="sq big" style:background={categoryColor(detail.category)} aria-hidden="true"></span>
              <div>
                <h2>{detail.name}</h2>
                <p class="exe-line">{detail.app}</p>
              </div>
            </div>
          </div>

          <Section title="Settings for this program" description="Changes apply to every page straight away.">
            <div class="panel settings">
              <div class="field">
                <span class="label" id="cat-label">Category</span>
                <div class="chips" role="radiogroup" aria-labelledby="cat-label">
                  {#each CATEGORY_ORDER as c (c)}
                    <button
                      class="chip"
                      class:on={detail.category === c}
                      role="radio"
                      aria-checked={detail.category === c}
                      onclick={() => save(detail!.app, c, detail!.excluded)}
                    >
                      <i style:background={categoryColor(c)}></i>{c}
                    </button>
                  {/each}
                </div>
              </div>
              <div class="field row-field">
                <div>
                  <span class="label">Don't track</span>
                  <p class="hint">{detail.excluded ? "Time in this program is not being recorded." : "Turn on to stop recording time in this program."}</p>
                </div>
                <Toggle checked={detail.excluded} label="Don't track {detail.name}" onchange={(v) => save(detail!.app, detail!.category, v)} />
              </div>
              {#if saveError}<p class="error">{saveError}</p>{/if}
            </div>
          </Section>

          <div class="facts">
            <div class="fact"><span class="label">All-time total</span><span class="value num">{fmtDuration(detail.total)}</span></div>
            <div class="fact"><span class="label">First used</span><span class="value">{detail.first_used ? shortDate(detail.first_used) : "-"}</span></div>
            <div class="fact"><span class="label">Last used</span><span class="value">{detail.last_used ? shortDate(detail.last_used) : "-"}</span></div>
          </div>

          <Section title="Last 30 days" description="Time in this program each day.">
            <div class="panel">{#if dayConfig}<Chart config={dayConfig} label="Bar chart of daily time in this program over the last 30 days" height={200} />{/if}</div>
          </Section>
          <Section title="Time of day" description="When you tend to use it, adding up every day so far.">
            <div class="panel">{#if hourConfig}<Chart config={hourConfig} label="Bar chart of time in this program by hour of day" height={200} />{/if}</div>
          </Section>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .layout {
    display: grid;
    grid-template-columns: minmax(250px, 320px) minmax(0, 1fr);
    gap: 32px;
    align-items: start;
  }
  .list {
    display: grid;
    gap: 12px;
    position: sticky;
    top: 0;
  }
  .search {
    width: 100%;
    background: var(--surface);
    border: 1px solid var(--line);
    padding: 9px 12px;
    color: var(--text);
    font: inherit;
  }
  .search::placeholder {
    color: var(--faint);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 2px;
    max-height: calc(100vh - 230px);
    overflow-y: auto;
  }
  .none {
    color: var(--faint);
  }
  .row {
    all: unset;
    box-sizing: border-box;
    width: 100%;
    display: grid;
    grid-template-columns: 14px minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    padding: 8px 10px;
    cursor: pointer;
  }
  .row:hover {
    background: var(--surface);
  }
  .row.active {
    background: var(--raised);
    box-shadow: inset 3px 0 0 var(--accent);
  }
  .row:focus-visible {
    outline: 2px solid var(--white);
  }
  .sq {
    width: 12px;
    height: 12px;
    justify-self: center;
  }
  .sq.big {
    width: 22px;
    height: 22px;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  .name,
  .exe {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .exe {
    color: var(--faint);
    font-size: 12px;
  }
  .time {
    color: var(--muted);
    font-size: 13px;
  }
  .detail {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 30px;
  }
  .placeholder {
    color: var(--muted);
    padding: 60px 20px;
    border: 1px dashed var(--line);
    text-align: center;
  }
  .title {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  h2 {
    font-family: var(--font-display);
    font-size: 28px;
    font-weight: 600;
    letter-spacing: -0.025em;
    line-height: 1.1;
  }
  .exe-line {
    color: var(--faint);
    font-size: 13px;
    margin-top: 2px;
  }
  .back {
    display: none;
    margin-bottom: 16px;
  }
  .settings {
    display: grid;
    gap: 20px;
  }
  .field {
    display: grid;
    gap: 10px;
  }
  .row-field {
    grid-auto-flow: column;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    padding-top: 18px;
    border-top: 1px solid var(--line-soft);
  }
  .label {
    display: block;
    font-weight: 600;
  }
  .hint {
    color: var(--muted);
    font-size: 13px;
    margin-top: 2px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .chip {
    all: unset;
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 6px 14px 6px 11px;
    border: 1px solid var(--line);
    color: var(--muted);
    cursor: pointer;
  }
  .chip i {
    width: 10px;
    height: 10px;
    display: inline-block;
  }
  .chip:hover {
    color: var(--text);
    border-color: #6a6a73;
  }
  .chip.on {
    color: var(--text);
    background: var(--raised);
    border-color: var(--white);
    font-weight: 600;
  }
  .chip:focus-visible {
    outline: 2px solid var(--white);
    outline-offset: 2px;
  }
  .detail :global(.facts .value) {
    font-size: 22px;
    white-space: nowrap;
  }
  .detail :global(.facts .fact + .fact) {
    padding-left: 18px;
  }
  @media (max-width: 860px) {
    .layout {
      grid-template-columns: minmax(0, 1fr);
    }
    .list {
      position: static;
    }
    ul {
      max-height: none;
    }
    .layout.has-selection .list {
      display: none;
    }
    .layout:not(.has-selection) .detail {
      display: none;
    }
    .back {
      display: inline-flex;
    }
  }
</style>
