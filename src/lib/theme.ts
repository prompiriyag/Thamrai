/**
 * Category colours. Four of the hues come from the Okabe-Ito palette, which is designed to stay
 * apart for people with colour blindness: sky blue, orange (deepened so it does not read as the
 * yellow), reddish purple and yellow (softened to lemon). Browser is a periwinkle and "Other" a
 * neutral grey. Green is the interface accent and red is for deleting, so neither is used here.
 * The interface is black, white and green; these are the only other colours on screen.
 */
export const CATEGORY_COLORS: Record<string, string> = {
  Work: "#56b4e9",
  Study: "#e4701e",
  Entertainment: "#cc79a7",
  Social: "#f2e35c",
  Browser: "#8a7dff",
  Other: "#666b73",
};

export const CATEGORY_ORDER = ["Work", "Study", "Entertainment", "Social", "Browser", "Other"];

export function categoryColor(name: string | null | undefined): string {
  return CATEGORY_COLORS[name ?? "Other"] ?? CATEGORY_COLORS.Other;
}

/** Surface colours the charts need, kept in step with app.css. */
export const SURFACE = "#121214";
export const GRID = "#232327";
export const AXIS = "#34343a";
export const MUTED = "#a6a6ae";

/** Single-series charts (totals, counts) are light grey; the one that matters (a peak) is green. */
export const BAR = "#d4d4d8";
export const BAR_HIGHLIGHT = "#3ddc84";

/**
 * Ramp for heatmaps: an empty cell and four greens, evenly spaced in lightness so that every step
 * is easy to tell from its neighbours. An empty cell has no fill, only a thin outline (drawn by
 * the heatmap components), the same for a day with nothing tracked and a day still to come; the
 * busiest are the brightest.
 */
export const HEAT_COLORS = ["transparent", "#2a5f3e", "#379c61", "#37d880", "#72ffa8"];

/**
 * Heatmap levels use fixed thresholds, not a share of the busiest cell, so one unusually long day
 * never turns every other day dark and the same colour always means the same amount of time.
 * Level 0 is nothing; anything above that is at least level 1; each threshold starts the next level.
 */
export const DAY_HEAT_STEPS = [3600, 3 * 3600, 5 * 3600];
/** For the weekday and hour map, in seconds of that hour. */
export const HOUR_HEAT_STEPS = [10 * 60, 20 * 60, 30 * 60];

export function heatLevel(value: number, steps: number[]): number {
  if (value <= 0) return 0;
  return 1 + steps.filter((s) => value >= s).length;
}

/** The tooltip look shared by every chart. */
export const TOOLTIP = {
  backgroundColor: "#1f1f23",
  borderColor: "#4a4a52",
  borderWidth: 1,
  titleColor: "#f5f5f6",
  bodyColor: "#d4d4d8",
  padding: 10,
  cornerRadius: 0,
} as const;
