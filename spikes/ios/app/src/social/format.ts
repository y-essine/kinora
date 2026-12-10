/** Short ages for lists: "now", "5m", "3h", "2d", "3w". */
export function ago(at: number, now = Date.now()): string {
  const s = Math.max(0, (now - at) / 1000);
  if (s < 60) return 'now';
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  if (s < 7 * 86400) return `${Math.floor(s / 86400)}d`;
  return `${Math.floor(s / (7 * 86400))}w`;
}

const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const clock = (d: Date) => `${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`;
const dayStart = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();

/** A chat's time line: "Today 14:32", "Yesterday 9:10", "Monday 18:05", "12 Mar, 18:05". */
export function stamp(at: number, now = Date.now()): string {
  const d = new Date(at);
  const days = Math.round((dayStart(new Date(now)) - dayStart(d)) / 86400000);
  if (days <= 0) return `Today ${clock(d)}`;
  if (days === 1) return `Yesterday ${clock(d)}`;
  if (days < 7) return `${DAYS[d.getDay()]} ${clock(d)}`;
  return `${d.getDate()} ${MONTHS[d.getMonth()]}, ${clock(d)}`;
}

/** "1.2K", "20K", "3.4M": follower counts. */
export function count(n: number): string {
  if (n < 1000) return String(n);
  if (n < 10_000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}K`;
  if (n < 1_000_000) return `${Math.round(n / 1000)}K`;
  return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, '')}M`;
}

/** What someone is doing with a song: "Listening now", or how long ago it was. */
export function activity(now: { playing: boolean; at: number }, at = Date.now()): string {
  return now.playing && at - now.at < 15 * 60_000 ? 'Listening now' : `${ago(now.at, at)} ago`.replace('now ago', 'Just now');
}

/** Whether someone's activity is live (playing, and heard from in the last 15 minutes). */
export const live = (now: { playing: boolean; at: number }, at = Date.now()) => now.playing && at - now.at < 15 * 60_000;
