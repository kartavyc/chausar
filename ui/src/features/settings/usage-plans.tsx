import { useMemo } from "react";
import { ChevronRight } from "lucide-react";
import type { Limit, Workspace } from "@/contracts";
import { PlanRefresh, reportsLimits } from "@/features/ai/plan";
import { isCodexAccount } from "@/features/ai/plan-credits";
import { accountCheck, planWindow, windowReading } from "@/features/ai/plan-window";
import { locale, t } from "@/i18n";
import { PlanRing, remainingAmount } from "@/features/ai/plan-ring";
import { useNow } from "@/kit";
import type { usageAccounts } from "./usage-accounts";

type Accounts = ReturnType<typeof usageAccounts>;

export function UsagePlans({
  accounts,
  ws,
  selected,
  onSelect,
}: {
  accounts: Accounts;
  ws: Pick<Workspace, "name" | "timezone">;
  selected?: string;
  onSelect?: (id: string) => void;
}) {
  const now = useNow(true);
  const visible = selected === undefined ? accounts : accounts.filter((a) => a.provider.id === selected);
  const language = locale();
  const date = useMemo(
    () =>
      new Intl.DateTimeFormat(language, {
        timeZone: ws.timezone,
        day: "numeric",
        month: "short",
        year: "numeric",
        hour: "numeric",
        minute: "2-digit",
        second: "2-digit",
        timeZoneName: "short",
      }),
    [language, ws.timezone],
  );
  return (
    <section aria-label={t("Plan limits")} className="border-y border-line py-4 space-y-2 wrap-anywhere">
      <h3 className="font-semibold">{t("Plan limits")}</h3>
      {!visible.length ? (
        <p className="text-sm text-fg2">
          {selected === undefined
            ? t("No AI accounts are connected for this workspace.")
            : t("No plan details are available for this AI account.")}
        </p>
      ) : (
        <>
          <p className="text-sm text-fg2">
            {t(
              "Last reported limits for accounts in {workspace}. They may include work outside Chausar. Dates filter recorded use only.",
              { workspace: ws.name },
            )}
          </p>
          <ul className="divide-y divide-line text-sm" aria-label={t("Account usage")}>
            {visible.map(({ provider: p, label }) => {
              const { checked, recent } = accountCheck(p.checked_at, now);
              const windows = p.limits.length ? (
                <div className="grid gap-3 grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))]">
                  {p.limits.map((limit, i) => (
                    <WindowReading
                      key={i}
                      limit={limit}
                      now={now}
                      recent={recent && reportsLimits(p)}
                      date={date}
                    />
                  ))}
                </div>
              ) : (
                <p className="text-fg2">{t("Usage not reported")}</p>
              );
              return (
                <li key={p.id} className="py-3 last:pb-0 space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
                    {onSelect && selected === undefined ? (
                      <button
                        type="button"
                        className="flex max-w-full items-center gap-1 text-left font-medium text-accent-text hover:underline"
                        aria-label={t("View usage for {account}", { account: label })}
                        onClick={() => onSelect(p.id)}
                      >
                        <bdi className="min-w-0">{label}</bdi>
                        <ChevronRight size={14} className="shrink-0" aria-hidden />
                      </button>
                    ) : (
                      <h4 className="font-medium" dir="auto">
                        {label}
                      </h4>
                    )}
                    <span className="text-xs text-fg2">
                      {checked != null
                        ? t("Account checked {when}", { when: date.format(checked) })
                        : t("Account check time unknown")}
                    </span>
                  </div>
                  {isCodexAccount(p) ? (
                    <PlanRefresh key={p.continuity?.account_revision ?? p.account} p={p}>
                      {windows}
                    </PlanRefresh>
                  ) : (
                    windows
                  )}
                </li>
              );
            })}
          </ul>
        </>
      )}
    </section>
  );
}

function WindowReading({
  limit,
  now,
  recent,
  date,
}: {
  limit: Limit;
  now: number;
  recent: boolean;
  date: Intl.DateTimeFormat;
}) {
  const name = planWindow(limit);
  const { reset, elapsed, valid } = windowReading(limit, now);
  if (elapsed) {
    return (
      <p className="text-fg2">
        {t("{limit} reset time has passed. Check again for current usage.", { limit: name })}
      </p>
    );
  }
  const left = valid && recent ? 100 - limit.used_percent : null;
  const amount = left == null ? (valid ? t("Out of date") : t("Usage not reported")) : remainingAmount(left);
  return (
    <div className="flex items-center gap-2 nums">
      {left != null && <PlanRing name={name} left={left} />}
      <div className="min-w-0">
        <p>
          <bdi>{name}</bdi> · <strong className="font-medium">{amount}</strong>
        </p>
        <p className="text-xs text-fg2">
          {reset != null
            ? t("Starts again {when}", { when: date.format(reset) })
            : t("Reset time not reported")}
        </p>
      </div>
    </div>
  );
}
