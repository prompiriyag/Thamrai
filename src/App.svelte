<script lang="ts">
  import mark from "./assets/thamrai-mark.svg";
  import { dismissNotice, getSettings } from "./lib/api";
  import { dayStart } from "./lib/daystart.svelte";
  import Apps from "./pages/Apps.svelte";
  import Patterns from "./pages/Patterns.svelte";
  import Settings from "./pages/Settings.svelte";
  import Today from "./pages/Today.svelte";
  import Trends from "./pages/Trends.svelte";

  type Page = "today" | "trends" | "patterns" | "apps" | "settings";

  // Small outline icons, drawn on a 20 by 20 grid.
  const icons: Record<Page, string> = {
    today: "M10 3.5v3M10 13.5v3M3.5 10h3M13.5 10h3M5.4 5.4l2.1 2.1M12.5 12.5l2.1 2.1M5.4 14.6l2.1-2.1M12.5 7.5l2.1-2.1",
    trends: "M3.5 16.5h13M5.5 13.5v-3M9 13.5v-6M12.5 13.5v-4.5M16 13.5v-8",
    patterns: "M4 4h3.5v3.5H4zM8.25 4h3.5v3.5h-3.5zM12.5 4H16v3.5h-3.5zM4 8.25h3.5v3.5H4zM8.25 8.25h3.5v3.5h-3.5zM12.5 8.25H16v3.5h-3.5zM4 12.5h3.5V16H4zM8.25 12.5h3.5V16h-3.5zM12.5 12.5H16V16h-3.5z",
    apps: "M4 4.5h5v5H4zM11 4.5h5v5h-5zM4 11.5h5v5H4zM13.5 11.5v5M11 14h5",
    settings: "M4 6.5h7M14 6.5h2M4 13.5h2M9 13.5h7M12.5 4.5v4M7.5 11.5v4",
  };

  const main: { id: Page; label: string }[] = [
    { id: "today", label: "Today" },
    { id: "trends", label: "Trends" },
    { id: "patterns", label: "Patterns" },
    { id: "apps", label: "Apps" },
  ];

  let page = $state<Page>("today");
  let notice = $state<string | null>(null);
  // The pages wait for the day start hour, so "today" is right from the first frame.
  let ready = $state(false);

  // Tell the user about anything that happened at startup, for example a damaged database.
  $effect(() => {
    getSettings()
      .then((s) => {
        dayStart.hour = s.day_start_hour;
        notice = s.notice;
      })
      .catch(() => {})
      .finally(() => (ready = true));
  });

  function dismiss() {
    notice = null;
    dismissNotice().catch(() => {});
  }
</script>

{#snippet navButton(id: Page, label: string)}
  <button class="link" class:active={page === id} aria-current={page === id ? "page" : undefined} onclick={() => (page = id)}>
    <svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d={icons[id]} />
    </svg>
    <span>{label}</span>
  </button>
{/snippet}

<div class="shell">
  <nav class="rail" aria-label="Main">
    <div class="brand">
      <img src={mark} alt="" width="34" height="34" />
      <span>Thamrai</span>
    </div>
    <ul>
      {#each main as p (p.id)}
        <li>{@render navButton(p.id, p.label)}</li>
      {/each}
    </ul>
    <div class="bottom">{@render navButton("settings", "Settings")}</div>
  </nav>

  <main>
    {#if notice}
      <div class="notice" role="alert">
        <span>{notice}</span>
        <button class="btn" onclick={dismiss}>Dismiss</button>
      </div>
    {/if}
      {#if !ready}
        <!-- settings are still loading -->
      {:else if page === "today"}
        <Today />
      {:else if page === "trends"}
        <Trends />
      {:else if page === "patterns"}
        <Patterns />
      {:else if page === "apps"}
        <Apps />
      {:else}
        <Settings />
      {/if}
  </main>
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: 208px minmax(0, 1fr);
    height: 100%;
  }

  .rail {
    display: flex;
    flex-direction: column;
    gap: 26px;
    padding: 28px 14px 18px;
    background: var(--rail);
    border-right: 1px solid var(--line-soft);
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 14px;
    font-family: var(--font-display);
    font-size: 25px;
    font-weight: 800;
    letter-spacing: -0.04em;
    color: var(--white);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 4px;
  }

  .bottom {
    margin-top: auto;
    padding-top: 12px;
    border-top: 1px solid var(--line-soft);
  }

  .link {
    all: unset;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 11px 14px 11px 11px;
    border-left: 3px solid transparent;
    color: var(--muted);
    cursor: pointer;
  }

  .link:hover {
    color: var(--white);
    background: var(--surface);
  }

  .link.active {
    color: var(--white);
    background: var(--raised);
    border-left-color: var(--accent);
    font-weight: 600;
  }

  .link:focus-visible {
    outline: 2px solid var(--white);
    outline-offset: 1px;
  }

  main {
    overflow-y: auto;
    padding: 36px clamp(20px, 4.5vw, 56px) 60px;
  }

  .notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    max-width: 1080px;
    margin-bottom: 24px;
    padding: 12px 16px;
    background: var(--raised);
    border: 1px solid var(--line);
    border-left: 4px solid var(--alert);
    color: var(--text);
  }

  @media (max-width: 760px) {
    .shell {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }
    .rail {
      flex-direction: row;
      align-items: center;
      gap: 10px;
      padding: 8px 12px;
      border-right: 0;
      border-bottom: 1px solid var(--line-soft);
      overflow-x: auto;
    }
    .brand {
      font-size: 20px;
      padding: 0 6px;
      gap: 9px;
    }
    .brand img {
      width: 26px;
      height: 26px;
    }
    ul {
      display: flex;
    }
    .bottom {
      margin: 0 0 0 auto;
      padding: 0;
      border: 0;
    }
    .link {
      width: auto;
      padding: 8px 10px;
    }
    .link span {
      display: none;
    }
    .link.active span {
      display: inline;
    }
  }
</style>
