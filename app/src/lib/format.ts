const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export function ago(ms: number, now = Date.now()): string {
  const d = now - ms;
  if (d < MINUTE) return "just now";
  if (d < HOUR) return `${Math.floor(d / MINUTE)} min ago`;
  if (d < DAY) return `${Math.floor(d / HOUR)} h ago`;
  if (d < 2 * DAY) return "yesterday";
  if (d < 30 * DAY) return `${Math.floor(d / DAY)} days ago`;
  if (d < 60 * DAY) return "a month ago";
  if (d < 365 * DAY) return `${Math.floor(d / (30 * DAY))} months ago`;
  if (d < 2 * 365 * DAY) return "a year ago";
  return `${Math.floor(d / (365 * DAY))} years ago`;
}

export function date(ms: number): string {
  return new Date(ms).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });
}

/** 0:42, or 4:05 for longer waits. */
export function countdown(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

export function daysLeft(deletedAt: number, now = Date.now()): number {
  return Math.max(0, 30 - Math.floor((now - deletedAt) / DAY));
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}
