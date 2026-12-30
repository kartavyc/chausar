import type { Limit } from "@/contracts";
import { t, tn, locale } from "@/i18n";

// The last account check can retain older windows. Never extend a reading past
// its own reset, or treat an unavailable percentage as zero.
export function accountCheck(checked: number | null | undefined, now: number) {
  const dated = checked != null && Number.isSafeInteger(checked) && checked > 0 && checked <= now;
  return { checked: dated ? checked : null, recent: dated && now - checked < 3_600_000 };
}

export function windowReading(l: Limit, now: number) {
  const { used_percent: used, resets_at: reset } = l;
  const timed = reset != null && Number.isSafeInteger(reset) && Math.abs(reset) <= 8.64e15;
  return {
    reset: timed ? reset : null,
    elapsed: timed && reset <= now,
    valid: (reset == null || timed) && Number.isFinite(used) && used >= 0 && used <= 100,
  };
}

export const resetTime = (ms: number, timeZone?: string) =>
  new Intl.DateTimeFormat(locale(), {
    timeZone,
    year: timeZone ? "numeric" : undefined,
    second: timeZone ? "2-digit" : undefined,
    day: "numeric",
    month: "short",
    hour: "numeric",
    minute: "2-digit",
    timeZoneName: "short",
  }).format(ms);

/**
 * The engine names a limit after its window, in English (`codex/health.rs` `limits`). Such a name is
 * said again in the person's language; one the provider named itself stays as it is.
 */
export function planWindow(l: Limit): string {
  const m = l.window_minutes;
  if (m == null || !Number.isSafeInteger(m) || m <= 0)
    return !l.name || l.name === "Plan" ? t("Plan") : l.name;
  const [english, ours] =
    m === 10_080
      ? ["Weekly", t("Weekly")]
      : m % 1440 === 0
        ? [`${m / 1440} days`, tn(m / 1440, "1 day", "{n} days")]
        : m % 60 === 0
          ? [`${m / 60} hours`, tn(m / 60, "1 hour", "{n} hours")]
          : [`${m} minutes`, tn(m, "1 minute", "{n} minutes")];
  const suffix = ", " + english.toLowerCase();
  if (ours !== english && l.name.endsWith(suffix)) return l.name.slice(0, -suffix.length) + ", " + ours;
  return !l.name || l.name === english ? ours : l.name;
}
