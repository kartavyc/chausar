import { ChevronRight, Gauge } from "lucide-react";
import { useRef, useState } from "react";
import type { Limit } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { PlanRefresh, reportsLimits } from "@/features/ai/plan";
import { isCodexAccount } from "@/features/ai/plan-credits";
import { remainingAmount } from "@/features/ai/plan-ring";
import { accountCheck, planWindow, resetTime, windowReading } from "@/features/ai/plan-window";
import { usageAccounts } from "@/features/settings/usage-accounts";
import { t } from "@/i18n";
import { IconButton } from "@/kit/button";
import { when } from "@/kit/format";
import { Dialog, Tip } from "@/kit/overlay";
import { ErrorNote, Waiting } from "@/kit/states";
import { useNow } from "@/kit/time";
import { ui } from "./layout";
import { Link } from "./router";

export function SidebarLimits({ summary, selected }: { summary?: string; selected?: string }) {
  const [open, show] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const title = t("Plan limits");
  return (
    <>
      {summary ? (
        <Tip side="right" text={<span className="whitespace-pre-line wrap-anywhere">{summary}</span>}>
          <button
            type="button"
            className="absolute inset-0 rounded-lg"
            ref={trigger}
            aria-label={[t("Account usage"), summary].join(" · ")}
            aria-haspopup="dialog"
            aria-expanded={open}
            onClick={() => show(true)}
          />
        </Tip>
      ) : (
        <IconButton
          ref={trigger}
          icon={Gauge}
          label={title}
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={() => show(true)}
        />
      )}
      {open && (
        <Dialog
          open
          onOpenChange={show}
          title={title}
          width="sm"
          returnTo={trigger}
          about={t(
            "Last reported usage. These limits belong to the account and can include work outside Chausar.",
          )}
        >
          <AccountLimits
            selected={selected}
            onOpenUsage={() => {
              show(false);
              ui.set((v) => ({ ...v, nav: false }));
            }}
          />
        </Dialog>
      )}
    </>
  );
}

export function AccountLimits({ onOpenUsage, selected }: { onOpenUsage: () => void; selected?: string }) {
  const query = useOp("providers.list", {});
  const now = useNow(true);
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (!query.data) return <Waiting rows={2} />;
  const accounts = usageAccounts(query.data);
  if (selected)
    accounts.sort((a, b) => Number(b.provider.id === selected) - Number(a.provider.id === selected));
  if (!accounts.length)
    return <p className="text-fg2">{t("No AI accounts are connected for this workspace.")}</p>;
  return (
    <ul className="divide-y divide-line text-sm wrap-anywhere" aria-label={t("Account usage")}>
      {accounts.map(({ provider: p, label }) => {
        const { checked, recent } = accountCheck(p.checked_at, now);
        return (
          <li key={p.id} className="space-y-2 py-4 first:pt-0 last:pb-0">
            <Link
              to={"/settings/usage?" + new URLSearchParams({ provider: p.id })}
              onClick={onOpenUsage}
              className="flex items-center gap-2 rounded-sm font-medium text-accent-text hover:underline"
              aria-label={t("View usage for {account}", { account: label })}
            >
              <bdi className="min-w-0">{label}</bdi>
              <ChevronRight size={15} aria-hidden className="shrink-0" />
            </Link>
            {(checked != null || p.limits.length > 0) && (
              <p className="text-xs text-fg2">
                {checked != null
                  ? t("Account checked {when}", { when: when(checked, now) })
                  : t("Account check time unknown")}
              </p>
            )}
            {p.limits.map((limit, i) => (
              <Remaining key={i} limit={limit} now={now} recent={recent && reportsLimits(p)} />
            ))}
            {!p.limits.length && <p className="text-fg2">{t("Usage not reported")}</p>}
            {isCodexAccount(p) && <PlanRefresh p={p} key={p.continuity?.account_revision ?? p.account} />}
          </li>
        );
      })}
    </ul>
  );
}

function Remaining({ limit, now, recent }: { limit: Limit; now: number; recent: boolean }) {
  const { timezone } = useWorkspace();
  const name = planWindow(limit);
  const { reset, elapsed, valid } = windowReading(limit, now);
  if (elapsed)
    return (
      <p className="text-fg2">
        {t("{limit} reset time has passed. Check again for current usage.", { limit: name })}
      </p>
    );
  const left = valid ? 100 - limit.used_percent : null;
  const amount = left == null || !recent ? null : remainingAmount(left);
  return (
    <div className="space-y-1 nums">
      <div className="flex flex-wrap justify-between gap-x-3">
        <span>{name}</span>
        <span className="font-medium">
          {amount ?? (left == null ? t("Usage not reported") : t("Out of date"))}
        </span>
      </div>
      {amount && left != null && (
        <div
          role="meter"
          aria-label={t("{limit} remaining", { limit: name })}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={left}
          aria-valuetext={amount}
          className="h-1.5 overflow-hidden rounded-full bg-press"
        >
          <div className="h-full rounded-full bg-accent" style={{ width: left + "%" }} />
        </div>
      )}
      <p className="text-xs text-fg2">
        {reset != null
          ? t("Starts again {when}", { when: resetTime(reset, timezone) })
          : t("Reset time not reported")}
      </p>
    </div>
  );
}
