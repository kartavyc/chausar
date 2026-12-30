import type { ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { type Provider, useAction, useHas, useOperations, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, when, useNow } from "@/kit";
import { CreditNotice, isCodexAccount } from "./plan-credits";
import { accountCheck } from "./plan-window";
import { WindowReading } from "./plan-ring";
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
  const { timezone } = useWorkspace();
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
          {p.limits.map((limit, i) => (
            <li key={i}>
              <WindowReading limit={limit} recent={recent && reported} now={now} timezone={timezone} />
            </li>
          ))}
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
