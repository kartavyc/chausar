import { useQueryClient } from "@tanstack/react-query";
import { Gauge } from "lucide-react";
import { useEffect, useState, useSyncExternalStore } from "react";
import type { Agent, Conversation, Provider } from "@/contracts";
import { useAction, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { usePrivateOnly } from "@/engine/network";
import { planRequest, reportsLimits, usePlanSupport } from "@/features/ai/plan";
import { isCodexAccount } from "@/features/ai/plan-credits";
import { PlanRing, remainingAmount } from "@/features/ai/plan-ring";
import { accountCheck, planWindow, resetTime, windowReading } from "@/features/ai/plan-window";
import { usageAccounts } from "@/features/settings/usage-accounts";
import { t } from "@/i18n";
import { cx } from "@/kit/cx";
import { useMay } from "./role";
import { usePlace } from "./router";
import { SidebarLimits } from "./sidebar-limits";

// Observe the same chat and roster as the open screen, without fetching a
// conversation from a URL. A mixed team has no single plan to display.
export function chatAccount(chat: Conversation, agents: Agent[], usual?: string) {
  const choices = new Set<string | undefined>();
  for (const id of chat.agent_ids) {
    const agent = agents.find((a) => a.id === id && a.workspace_id === chat.workspace_id);
    if (!agent) return;
    choices.add((agent.required_ai ?? chat.choice ?? agent).provider_id ?? usual);
  }
  if (choices.size === 1) return [...choices][0];
}

function useSelection(usual?: string) {
  const { path, query } = usePlace();
  const ws = useWorkspace();
  const id = /^\/chat\/([\w-]+)\/?$/.exec(path)?.[1];
  const chat = useOp(
    "conversations.get",
    { id: id ?? "" },
    {
      enabled: false,
      topics: ["messages", "runs", "agents", "devices", "workspaces", "providers"],
    },
  );
  const agents = useOp("agents.list", { include_archived: true }, { enabled: false });
  if (id && id !== "new" && id !== "people") {
    const c = chat.data;
    if (
      chat.error ||
      agents.error ||
      !c ||
      c.id !== id ||
      c.workspace_id !== ws.id ||
      c.origin.startsWith("model-client:member:")
    )
      return;
    return chatAccount(c, agents.data ?? [], usual);
  }
  if (/^\/settings\/ai\/?$/.test(path)) return query.get("program") ?? query.get("provider") ?? usual;
  if (/^\/settings\/usage\/?$/.test(path)) return query.get("provider") ?? usual;
  return usual;
}

// Never combine two different buckets or guess the duration from their order.
// A model-specific allowance must not stand in for the account's allowance.
export function railWindows(p: Provider, now: number) {
  if (!p.connected || p.works_here === false || !reportsLimits(p) || !accountCheck(p.checked_at, now).recent)
    return [];
  const spans = p.limits.flatMap((l) =>
    l.window_minutes &&
    Number.isSafeInteger(l.window_minutes) &&
    l.window_minutes > 0 &&
    l.window_minutes < 10_080
      ? [l.window_minutes]
      : [],
  );
  const short = spans.includes(300) ? 300 : Math.min(...spans);
  return [short, 10_080].flatMap((minutes) => {
    const candidates = p.limits.filter((l) => l.window_minutes === minutes);
    const base = candidates.length > 1 ? candidates.filter((l) => !l.name.includes(", ")) : candidates;
    const l = base[0];
    if (!l || base.length !== 1) return [];
    const { valid, elapsed, reset } = windowReading(l, now);
    if (!valid || elapsed) return [];
    return [{ limit: l, minutes, reset, left: 100 - l.used_percent }];
  });
}

const interval = 300_000;
export function nextPlanCheck(p: Provider, now: number) {
  const { checked } = accountCheck(p.checked_at, now);
  if (
    checked === null ||
    !p.limits.length ||
    p.state !== "ready" ||
    !isCodexAccount(p) ||
    !p.continuity?.account_revision ||
    !p.connected ||
    p.works_here === false
  )
    return;
  return p.limits.reduce((due, l) => {
    const { reset } = windowReading(l, now);
    return reset != null && reset > checked ? Math.min(due, reset) : due;
  }, checked + interval);
}

function subscribe(update: () => void) {
  document.addEventListener("visibilitychange", update);
  window.addEventListener("online", update);
  window.addEventListener("offline", update);
  return () => {
    document.removeEventListener("visibilitychange", update);
    window.removeEventListener("online", update);
    window.removeEventListener("offline", update);
  };
}
const active = () => !document.hidden && navigator.onLine !== false;

// Also pace failed attempts and clock skew across remounts. The engine checks
// the actual deadline again under the account lock across desktop windows.
const attempts = new WeakMap<object, Map<string, number>>();
function usePlanClock(p: Provider) {
  const client = useQueryClient();
  const server = useCurrentServer();
  const privateOnly = usePrivateOnly();
  const may = useMay("providers.detect");
  const supported = usePlanSupport();
  const { mutate } = useAction("providers.detect", {
    quiet: true,
    onSuccess: () => void client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  const [tick, update] = useState(Date.now);
  const automatic = may && supported && !privateOnly && !server.login;
  useEffect(() => {
    if (!p.limits.length) return;
    const now = Date.now();
    const at = p.checked_at;
    const deadlines = p.limits.flatMap((l) => {
      const { reset } = windowReading(l, now);
      return reset && reset > tick ? [reset] : [];
    });
    if (at && at > tick && at <= now) deadlines.push(now);
    if (at && at + 3_600_000 > tick) deadlines.push(at + 3_600_000);
    const key = p.continuity?.account_revision;
    const due = automatic ? nextPlanCheck(p, now) : undefined;
    if (key && due !== undefined) {
      const history = attempts.get(client) ?? new Map<string, number>();
      attempts.set(client, history);
      const last = history.get(key);
      let next = last != null && last <= now && last >= due ? last + interval : due;
      if (next <= now && active()) {
        history.set(key, now);
        next = now + interval;
        mutate(planRequest(p, key, true));
      }
      deadlines.push(next);
    }
    if (!deadlines.length) return;
    const timer = setTimeout(
      () => update(Date.now()),
      Math.min(2_147_483_647, Math.max(1, Math.min(...deadlines) - now)),
    );
    return () => clearTimeout(timer);
  }, [automatic, client, mutate, p, tick]);
  return tick;
}

function shortLabel(minutes: number) {
  if (minutes % 1440 === 0) return t("{n}d", { n: minutes / 1440 });
  if (minutes % 60 === 0) return t("{n}h", { n: minutes / 60 });
  return t("{n}m", { n: minutes });
}

export function RailPlan({ rail }: { rail: boolean }) {
  const visible = useSyncExternalStore(subscribe, active, () => false);
  const list = useOp("providers.list", {}, { enabled: visible });
  const accounts = usageAccounts(!list.error && visible ? (list.data ?? []) : []);
  const selected = useSelection(accounts.find((a) => a.provider.default)?.provider.id);
  const account = accounts.find((a) => a.provider.id === selected);
  if (!account || (!account.provider.limits.length && !isCodexAccount(account.provider))) return null;
  return <PlanSummary key={account.provider.id} rail={rail} account={account} />;
}

function PlanSummary({
  rail,
  account,
}: {
  rail: boolean;
  account: ReturnType<typeof usageAccounts>[number];
}) {
  const p = account.provider;
  const now = usePlanClock(p);
  const ws = useWorkspace();
  const windows = railWindows(p, now);
  const status =
    p.limits.length &&
    (!accountCheck(p.checked_at, now).recent ||
      !reportsLimits(p) ||
      p.limits.some((l) => windowReading(l, now).elapsed))
      ? t("Out of date")
      : t("Usage not reported");
  const details = windows.map(({ limit, reset, left }) =>
    [
      planWindow(limit),
      remainingAmount(left),
      reset == null
        ? t("Reset time not reported")
        : t("Starts again {when}", { when: resetTime(reset, ws.timezone) }),
    ].join(" · "),
  );
  const description = [account.label, ...(details.length ? details : [status])].join("\n");
  return (
    <div
      className={cx(
        "relative rounded-lg text-xs text-fg2 nums hover:bg-hover",
        rail ? "py-1" : "px-2 py-1.5",
      )}
    >
      {!rail && <bdi className="block truncate font-medium">{account.label}</bdi>}
      <div className={cx("flex", rail ? "flex-col items-center gap-1" : "mt-1 flex-wrap gap-x-3 gap-y-1")}>
        {windows.map(({ limit, left, minutes }) => {
          const label = planWindow(limit);
          return (
            <div key={minutes} className={cx("flex min-w-0 items-center", rail ? "flex-col" : "gap-1")}>
              <PlanRing name={planWindow(limit)} left={left} small />
              {rail ? (
                <span className="max-w-full truncate">{shortLabel(minutes)}</span>
              ) : (
                <span className="min-w-0">
                  <bdi className="block truncate">{label}</bdi>
                  <span className="block">{remainingAmount(left)}</span>
                </span>
              )}
            </div>
          );
        })}
        {!windows.length && (rail ? <Gauge size={17} aria-hidden /> : status)}
      </div>
      <SidebarLimits summary={description} selected={p.id} />
    </div>
  );
}
