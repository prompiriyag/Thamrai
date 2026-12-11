import { fmtHour, ymd } from "./format";

/**
 * The hour a day starts at (0 is midnight, up to 11), as chosen in Settings. Loaded before the
 * pages are shown, so "today" is right from the first frame. Before this hour, the clock date
 * still counts as the day before.
 */
export const dayStart = $state({ hour: 0 });

/** The day `d` falls in, as a Date on that calendar date. */
function shift(d: Date): Date {
  const r = new Date(d);
  if (r.getHours() < dayStart.hour) r.setDate(r.getDate() - 1);
  return r;
}

/** Today, which until the start hour is still yesterday's date. */
export function today(): Date {
  return shift(new Date());
}

/** The day a moment (unix seconds) belongs to, as YYYY-MM-DD. */
export function dayOf(ts: number): string {
  return ymd(shift(new Date(ts * 1000)));
}

/** The clock hour of hour index `i`, where index 0 is the hour the day starts at. */
export function clockHour(i: number): number {
  return (i + dayStart.hour) % 24;
}

/** Hour index `i` as a label, for example 4 AM. */
export function fmtDayHour(i: number): string {
  return fmtHour(clockHour(i));
}
