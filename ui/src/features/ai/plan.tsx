import type { ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { type Provider, useAction, useHas, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, percent, when, useNow } from "@/kit";
import { CreditNotice, isCodexAccount } from "./plan-credits";
import { accountCheck, planWindow, resetTime, windowReading } from "./plan-window";
import { useMayConnectAI } from "./where";

/** How much of its plan is used, as the provider tells it, and when that starts again. */
export function Plan({ p, readOnly = false }: { p: Provider; readOnly?: boolean }) {
  const may = useMayConnectAI();
  const supported = useHas("providers.detect");
  const refresh = !readOnly && may && supported && isCodexAccount(p) && p.fix?.kind !== "check_again";
  if (!p.connected || p.state === "needs_sign_in" || p.state === "not_installed") return null;
  if (!p.limits.length && !refresh) return null;
  return (
    <Reading key={p.continuity?.account_revision ?? p.account} p={p} readOnly={readOnly} refresh={refresh} />
  );
}

// Codex can return a fresh subscription reading before the first model test.
export const reportsLimits = (p: Provider) =>
  p.state === "ready" || (isCodexAccount(p) && p.fix?.kind === "test");

function Reading({ p, readOnly, refresh }: { p: Provider; readOnly: boolean; refresh: boolean }) {
  const now = useNow(true);
  const { checked, recent } = accountCheck(p.checked_at, now);
  const reported = reportsLimits(p);
  const reading = (
    <>
      {!readOnly && p.limits.length > 0 && (
        <p className="text-xs text-mute">
          {t("Last reported usage. These limits belong to the account and can include work outside Chausar.")}
        </p>
      )}
      {p.limits.length ? (
        <ul className="nums flex flex-col gap-2 text-sm text-fg2 wrap-anywhere" aria-label={t("Plan limits")}>
          {p.limits.map((l, i) => {
            const { reset, elapsed, valid } = windowReading(l, now);
            const name = planWindow(l);
            const amount =
              l.used_percent > 99.99 && l.used_percent < 100
                ? t("Over 99.99%")
                : l.used_percent > 0 && l.used_percent < 0.01
                  ? t("Less than 0.01%")
                  : percent(l.used_percent / 100, 2);
            if (!elapsed && (!valid || !recent || !reported))
              return (
                <li key={i}>
                  {name} · {valid ? t("Out of date") : t("Usage not reported")}
                </li>
              );
            return (
              <li key={i} className="flex items-center gap-2">
                {!elapsed && (
                  <svg
                    viewBox="0 0 36 36"
                    className="size-7 shrink-0"
                    role="meter"
                    aria-label={t("{limit}: {used} used", { limit: name, used: amount })}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={l.used_percent}
                    aria-valuetext={amount}
                  >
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
                      limit: name,
                    })
                  : reset
                    ? t("{limit}: {used} used, starts again {when}", {
                        limit: name,
                        used: amount,
                        when: resetTime(reset),
                      })
                    : [
                        t("{limit}: {used} used", { limit: name, used: amount }),
                        t("Reset time not reported"),
                      ].join(" · ")}
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("Usage not reported")}</p>
      )}
      <p className="text-xs text-mute">
        {checked != null
          ? t("Account checked {when}", { when: when(checked, now) })
          : t("Account check time unknown")}
      </p>
    </>
  );
  return (
    <div className={readOnly ? "flex flex-col gap-1" : "flex flex-col gap-1 pb-3 pl-11 narrow:pl-0"}>
      {refresh ? (
        <PlanRefresh p={p}>{reading}</PlanRefresh>
      ) : (
        <>
          {reading}
          <CreditNotice p={p} />
        </>
      )}
    </div>
  );
}

// Older engines can still handle the owner's explicit check, but must
// never receive an automatic request that they could treat as discovery.
export function usePlanSupport() {
  const ops = useOperations();
  const schema = ops.data?.get("providers.detect")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  return !ops.error && !!schema?.properties?.plan;
}

export function planRequest(p: Provider, revision: string, automatic: boolean) {
  return {
    id: p.id,
    plan: { account_revision: revision, checked_at: p.checked_at ?? null, automatic },
  };
}

export function PlanRefresh({ p, children }: { p: Provider; children?: ReactNode }) {
  const scoped = usePlanSupport();
  const may = useMayConnectAI();
  const supported = useHas("providers.detect");
  const client = useQueryClient();
  const detect = useAction("providers.detect", {
    quiet: true,
    // An unchanged allowance may only move checked_at, without an event.
    // Re-read the current login instead of installing a possibly late scan.
    onSuccess: () => client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  const revision = p.continuity?.account_revision;
  const refresh = may && supported && isCodexAccount(p) && p.works_here !== false && (!scoped || !!revision);
  // An event can deliver the new reading before the check itself returns.
  // Withhold the previous balance through a failed check and its retry.
  const newer = detect.variables?.plan && p.checked_at !== detect.variables.plan.checked_at;
  const waiting = refresh && !newer && (detect.isPending || detect.error);
  return (
    <>
      {!waiting && children}
      {(!refresh || (!detect.isPending && !detect.error)) && <CreditNotice p={p} />}
      {waiting && children && detect.isPending && (
        <p role="status">{t("Checking the connection to {name}", { name: p.name })}</p>
      )}
      {refresh && (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <Button
            size="sm"
            busy={detect.isPending}
            onClick={() => detect.mutate(scoped && revision ? planRequest(p, revision, false) : { id: p.id })}
          >
            {detect.error ? t("Try again") : t("Refresh limits")}
          </Button>
          {detect.error && <ErrorNote error={detect.error} />}
        </div>
      )}
    </>
  );
}
