<script lang="ts">
  import {
    deleteAllData,
    deletePeriod,
    getDataInventory,
    getDataLocation,
    getSettings,
    openDataFolder,
    setAfkEnabled,
    setAutostart,
    setDayStartHour,
    type Inventory,
    type Settings,
  } from "../lib/api";
  import { fmtBytes, fmtDuration, fmtHour, monthName, parseYmd } from "../lib/format";
  import { dayStart } from "../lib/daystart.svelte";
  import Modal from "../components/Modal.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Section from "../components/Section.svelte";
  import Toggle from "../components/Toggle.svelte";

  let settings = $state.raw<Settings | null>(null);
  let inventory = $state.raw<Inventory | null>(null);
  let location = $state("");
  let error = $state<string | null>(null);
  let message = $state<string | null>(null);
  let busy = $state(false);

  type Pending = { kind: "year" | "month" | "all"; year: number; month: number | null; seconds: number; label: string };
  let pending = $state<Pending | null>(null);

  async function load() {
    try {
      [settings, inventory, location] = await Promise.all([getSettings(), getDataInventory(), getDataLocation()]);
      error = null;
    } catch (e) {
      error = String(e);
    }
  }

  $effect(() => {
    load();
  });

  async function toggleAfk(v: boolean) {
    if (!settings) return;
    settings = { ...settings, afk_enabled: v };
    try {
      await setAfkEnabled(v);
    } catch (e) {
      error = String(e);
    }
    await load();
  }

  async function toggleAutostart(v: boolean) {
    if (!settings) return;
    settings = { ...settings, autostart: v };
    try {
      await setAutostart(v);
    } catch (e) {
      error = `Could not change launch at startup. ${e}`;
    }
    await load();
  }

  // Midnight to 11 AM. Later than that, "today" would mostly show yesterday.
  const startHours = Array.from({ length: 12 }, (_, h) => h);

  async function changeDayStart(hour: number) {
    if (!settings || hour === settings.day_start_hour) return;
    busy = true;
    try {
      await setDayStartHour(hour);
      dayStart.hour = hour;
      message = hour === 0 ? "Days now start at midnight." : `Days now start at ${fmtHour(hour)}. Past days were counted again the same way.`;
      error = null;
    } catch (e) {
      error = `Could not change when the day starts. ${e}`;
    } finally {
      busy = false;
    }
    await load();
  }

  function askYear(year: number, seconds: number) {
    pending = { kind: "year", year, month: null, seconds, label: String(year) };
  }

  function askMonth(year: number, month: number, seconds: number) {
    pending = { kind: "month", year, month, seconds, label: `${monthName(month)} ${year}` };
  }

  function askAll() {
    pending = { kind: "all", year: 0, month: null, seconds: inventory?.total ?? 0, label: "all data" };
  }

  async function confirmDelete() {
    if (!pending) return;
    busy = true;
    try {
      if (pending.kind === "all") await deleteAllData();
      else await deletePeriod(pending.year, pending.month);
      message = pending.kind === "all" ? "All data was deleted." : `${pending.label} was deleted.`;
      error = null;
    } catch (e) {
      error = `Could not delete. ${e}`;
    } finally {
      busy = false;
      pending = null;
    }
    await load();
  }

  async function openFolder() {
    try {
      await openDataFolder();
    } catch (e) {
      error = `Could not open the folder. ${e}`;
    }
  }

  const since = $derived(
    inventory?.tracking_start
      ? parseYmd(inventory.tracking_start).toLocaleDateString("en-US", { year: "numeric", month: "long", day: "numeric" })
      : "Nothing recorded yet",
  );
</script>

<div class="page">
  <PageHeader title="Settings" subtitle="How Thamrai counts your time, and what it has stored." />

  {#if error}<p class="error">{error}</p>{/if}
  {#if message}<p class="message" role="status">{message}</p>{/if}

  {#if settings}
    <Section title="Tracking" description="What counts as time on the computer.">
      <div class="panel options">
        <div class="option">
          <div>
            <strong>Stop counting when I am away</strong>
            <p>After 3 minutes without mouse or keyboard input, Thamrai pauses until you come back. When this is off, only a locked screen, sleep or a display that is off stop the count.</p>
          </div>
          <Toggle checked={settings.afk_enabled} label="Stop counting when I am away" onchange={toggleAfk} />
        </div>
        <div class="option">
          <div>
            <strong>Launch at startup</strong>
            <p>Start Thamrai in the tray when you sign in, without opening a window.</p>
          </div>
          <Toggle checked={settings.autostart} label="Launch at startup" onchange={toggleAutostart} />
        </div>
        <div class="option">
          <div>
            <strong id="day-start-label">A new day starts at</strong>
            <p>If you often work past midnight, pick a later hour so the night still counts as the day before. Every page and past day follows this.</p>
          </div>
          <select
            class="hour-select"
            aria-labelledby="day-start-label"
            value={settings.day_start_hour}
            disabled={busy}
            onchange={(e) => changeDayStart(Number(e.currentTarget.value))}
          >
            {#each startHours as h (h)}
              <option value={h}>{h === 0 ? "Midnight" : fmtHour(h)}</option>
            {/each}
          </select>
        </div>
      </div>
    </Section>
  {/if}

  {#if inventory}
    <Section title="Your data" description="Everything stays on this computer. Nothing is sent anywhere.">
      <div class="panel">
        <dl class="info">
          <div>
            <dt>Location</dt>
            <dd class="path">{location}</dd>
          </div>
          <div>
            <dt>File size</dt>
            <dd class="num">{fmtBytes(inventory.file_size)}</dd>
          </div>
          <div>
            <dt>Tracking since</dt>
            <dd>{since}</dd>
          </div>
          <div>
            <dt>Total tracked</dt>
            <dd class="num">{fmtDuration(inventory.total)}</dd>
          </div>
        </dl>
        <button class="btn" onclick={openFolder}>Open folder</button>
      </div>
    </Section>

    <Section title="History" description="Time recorded in each year and month. You can delete any of them.">
      {#if inventory.years.length === 0}
        <p class="loading">No data yet.</p>
      {:else}
        <ul class="years">
          {#each inventory.years as y (y.year)}
            <li>
              <details>
                <summary>
                  <span class="chev" aria-hidden="true"></span>
                  <span class="ylabel">{y.year}</span>
                  <span class="num hours">{fmtDuration(y.seconds)}</span>
                  <button
                    class="btn small"
                    aria-label="Delete {y.year}"
                    onclick={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      askYear(y.year, y.seconds);
                    }}>Delete</button
                  >
                </summary>
                <ul class="months">
                  {#each y.months as m (m.month)}
                    <li>
                      <span class="mlabel">{monthName(m.month)}</span>
                      <span class="num hours">{fmtDuration(m.seconds)}</span>
                      <button class="btn small" aria-label="Delete {monthName(m.month)} {y.year}" onclick={() => askMonth(y.year, m.month, m.seconds)}>Delete</button>
                    </li>
                  {/each}
                </ul>
              </details>
            </li>
          {/each}
        </ul>
      {/if}
    </Section>

    <Section title="Start over" description="Removes every recorded session. Your program categories and Don't track choices are kept.">
      <div>
        <button class="btn danger" onclick={askAll} disabled={inventory.total === 0 && inventory.years.length === 0}>Delete all data</button>
      </div>
    </Section>
  {:else if !error}
    <p class="loading">Loading</p>
  {/if}
</div>

{#if pending}
  <Modal
    title={pending.kind === "all" ? "Delete all data?" : `Delete ${pending.label}?`}
    confirmLabel={pending.kind === "all" ? "Delete all data" : "Delete"}
    danger
    {busy}
    onconfirm={confirmDelete}
    oncancel={() => (pending = null)}
  >
    {#if pending.kind === "all"}
      <p>
        This removes everything Thamrai has recorded: <strong>{fmtDuration(pending.seconds)}</strong> of tracked time across {inventory?.years.length ?? 0}
        {(inventory?.years.length ?? 0) === 1 ? "year" : "years"}.
      </p>
    {:else}
      <p>
        This removes the sessions and events from <strong>{pending.label}</strong>: <strong>{fmtDuration(pending.seconds)}</strong> of tracked time.
        {#if pending.kind === "year"}All of its months are deleted.{/if}
      </p>
    {/if}
    <p>This cannot be undone. There is no backup. Recording continues afterwards.</p>
  </Modal>
{/if}

<style>
  .page {
    max-width: 780px;
  }
  .options {
    padding: 4px 22px;
  }
  .option {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 28px;
    padding: 18px 0;
  }
  .option + .option {
    border-top: 1px solid var(--line-soft);
  }
  .hour-select {
    flex: none;
    min-width: 128px;
    padding: 7px 10px;
    background: var(--raised);
    color: var(--text);
    border: 1px solid var(--line);
    font: inherit;
    cursor: pointer;
  }
  .hour-select:hover:not(:disabled) {
    border-color: var(--white);
  }
  /* A styleable dropdown, so the list matches the app instead of the system colours.
     Where this is not supported, the plain system list is shown. */
  .hour-select,
  .hour-select::picker(select) {
    appearance: base-select;
  }
  .hour-select::picker(select) {
    margin-top: 4px;
    padding: 4px 0;
    max-height: 320px;
    background: var(--raised);
    border: 1px solid var(--line);
    color: var(--text);
  }
  .hour-select::picker-icon {
    color: var(--muted);
  }
  .hour-select option {
    padding: 6px 12px;
    background: var(--raised);
    color: var(--text);
  }
  .hour-select option::checkmark {
    display: none;
  }
  .hour-select option:hover,
  .hour-select option:focus-visible {
    background: var(--hover);
    outline: none;
  }
  .hour-select option:checked {
    background: var(--accent);
    color: var(--ink);
    font-weight: 700;
  }
  .hour-select:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .option p {
    color: var(--muted);
    margin-top: 3px;
    max-width: 56ch;
  }
  .info {
    margin: 0 0 18px;
    display: grid;
    gap: 10px;
  }
  .info > div {
    display: grid;
    grid-template-columns: 140px minmax(0, 1fr);
    gap: 12px;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  .path {
    word-break: break-all;
    font-family: Consolas, "Cascadia Mono", monospace;
    font-size: 13px;
  }
  .years,
  .months {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .years {
    border-top: 1px solid var(--line-soft);
  }
  .years > li {
    border-bottom: 1px solid var(--line-soft);
  }
  summary {
    display: grid;
    grid-template-columns: 18px 1fr auto auto;
    align-items: center;
    gap: 14px;
    padding: 12px 0;
    cursor: pointer;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  .chev {
    width: 6px;
    height: 6px;
    border-right: 1.6px solid var(--muted);
    border-bottom: 1.6px solid var(--muted);
    transform: rotate(-45deg);
    justify-self: center;
  }
  details[open] > summary .chev {
    transform: rotate(45deg);
  }
  .ylabel {
    font-family: var(--font-display);
    font-size: 17px;
    font-weight: 600;
  }
  .hours {
    color: var(--muted);
  }
  .months {
    padding: 0 0 10px 32px;
  }
  .months li {
    display: grid;
    grid-template-columns: 1fr auto auto;
    align-items: center;
    gap: 14px;
    padding: 5px 0;
  }
  @media (max-width: 520px) {
    .option {
      flex-direction: column;
      align-items: flex-start;
    }
    .info > div {
      grid-template-columns: minmax(0, 1fr);
      gap: 0;
    }
  }
</style>
