import { invoke } from "@tauri-apps/api/core";

export interface AppTotal {
  app: string;
  name: string;
  category: string;
  seconds: number;
}

export interface CategoryTotal {
  category: string;
  seconds: number;
}

export type SegmentKind = "session" | "off" | "away" | "untracked";

export interface Segment {
  start: number;
  end: number;
  kind: SegmentKind;
  reason: "locked" | "asleep" | "display_off" | null;
  app: string | null;
  name: string | null;
  category: string | null;
}

export interface Focus {
  app: string;
  name: string;
  category: string;
  start: number;
  end: number;
  seconds: number;
}

export interface DayData {
  date: string;
  is_today: boolean;
  day_start: number;
  day_end: number;
  visible_end: number;
  total: number;
  apps: AppTotal[];
  categories: CategoryTotal[];
  timeline: Segment[];
  first_active: number | null;
  last_active: number | null;
  longest_focus: Focus | null;
  focus_count: number;
  focus_sessions: Focus[];
  app_switches: number;
  daily_average: number | null;
  usual_by_now: number | null;
  has_any_data: boolean;
}

export interface DayRow {
  date: string;
  total: number;
  by_category: number[];
}

export interface Previous {
  start_date: string;
  end_date: string;
  total: number;
  compared_days: number;
}

export interface RangeData {
  start_date: string;
  end_date: string;
  categories: string[];
  days: DayRow[];
  total: number;
  apps: AppTotal[];
  category_totals: CategoryTotal[];
  average_days: number;
  daily_average: number;
  previous: Previous | null;
  change_pct: number | null;
  has_data: boolean;
  has_any_data: boolean;
}

export const getDay = (date: string) => invoke<DayData>("get_day", { date });

export const getRange = (startDate: string, endDate: string) =>
  invoke<RangeData>("get_range", { startDate, endDate });

// ---- Year, Year in Review, Patterns -------------------------------------------------------

export interface DayTotal {
  date: string;
  seconds: number;
}

export interface YearData {
  year: number;
  days: DayTotal[];
  months: number[];
  total: number;
  first_year: number | null;
  last_year: number;
  has_data: boolean;
  has_any_data: boolean;
}

export interface YearReview {
  year: number;
  has_data: boolean;
  total: number;
  active_days: number;
  avg_per_active_day: number;
  top_apps: AppTotal[];
  categories: CategoryTotal[];
  top_category: CategoryTotal | null;
  busiest_month: { month: number; seconds: number } | null;
  busiest_day: DayTotal | null;
  peak_hour: { hour: number; seconds: number } | null;
  focus_total: number;
  focus_count: number;
  longest_focus: Focus | null;
}

export interface Patterns {
  range: string;
  start_date: string;
  end_date: string;
  has_data: boolean;
  days_with_data: number;
  heatmap: number[][];
  /** How many days went into each cell of `heatmap`. */
  heatmap_days: number[][];
  avg_first_active: number | null;
  avg_last_active: number | null;
  focus_count: number;
  focus_total: number;
  focus_average: number;
  best_focus_day: DayTotal | null;
  switch_total: number;
  switch_per_day: number;
  switches_by_hour: number[];
  peak_switch_hour: number | null;
  longest_day: DayTotal | null;
  longest_session: { app: string; name: string; start: number; end: number; seconds: number } | null;
  top_app: AppTotal | null;
}

export type PatternRange = "last30" | "all";

export const getYear = (year: number) => invoke<YearData>("get_year", { year });
export const getYearReview = (year: number) => invoke<YearReview>("get_year_review", { year });
export const getPatterns = (range: PatternRange) => invoke<Patterns>("get_patterns", { range });

// ---- Apps, Settings, data management --------------------------------------------------------

export interface AppRow {
  app: string;
  name: string;
  category: string;
  excluded: boolean;
  total: number;
}

export interface AppDetail extends AppRow {
  first_used: string | null;
  last_used: string | null;
  last30: DayTotal[];
  hours: number[];
}

export interface Settings {
  afk_enabled: boolean;
  autostart: boolean;
  /** The hour a day starts at, 0 (midnight) to 11. Hour indexes in every result count from it. */
  day_start_hour: number;
  notice: string | null;
}

export interface Inventory {
  years: { year: number; seconds: number; months: { month: number; seconds: number }[] }[];
  total: number;
  file_size: number;
  tracking_start: string | null;
}

export const listApps = () => invoke<AppRow[]>("list_apps");
export const getAppDetail = (app: string) => invoke<AppDetail>("get_app_detail", { app });
export const updateApp = (app: string, category: string, excluded: boolean) =>
  invoke<void>("update_app", { app, category, excluded });
export const getSettings = () => invoke<Settings>("get_settings");
export const dismissNotice = () => invoke<void>("dismiss_notice");
export const setAfkEnabled = (enabled: boolean) => invoke<void>("set_afk_enabled", { enabled });
export const setAutostart = (enabled: boolean) => invoke<void>("set_autostart", { enabled });
export const setDayStartHour = (hour: number) => invoke<void>("set_day_start_hour", { hour });
export const getDataInventory = () => invoke<Inventory>("get_data_inventory");
export const deletePeriod = (year: number, month: number | null) =>
  invoke<number>("delete_period", { year, month });
export const deleteAllData = () => invoke<number>("delete_all_data");
export const getDataLocation = () => invoke<string>("get_data_location");
export const openDataFolder = () => invoke<void>("open_data_folder");
