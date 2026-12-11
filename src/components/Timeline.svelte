<script lang="ts">
  import type { DayData, Segment } from "../lib/api";
  import { fmtClock, fmtDuration } from "../lib/format";
  import { categoryColor } from "../lib/theme";
  import { fmtDayHour } from "../lib/daystart.svelte";

  /** The whole day on one line, from the hour it starts to the same hour next day, session by session. */
  let { day }: { day: DayData } = $props();

  const span = $derived(Math.max(1, day.day_end - day.day_start));
  const pct = (ts: number) => ((ts - day.day_start) / span) * 100;
  const ticks = [0, 3, 6, 9, 12, 15, 18, 21, 24];

  const hasOff = $derived(day.timeline.some((s) => s.kind === "off"));
  const hasAway = $derived(day.timeline.some((s) => s.kind === "away"));
  const drawn = $derived(day.timeline.filter((s) => s.kind !== "untracked"));

  let track: HTMLDivElement | undefined = $state();
  let hover = $state.raw<{ x: number; seg: Segment; below: boolean } | null>(null);

  function onMove(e: PointerEvent) {
    if (!track) return;
    const r = track.getBoundingClientRect();
    const ts = day.day_start + ((e.clientX - r.left) / r.width) * span;
    const seg = day.timeline.find((s) => ts >= s.start && ts < s.end);
    // Not enough room above the line (it is near the top of the window): show the tip underneath.
    hover = seg ? { x: e.clientX - r.left, seg, below: r.top < 110 } : null;
  }

  const reasonLabel: Record<string, string> = { locked: "Screen locked", asleep: "Asleep", display_off: "Display off" };

  function title(s: Segment): string {
    if (s.kind === "session") return s.name ?? s.app ?? "";
    if (s.kind === "off") return reasonLabel[s.reason ?? ""] ?? "Machine idle";
    if (s.kind === "away") return "Away, no input";
    return "Not tracked";
  }

  function detail(s: Segment): string {
    const when = `${fmtClock(s.start)} to ${fmtClock(s.end)}, ${fmtDuration(s.end - s.start)}`;
    return s.kind === "session" ? `${s.category}, ${when}` : when;
  }
</script>

<div class="timeline">
  <div class="plot">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="track" bind:this={track} onpointermove={onMove} onpointerleave={() => (hover = null)} role="img" aria-label="Timeline of the whole day, colored by category">
      {#each ticks.slice(1, -1) as h (h)}
        <span class="grid" style:left="{(h / 24) * 100}%"></span>
      {/each}
      {#each drawn as s (s.start)}
        <span
          class="block {s.kind}"
          class:dim={hover && hover.seg !== s}
          style:left="{pct(s.start)}%"
          style:width="max(2px, {((s.end - s.start) / span) * 100}%)"
          style:background-color={s.kind === "session" ? categoryColor(s.category) : undefined}
        ></span>
      {/each}
      {#if day.is_today}
        <span class="now" style:left="{pct(day.visible_end)}%"><i>Now</i></span>
      {/if}
      {#if hover}
        <div class="tip" style:left="{hover.x}px" class:below={hover.below} class:flip={hover.x > (track?.clientWidth ?? 0) - 220}>
          <strong>{title(hover.seg)}</strong>
          <span>{detail(hover.seg)}</span>
        </div>
      {/if}
    </div>
    <div class="axis" aria-hidden="true">
      {#each ticks as h (h)}
        <span class="tick" class:minor={h % 6 !== 0} class:first={h === 0} class:last={h === 24} style:left="{(h / 24) * 100}%">{fmtDayHour(h)}</span>
      {/each}
    </div>
  </div>

  <ul class="legend">
    {#if hasOff}<li><span class="sw off"></span>Locked, asleep or display off</li>{/if}
    {#if hasAway}<li><span class="sw away"></span>Away, no input</li>{/if}
    <li><span class="sw untracked"></span>Not tracked</li>
  </ul>

  <details class="table-view">
    <summary>Show focus sessions as a list</summary>
    {#if day.focus_sessions.length === 0}
      <p class="none">No focus sessions yet. One needs 25 minutes in a single program.</p>
    {:else}
      <div class="scroll">
        <table>
          <thead><tr><th>From</th><th>To</th><th>Program</th><th>Time in focus</th></tr></thead>
          <tbody>
            {#each day.focus_sessions as f (f.start)}
              <tr>
                <td class="num">{fmtClock(f.start)}</td>
                <td class="num">{fmtClock(f.end)}</td>
                <td><span class="sq" style:background={categoryColor(f.category)}></span>{f.name}</td>
                <td class="num">{fmtDuration(f.seconds)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </details>
</div>

<style>
  .plot {
    position: relative;
  }
  .track {
    position: relative;
    height: 64px;
    background: var(--raised);
    border: 1px solid var(--line);
  }
  .grid {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--line-soft);
  }
  .block {
    position: absolute;
    top: 0;
    bottom: 0;
    box-shadow: inset -1px 0 0 var(--surface);
  }
  .block.dim {
    opacity: 0.4;
  }
  .block.off,
  .sw.off {
    background: repeating-linear-gradient(135deg, #a6a6ae 0 1.5px, transparent 1.5px 6px), #26262b;
  }
  .block.away,
  .sw.away {
    background: radial-gradient(circle, #c8c8ce 0 1px, transparent 1.4px) 0 0 / 6px 6px, #26262b;
  }
  .now {
    position: absolute;
    top: -8px;
    bottom: -8px;
    width: 2px;
    margin-left: -1px;
    background: var(--accent);
    pointer-events: none;
  }
  .now i {
    position: absolute;
    top: -18px;
    left: 50%;
    transform: translateX(-50%);
    font-style: normal;
    font-size: 12px;
    font-weight: 700;
    color: var(--accent);
  }
  .axis {
    position: relative;
    height: 24px;
    margin-top: 8px;
    font-size: 13px;
    color: var(--muted);
  }
  .tick {
    position: absolute;
    transform: translateX(-50%);
    white-space: nowrap;
  }
  .tick.first {
    transform: none;
  }
  .tick.last {
    transform: translateX(-100%);
  }
  @media (max-width: 640px) {
    .tick.minor {
      display: none;
    }
  }
  .tip {
    position: absolute;
    bottom: calc(100% + 14px);
    transform: translateX(-50%);
    display: grid;
    gap: 2px;
    padding: 9px 13px;
    background: var(--tip);
    border: 1px solid var(--tip-line);
    font-size: 14px;
    white-space: nowrap;
    pointer-events: none;
    z-index: 5;
  }
  .tip.below {
    bottom: auto;
    top: calc(100% + 14px);
  }
  .tip.flip {
    transform: translateX(-85%);
  }
  .tip span {
    color: var(--muted);
  }
  .legend {
    list-style: none;
    margin: 18px 0 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 8px 22px;
    font-size: 14px;
    color: var(--muted);
  }
  .legend li {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .sw {
    width: 14px;
    height: 14px;
    display: inline-block;
  }
  .sw.untracked {
    background: var(--raised);
    border: 1px solid var(--line);
  }
  .table-view {
    margin-top: 16px;
    font-size: 14px;
    color: var(--muted);
  }
  .table-view summary {
    cursor: pointer;
    width: fit-content;
  }
  .scroll {
    overflow: auto;
    max-height: 320px;
    margin-top: 10px;
  }
  table {
    border-collapse: collapse;
    width: 100%;
    max-width: 560px;
  }
  th {
    text-align: left;
    font-weight: 600;
    color: var(--muted);
    padding: 6px 14px 6px 0;
    border-bottom: 1px solid var(--line);
  }
  td {
    padding: 5px 14px 5px 0;
    color: var(--text);
    border-bottom: 1px solid var(--line-soft);
  }
  .none {
    margin-top: 8px;
  }
  .sq {
    display: inline-block;
    width: 10px;
    height: 10px;
    margin-right: 10px;
  }
</style>
