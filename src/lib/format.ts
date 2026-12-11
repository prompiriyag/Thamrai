/** Same rule as the tray tooltip: "4h 12m", or "12m" under an hour. */
export function fmtDuration(secs: number): string {
  secs = Math.max(0, Math.floor(secs));
  if (secs > 0 && secs < 60) return "<1m";
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

/** The pieces of a duration for large display: [{n: "4", u: "h"}, {n: "12", u: "m"}]. */
export function durationParts(secs: number): { n: string; u: string }[] {
  secs = Math.max(0, Math.floor(secs));
  if (secs > 0 && secs < 60) return [{ n: "<1", u: "m" }];
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  return h > 0
    ? [{ n: String(h), u: "h" }, { n: String(m), u: "m" }]
    : [{ n: String(m), u: "m" }];
}

export function fmtClock(ts: number): string {
  return new Date(ts * 1000).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
}

export function pad(n: number): string {
  return String(n).padStart(2, "0");
}

/** Local date as YYYY-MM-DD, the form the backend expects. */
export function ymd(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** Parses YYYY-MM-DD as a local date (noon, so daylight saving shifts cannot change the day). */
export function parseYmd(s: string): Date {
  const [y, m, d] = s.split("-").map(Number);
  return new Date(y, m - 1, d, 12, 0, 0);
}

export function addDays(d: Date, n: number): Date {
  const r = new Date(d);
  r.setDate(r.getDate() + n);
  return r;
}

export function fmtLongDate(d: Date): string {
  return d.toLocaleDateString("en-US", { weekday: "long", month: "long", day: "numeric", year: "numeric" });
}

export function fmtShortDate(d: Date): string {
  return d.toLocaleDateString("en-US", { month: "short", day: "numeric" });
}

/** Seconds after local midnight as a clock time, for example 9:42 AM. */
export function fmtClockOfDay(secs: number): string {
  const d = new Date(2000, 0, 1, 0, 0, 0);
  d.setSeconds(Math.round(secs));
  return d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
}

export function fmtHour(h: number): string {
  return h === 0 ? "12 AM" : h === 12 ? "12 PM" : h < 12 ? `${h} AM` : `${h - 12} PM`;
}

export function monthName(m: number, style: "long" | "short" = "long"): string {
  return new Date(2000, m - 1, 1).toLocaleDateString("en-US", { month: style });
}

export function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
