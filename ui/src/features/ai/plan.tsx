import type { Limit } from "@/contracts";
import { type Provider, useAction, useHas } from "@/engine";
import { t, tn, locale } from "@/i18n";
import { Button, ErrorNote, percent, when, useNow } from "@/kit";
import { CreditNotice } from "./plan-credits";
import { useMayConnectAI } from "./where";

/** How much of its plan is used, as the provider tells it, and when that starts again. */
export function Plan({ p, readOnly = false }: { p: Provider; readOnly?: boolean }) {
  const now = useNow();
  const detect = useAction("providers.detect", { quiet: true });
  const may = useMayConnectAI();
  const supported = useHas("providers.detect");
  const refresh =
    !readOnly &&
    may &&
    supported &&
    p.connected &&
    !p.custom &&
    p.id === "codex" &&
    p.state !== "needs_sign_in" &&
    p.state !== "not_installed";
  if (!p.limits.length && !refresh) return null;
  return (
    <div className={readOnly ? "flex flex-col gap-1" : "flex flex-col gap-1 pb-3 pl-11 narrow:pl-0"}>
      {p.limits.length ? (
        <ul className="nums flex flex-col gap-2 text-sm text-fg2" aria-label={t("Plan limits")}>
          {p.limits.map((l, i) => {
            const reset = l.resets_at != null && Math.abs(l.resets_at) <= 8.64e15 ? l.resets_at : null;
            const elapsed = reset != null && reset <= now;
            return (
              <li key={i} className="flex items-center gap-2">
                {!elapsed && (
                  <svg viewBox="0 0 36 36" className="size-7 shrink-0" aria-hidden>
                    <circle cx="18" cy="18" r="14" fill="none" strokeWidth="4" className="stroke-line" />
                    <circle
                      cx="18"
                      cy="18"
                      r="14"
                      fill="none"
                      strokeWidth="4"
                      strokeLinecap="round"
                      transform="rotate(-90 18 18)"
                      pathLength="100"
                      strokeDasharray={Math.max(0, Math.min(l.used_percent, 100)) + " 100"}
                      className={l.used_percent >= 100 ? "stroke-fail" : "stroke-accent"}
                    />
                  </svg>
                )}
                {elapsed
                  ? t("{limit} reset time has passed. Check again for current usage.", { limit: span(l) })
                  : reset
                    ? t("{limit}: {used} used, starts again {when}", {
                        limit: span(l),
                        used: percent(l.used_percent / 100),
                        when: new Intl.DateTimeFormat(locale(), {
                          day: "numeric",
                          month: "short",
                          hour: "numeric",
                          minute: "2-digit",
                          timeZoneName: "short",
                        }).format(reset),
                      })
                    : t("{limit}: {used} used", { limit: span(l), used: percent(l.used_percent / 100) })}
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("Usage not reported")}</p>
      )}
      <CreditNotice p={p} />
      <div className="flex flex-wrap items-center gap-2 text-sm text-mute">
        {p.checked_at && t("Checked {when}", { when: when(p.checked_at, now) })}
        {refresh && (
          <Button size="sm" kind="ghost" busy={detect.isPending} onClick={() => detect.mutate({ id: p.id })}>
            {t("Refresh limits")}
          </Button>
        )}
      </div>
      {refresh && detect.error && <ErrorNote error={detect.error} />}
    </div>
  );
}
/**
 * The engine names a limit after its window, in English (`codex/health.rs` `limits`). Such a name is
 * said again in the person's language; one the provider named itself stays as it is.
 */
function span(l: Limit): string {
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
  return l.name === english ? ours : l.name;
}
