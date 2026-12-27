import { dayReader, shift } from "@/features/routines/week-days";
import { locale } from "@/i18n";

export type Period = "today" | "week" | "month" | "last30" | "custom";
export const isoDay = (day: number) => new Date(day).toISOString().slice(0, 10);
export const dayLabel = (day: number) =>
  new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: "short",
    year: "numeric",
    timeZone: "UTC",
  }).format(day);
export function dollars(micros?: number | null) {
  return micros == null
    ? undefined
    : new Intl.NumberFormat(locale(), {
        style: "currency",
        currency: "USD",
        currencyDisplay: "narrowSymbol",
        minimumFractionDigits: 2,
        maximumFractionDigits: 6,
      }).format(micros / 1000000);
}

// Day labels are UTC dates; the usage operation accepts actual instants. Search
// for the first instant of each local date, even when no local midnight exists.
function boundary(day: number, read: (at: number) => number) {
  let lo = shift(day, -1),
    hi = shift(day, 1);
  while (hi - lo > 1) {
    const at = Math.floor((lo + hi) / 2);
    if (read(at) < day) lo = at;
    else hi = at;
  }
  return hi;
}
function parseDay(value: string) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return NaN;
  const ms = Date.parse(value + "T00:00:00Z");
  return Number.isFinite(ms) && isoDay(ms) === value ? ms : NaN;
}
export function periodOf(period: Period, today: number, zone: string, start: string, end: string) {
  const first =
    period === "custom"
      ? parseDay(start)
      : period === "month"
        ? Date.UTC(new Date(today).getUTCFullYear(), new Date(today).getUTCMonth(), 1)
        : shift(today, period === "last30" ? -29 : period === "week" ? -6 : 0);
  const last = period === "custom" ? parseDay(end) : today;
  const days = (last - first) / 86400000 + 1;
  if (!Number.isInteger(days) || days < 1 || days > 90 || last > today || first < 0) return;
  const read = dayReader(zone);
  const from = boundary(first, read);
  const to = boundary(shift(last, 1), read);
  if (to <= from) return;
  const prior = shift(first, -days);
  const label = (a: number, b: number) => (a === b ? dayLabel(a) : dayLabel(a) + " – " + dayLabel(b));
  return {
    from,
    to,
    first,
    last,
    days,
    prior: boundary(prior, read),
    range: label(first, last),
    priorRange: label(prior, shift(first, -1)),
    current: last === today,
  };
}
export type Window = NonNullable<ReturnType<typeof periodOf>>;
