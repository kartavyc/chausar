import { useQueryClient } from "@tanstack/react-query";
import { type Provider, useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, percent, when, useNow } from "@/kit";
import { CreditNotice } from "./plan-credits";
import { planWindow, resetTime } from "./plan-window";
import { useMayConnectAI } from "./where";

/** How much of its plan is used, as the provider tells it, and when that starts again. */
export function Plan({ p, readOnly = false }: { p: Provider; readOnly?: boolean }) {
  const may = useMayConnectAI();
  const supported = useHas("providers.detect");
  const refresh = !readOnly && may && supported && p.kind === "program" && !p.custom && p.id === "codex";
  if (!p.connected || p.state === "needs_sign_in" || p.state === "not_installed") return null;
  if (!p.limits.length && !refresh) return null;
  return (
    <Reading key={p.continuity?.account_revision ?? p.account} p={p} readOnly={readOnly} refresh={refresh} />
  );
}

function Reading({ p, readOnly, refresh }: { p: Provider; readOnly: boolean; refresh: boolean }) {
  const now = useNow(true);
  const client = useQueryClient();
  const detect = useAction("providers.detect", {
    quiet: true,
    // An unchanged allowance may only move checked_at, without an event.
    // Re-read the current login instead of installing a possibly late scan.
    onSuccess: () => client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  const checked = p.checked_at;
  const dated = checked != null && checked > 0 && checked <= now;
  const recent = dated && now - checked < 3_600_000;
  return (
    <div className={readOnly ? "flex flex-col gap-1" : "flex flex-col gap-1 pb-3 pl-11 narrow:pl-0"}>
      {p.limits.length ? (
        <ul className="nums flex flex-col gap-2 text-sm text-fg2 wrap-anywhere" aria-label={t("Plan limits")}>
          {p.limits.map((l, i) => {
            const reset = l.resets_at != null && Math.abs(l.resets_at) <= 8.64e15 ? l.resets_at : null;
            const elapsed = reset != null && reset <= now;
            const valid = Number.isFinite(l.used_percent) && l.used_percent >= 0 && l.used_percent <= 100;
            if (!elapsed && (!valid || !recent))
              return (
                <li key={i}>
                  {planWindow(l)} · {valid ? t("Out of date") : t("Usage not reported")}
                </li>
              );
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
                  ? t("{limit} reset time has passed. Check again for current usage.", {
                      limit: planWindow(l),
                    })
                  : reset
                    ? t("{limit}: {used} used, starts again {when}", {
                        limit: planWindow(l),
                        used: percent(l.used_percent / 100, 2),
                        when: resetTime(reset),
                      })
                    : t("{limit}: {used} used", {
                        limit: planWindow(l),
                        used: percent(l.used_percent / 100, 2),
                      })}
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("Usage not reported")}</p>
      )}
      {(!refresh || (!detect.isPending && !detect.error)) && <CreditNotice p={p} />}
      <div className="flex flex-wrap items-center gap-2 text-sm text-mute">
        {dated && t("Checked {when}", { when: when(checked, now) })}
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
