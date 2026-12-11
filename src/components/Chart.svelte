<script lang="ts">
  import { onDestroy } from "svelte";
  import { Chart, BarController, BarElement, CategoryScale, LinearScale, Tooltip, type ChartConfiguration } from "chart.js";
  import { MUTED } from "../lib/theme";

  Chart.register(BarController, BarElement, CategoryScale, LinearScale, Tooltip);
  Chart.defaults.color = MUTED;
  Chart.defaults.font.family = getComputedStyle(document.documentElement).getPropertyValue("--font") || "sans-serif";
  Chart.defaults.font.size = 12;

  let { config, label, height = 260 }: { config: ChartConfiguration; label: string; height?: number } = $props();
  let canvas: HTMLCanvasElement | undefined = $state();
  let chart: Chart | undefined;

  $effect(() => {
    const cfg = config;
    if (!canvas) return;
    if (!chart) {
      chart = new Chart(canvas, cfg);
    } else {
      // Update in place so a refresh does not flicker or drop the hover state.
      chart.data = cfg.data;
      chart.options = cfg.options ?? {};
      chart.update("none");
    }
  });

  onDestroy(() => chart?.destroy());
</script>

<div class="wrap" style:height="{height}px" role="img" aria-label={label}>
  <canvas bind:this={canvas} aria-hidden="true"></canvas>
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
    min-width: 0;
  }
</style>
