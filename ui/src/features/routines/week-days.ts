// Use UTC dates as day labels, never as actual execution times. routines.week
// resolves both ends of the week in the display zone, including clock changes.
const DAY = 86_400_000;
export function dayReader(timeZone: string) {
  const reader = new Intl.DateTimeFormat("sv-SE", {
    timeZone,
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
  });
  return (at: number) => Date.parse(reader.format(at) + "T00:00Z");
}
export function weekOf(day: number) {
  const monday = day - ((new Date(day).getUTCDay() + 6) % 7) * DAY;
  const days = Array.from({ length: 7 }, (_, i) => monday + i * DAY);
  // A mid-week instant is inside this week in every possible local zone.
  return { days, from: monday + 3 * DAY };
}
export const shift = (day: number, by: number) => day + by * DAY;

// A quick start always means a local wall time on the chosen day. For today,
// leave room for review and never silently move it to tomorrow.
export function proposedTime(day: number, now: number, timeZone: string) {
  const today = dayReader(timeZone)(now);
  if (day < today) return;
  const iso = new Date(day).toISOString().slice(0, 10);
  if (day > today) return iso + "T09:00";
  const safe = now + 30 * 60_000;
  if (dayReader(timeZone)(safe) !== today) return;
  const wall = (at: number) =>
    new Intl.DateTimeFormat("en-GB", {
      timeZone,
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    }).format(at);
  const time = wall(safe);
  if (time <= wall(now)) return;
  return iso + "T" + time;
}
