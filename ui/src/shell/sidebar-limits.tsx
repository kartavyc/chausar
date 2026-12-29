import { ChevronRight, Gauge } from "lucide-react";
import { useRef, useState } from "react";
import type { Limit } from "@/contracts";
import { useOp } from "@/engine";
import { planWindow, resetTime } from "@/features/ai/plan-window";
import { usageAccounts } from "@/features/settings/usage-accounts";
import { t } from "@/i18n";
import { IconButton } from "@/kit/button";
import { percent, when } from "@/kit/format";
import { Dialog } from "@/kit/overlay";
import { ErrorNote, Waiting } from "@/kit/states";
import { useNow } from "@/kit/time";
import { ui } from "./layout";
import { Link } from "./router";

export function SidebarLimits() {
  const [open, show] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const title = t("Plan limits");
  return (
    <>
      <IconButton
        ref={trigger}
        icon={Gauge}
        label={title}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => show(true)}
      />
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

export function AccountLimits({ onOpenUsage }: { onOpenUsage: () => void }) {
  const query = useOp("providers.list", {});
  const now = useNow();
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (!query.data) return <Waiting rows={2} />;
  const accounts = usageAccounts(query.data);
  if (!accounts.length)
    return <p className="text-fg2">{t("No AI accounts are connected for this workspace.")}</p>;
  return (
    <ul className="divide-y divide-line text-sm wrap-anywhere" aria-label={t("Account usage")}>
      {accounts.map(({ provider: p, label }) => {
        const checked = p.checked_at;
        const dated = checked != null && checked > 0 && checked <= now;
        // A general health check may retain earlier windows. Never claim a live balance.
        const recent = dated && now - checked < 3_600_000;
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
            {(dated || p.limits.length > 0) && (
              <p className="text-xs text-fg2">
                {dated
                  ? t("Account checked {when}", { when: when(checked, now) })
                  : t("Account check time unknown")}
              </p>
            )}
            {p.limits.map((limit, i) => (
              <Remaining key={i} limit={limit} now={now} recent={recent} />
            ))}
            {!p.limits.length && <p className="text-fg2">{t("Usage not reported")}</p>}
          </li>
        );
      })}
    </ul>
  );
}

function Remaining({ limit, now, recent }: { limit: Limit; now: number; recent: boolean }) {
  const name = planWindow(limit);
  const { resets_at: reset, used_percent: used } = limit;
  const timed = reset != null && Number.isSafeInteger(reset) && Math.abs(reset) <= 8.64e15;
  if (timed && reset <= now)
    return (
      <p className="text-fg2">
        {t("{limit} reset time has passed. Check again for current usage.", { limit: name })}
      </p>
    );
  const left = Number.isFinite(used) && used >= 0 && used <= 100 ? 100 - used : null;
  const amount =
    left == null || !recent
      ? null
      : left > 0 && left < 0.01
        ? t("Less than 0.01% left")
        : t("{percent} left", { percent: percent(left / 100, 2) });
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
        {timed ? t("Starts again {when}", { when: resetTime(reset) }) : t("Reset time not reported")}
      </p>
    </div>
  );
}
