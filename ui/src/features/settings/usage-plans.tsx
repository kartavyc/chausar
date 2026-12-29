import { useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { ChevronRight } from "lucide-react";
import type { Limit, Provider, Workspace } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { CreditNotice } from "@/features/ai/plan-credits";
import { planWindow } from "@/features/ai/plan-window";
import { useMayConnectAI } from "@/features/ai/where";
import { locale, t } from "@/i18n";
import { Button, ErrorNote, percent, useNow } from "@/kit";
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
              // A health check may retain older windows. Its time describes the account only.
              const checked = p.checked_at;
              const dated = checked != null && Number.isSafeInteger(checked) && checked > 0 && checked <= now;
              const recent = dated && now - checked < 3_600_000;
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
                        {selected === undefined ? label : p.name}
                      </h4>
                    )}
                    <span className="text-xs text-fg2">
                      {dated
                        ? t("Account checked {when}", { when: date.format(checked) })
                        : t("Account check time unknown")}
                    </span>
                  </div>
                  {p.limits.length ? (
                    <div className="grid gap-3 grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))]">
                      {p.limits.map((limit, i) => (
                        <WindowReading key={i} limit={limit} now={now} recent={recent} date={date} />
                      ))}
                    </div>
                  ) : (
                    <p className="text-fg2">{t("Usage not reported")}</p>
                  )}
                  {p.id === "codex" && p.kind === "program" && !p.custom && (
                    <CodexCheck key={p.continuity?.account_revision ?? p.account} provider={p} />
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
  const name = planWindow(limit) || t("Plan");
  const { used_percent: used, resets_at: reset } = limit;
  const timed = reset != null && Number.isSafeInteger(reset) && Math.abs(reset) <= 8.64e15;
  if (timed && reset <= now) {
    return (
      <p className="text-fg2">
        {t("{limit} reset time has passed. Check again for current usage.", { limit: name })}
      </p>
    );
  }
  const valid = Number.isFinite(used) && used >= 0 && used <= 100;
  const left = valid && recent ? 100 - used : null;
  const amount =
    left == null
      ? valid
        ? t("Out of date")
        : t("Usage not reported")
      : left > 0 && left < 0.01
        ? t("Less than 0.01% left")
        : t("{percent} left", { percent: percent(left / 100, 2) });
  return (
    <div className="flex items-center gap-2 nums">
      {left != null && (
        <svg
          role="meter"
          aria-label={t("{limit} remaining", { limit: name })}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={left}
          aria-valuetext={amount}
          className="size-8 shrink-0"
          viewBox="0 0 36 36"
          fill="none"
          strokeWidth="4"
        >
          <circle cx="18" cy="18" r="14" className="stroke-line" />
          <circle
            cx="18"
            cy="18"
            r="14"
            className="stroke-accent"
            transform="rotate(-90 18 18)"
            pathLength="100"
            strokeDasharray={left + " 100"}
          />
        </svg>
      )}
      <div className="min-w-0">
        <p>
          <bdi>{name}</bdi> · <strong className="font-medium">{amount}</strong>
        </p>
        <p className="text-xs text-fg2">
          {timed ? t("Starts again {when}", { when: date.format(reset) }) : t("Reset time not reported")}
        </p>
      </div>
    </div>
  );
}

// Only the owner can ask the connected program for a new reading. Never use
// a delayed detection response to replace a newer sign-in in the query cache.
function CodexCheck({ provider }: { provider: Provider }) {
  const may = useMayConnectAI();
  const supported = useHas("providers.detect");
  const client = useQueryClient();
  const detect = useAction("providers.detect", {
    quiet: true,
    onSuccess: () => client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  return (
    <>
      {!detect.isPending && !detect.error && <CreditNotice p={provider} />}
      {may && supported && (
        <Button size="sm" busy={detect.isPending} onClick={() => detect.mutate({ id: provider.id })}>
          {t("Refresh limits")}
        </Button>
      )}
      {detect.error && <ErrorNote error={detect.error} />}
    </>
  );
}
