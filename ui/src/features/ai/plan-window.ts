import type { Limit } from "@/contracts";
import { t, tn, locale } from "@/i18n";

export const resetTime = (ms: number) =>
  new Intl.DateTimeFormat(locale(), {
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
  if (m == null) return l.name === "Plan" ? t("Plan") : l.name;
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
  return l.name === english ? ours : l.name;
}
