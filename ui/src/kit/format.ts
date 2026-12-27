/** Money, time and sizes the way an Indian reader expects them. Integers in, words out. */
import type { Money } from "@/contracts";
import { locale, t, tn } from "@/i18n";

/** How many decimal places a currency has: 2 for rupees, 0 for yen. */
export const minorDigits = (currency: string) =>
  new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits ?? 2;

/** `₹1,11,411.00`. Whole rupees drop the paise unless `exact`. */
export function money(m: Money, opts: { exact?: boolean; compact?: boolean; sign?: boolean } = {}): string {
  const d = minorDigits(m.currency);
  const value = m.minor / 10 ** d;
  const whole = m.minor % 10 ** d === 0;
  return new Intl.NumberFormat(m.currency === "INR" ? locale() : "en-IN", {
    style: "currency",
    currency: m.currency,
    minimumFractionDigits: opts.compact || (whole && !opts.exact) ? 0 : d,
    maximumFractionDigits: opts.compact ? 1 : d,
    notation: opts.compact && Math.abs(value) >= 100_000 ? "compact" : "standard",
    signDisplay: opts.sign ? "exceptZero" : "auto",
  }).format(value);
}
/** Provider costs arrive in millionths of a US dollar and are estimates. */
export function cost(micros: number): string {
  const usd = micros / 1_000_000;
  if (usd > 0 && usd < 0.01) return t("under 1 cent");
  return new Intl.NumberFormat("en-IN", { style: "currency", currency: "USD" }).format(usd);
}
export function count(n: number, opts: { compact?: boolean } = {}): string {
  return new Intl.NumberFormat(locale(), {
    notation: opts.compact && n >= 10_000 ? "compact" : "standard",
    maximumFractionDigits: opts.compact ? 1 : 2,
  }).format(n);
}
export const percent = (x: number, places = 0) =>
  new Intl.NumberFormat(locale(), { style: "percent", maximumFractionDigits: places }).format(x);

export function bytes(n: number): string {
  if (n < 1000) return `${n} B`;
  const units = ["kB", "MB", "GB", "TB"];
  let i = -1;
  do {
    n /= 1000;
    i++;
  } while (n >= 1000 && i < units.length - 1);
  return `${n < 10 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

export type Zoned = { timeZone?: string };
const dayKey = (ms: number, z?: Zoned) =>
  new Intl.DateTimeFormat("en-CA", { timeZone: z?.timeZone }).format(ms);
/** Whole calendar days from `a` to `b` in that time zone. */
export function daysBetween(a: number, b: number, z?: Zoned): number {
  return Math.round((Date.parse(dayKey(b, z)) - Date.parse(dayKey(a, z))) / DAY);
}
/** A time of day. Hindi says the part of the day ("सुबह 9:00"), never "am", so "बजे" can follow it. */
export const clock = (ms: number, z?: Zoned) =>
  new Intl.DateTimeFormat(locale(), {
    hour: "numeric",
    minute: "2-digit",
    ...(locale().startsWith("hi") && { dayPeriod: "short" }),
    ...z,
  }).format(ms);
export function date(ms: number, opts: Zoned & { weekday?: boolean; year?: boolean } = {}): string {
  const { weekday, year, ...z } = opts;
  const other = new Date(ms).getFullYear() !== new Date().getFullYear();
  return new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: weekday ? "long" : "short",
    weekday: weekday ? "long" : undefined,
    year: (year ?? other) ? "numeric" : undefined,
    ...z,
  }).format(ms);
}
export const full = (ms: number, z?: Zoned) =>
  locale().startsWith("hi")
    ? `${new Intl.DateTimeFormat(locale(), { dateStyle: "full", ...z }).format(ms)}, ${clock(ms, z)}`
    : new Intl.DateTimeFormat(locale(), { dateStyle: "full", timeStyle: "short", ...z }).format(ms);

/** How a person would say it: "just now", "12 min ago", "9:30 am", "yesterday, 9:30 am", "4 Dec". */
export function when(ms: number, now = Date.now(), z?: Zoned): string {
  const d = now - ms;
  if (Math.abs(d) < 45_000) return t("just now");
  const days = daysBetween(ms, now, z);
  if (d > 0 && d < HOUR) return t("{n} min ago", { n: Math.max(1, Math.round(d / MIN)) });
  if (d < 0 && -d < HOUR) return t("in {n} min", { n: Math.max(1, Math.round(-d / MIN)) });
  if (days === 0) return clock(ms, z);
  if (days === 1) return t("yesterday, {time}", { time: clock(ms, z) });
  if (days === -1) return t("tomorrow, {time}", { time: clock(ms, z) });
  return date(ms, z);
}
export function dayLabel(ms: number, now = Date.now(), z?: Zoned): string {
  const d = daysBetween(ms, now, z);
  if (d === 0) return t("Today");
  if (d === 1) return t("Yesterday");
  if (d === -1) return t("Tomorrow");
  return date(ms, { weekday: true, ...z });
}
/** `42 s`, `3 min`, `1 h 20 min`, `2 days`. */
export function duration(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return t("{n} s", { n: s });
  const m = Math.floor(s / 60);
  if (m < 60) return t("{n} min", { n: m });
  const h = Math.floor(m / 60);
  if (h < 48) return m % 60 ? t("{h} h {m} min", { h, m: m % 60 }) : t("{n} h", { n: h });
  return tn(Math.round(h / 24), "1 day", "{n} days");
}
export const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
/** `mod+shift+k` as the keys on this keyboard. */
export function keys(combo: string): string[] {
  const names: Record<string, string> = isMac
    ? {
        mod: "⌘",
        shift: "⇧",
        alt: "⌥",
        ctrl: "⌃",
        enter: "↩",
        escape: "esc",
        space: "Space",
        up: "↑",
        down: "↓",
        left: "←",
        right: "→",
      }
    : {
        mod: "Ctrl",
        shift: "Shift",
        alt: "Alt",
        ctrl: "Ctrl",
        enter: "Enter",
        escape: "Esc",
        space: "Space",
        up: "↑",
        down: "↓",
        left: "←",
        right: "→",
      };
  return combo.split("+").map((k) => names[k] ?? (k.length === 1 ? k.toUpperCase() : k));
}
