import { SettingTarget } from "./target";
import { ArrowDownToLine, ChevronRight, SlidersHorizontal, X } from "lucide-react";
import { type ComponentProps, type ReactNode, useMemo, useState } from "react";
import type { UsageRow, Span, Workspace } from "@/contracts";
import { useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Field, Input, Load, Segmented, Select, Waiting, count, useNow } from "@/kit";
import { Link, useQueryValue } from "@/shell/router";
import { Trend, tokens } from "./usage-trend";
import { csv } from "@/kit/view/cells";
import { useAgents } from "@/features/agents/use-agents";
import { dayReader, shift } from "@/features/routines/week-days";
import { UsagePlans } from "./usage-plans";
import { usageAccounts } from "./usage-accounts";
import { isoDay, periodOf, dollars, dayLabel, type Period, type Window } from "./usage-dates";

type Group = "provider" | "model" | "agent" | "day";
type Focus = { by: Exclude<Group, "day">; key: string; name: string; label?: string };
const options = { topics: ["usage"] };
const category = (by: Group | "workspace") =>
  ({ provider: t("AI"), agent: t("Agent"), model: t("Model"), day: t("Day"), workspace: t("Workspace") })[by];
const missing = (r: UsageRow) =>
  [
    r.turns_without_cost > 0 &&
      tn(r.turns_without_cost, "1 turn without a price", "{n} turns without a price"),
    r.turns_without_tokens > 0 &&
      tn(r.turns_without_tokens, "1 turn without a token count", "{n} turns without a token count"),
  ]
    .filter(Boolean)
    .join(" · ");

export function Usage() {
  const ws = useWorkspace();
  return <Report key={JSON.stringify([useCurrentServer().id, ws.id, ws.timezone])} ws={ws} />;
}

function Report({ ws }: { ws: Workspace }) {
  const [period, setPeriod] = useState<Period>("last30");
  const [provider, setProvider] = useQueryValue("provider");
  const available = useHas("providers.list");
  const canConnect = useHas("providers.connect");
  // Account checks can change without an event. Read saved windows at most
  // once every five minutes between events, never run detection on a timer.
  const accounts = useOp("providers.list", {}, { enabled: available, every: 300_000 });
  const allowed = available && !accounts.error ? usageAccounts(accounts.data ?? []) : [];
  const account = allowed.find((a) => a.provider.id === provider);
  // Opening a different sign-in starts a workspace report. Removing its filter
  // keeps the owner's dates and any narrower model or agent selection.
  const [selection, select] = useState({ provider, all: false, filters: [] as Focus[] });
  if (selection.provider !== provider) select({ provider, all: false, filters: [] });
  const { all, filters } = selection;
  const focus: Focus[] = account
    ? [
        { by: "provider", key: account.provider.id, name: account.provider.name, label: account.label },
        ...filters,
      ]
    : filters;
  function change(next: Focus[], allWorkspaces = all) {
    const clear = provider !== null && !next.some((f) => f.by === "provider");
    select({
      provider: clear ? null : provider,
      all: allWorkspaces,
      filters: account ? next.filter((f) => f.by !== "provider") : next,
    });
    if (clear) setProvider(null);
  }
  const now = useNow();
  const today = useMemo(() => dayReader(ws.timezone)(now), [ws.timezone, now]);
  const [start, chooseStart] = useState(() => isoDay(shift(today, -6)));
  const [end, chooseEnd] = useState(() => isoDay(today));
  const range = useMemo(
    () => periodOf(period, today, ws.timezone, start, end),
    [period, today, ws.timezone, start, end],
  );
  if (provider !== null && !account) {
    if (available && accounts.isPending) return <Waiting />;
    return (
      <div className="space-y-3">
        {accounts.error && available ? (
          <ErrorNote error={accounts.error} onRetry={() => void accounts.refetch()} />
        ) : (
          <p role="alert">{t("This AI account is unavailable in this workspace.")}</p>
        )}
        <Button onClick={() => setProvider(null)}>{t("Show all AI usage")}</Button>
      </div>
    );
  }
  const selected = focus.find((f) => f.by === "provider")?.key;
  function openAccount(id: string) {
    select({ provider: id, all: false, filters: filters.filter((f) => f.by !== "provider") });
    setProvider(id);
  }
  const plans = !available ? (
    <p className="text-sm text-fg2">{t("Plan limits are unavailable on this server.")}</p>
  ) : accounts.error ? (
    <ErrorNote error={accounts.error} onRetry={() => void accounts.refetch()} />
  ) : accounts.isPending ? (
    <Waiting rows={1} />
  ) : (
    <UsagePlans ws={ws} accounts={allowed} selected={selected} onSelect={all ? undefined : openAccount} />
  );
  return (
    <div className="space-y-4">
      <div className="flex gap-3 flex-wrap justify-between items-center">
        <div className="min-w-0">
          <h2 className="text-xl font-semibold tracking-tight narrow:hidden">{t("AI usage")}</h2>
          <p className="text-fg2 break-words">
            {all ? t("All workspaces") : ws.name} · {ws.timezone}
          </p>
        </div>
        <SettingTarget name="usage-period">
          <Select
            label={t("Reporting period")}
            value={period}
            onChange={setPeriod}
            className="max-w-48"
            options={[
              { value: "today", label: t("Today") },
              { value: "week", label: t("Last 7 days") },
              { value: "last30", label: t("Last 30 days") },
              { value: "month", label: t("This month") },
              { value: "custom", label: t("Choose dates") },
            ]}
          />
        </SettingTarget>
      </div>
      {period === "custom" && (
        <div className="grid grid-cols-2 gap-3">
          <Field label={t("From date")}>
            <Input
              type="date"
              max={isoDay(today)}
              value={start}
              onChange={(e) => chooseStart(e.target.value)}
            />
          </Field>
          <Field label={t("Through date")}>
            <Input
              type="date"
              max={isoDay(today)}
              min={start}
              value={end}
              onChange={(e) => chooseEnd(e.target.value)}
            />
          </Field>
        </div>
      )}
      <div className="flex flex-wrap gap-2 items-center justify-between">
        <Segmented
          label={t("Usage scope")}
          value={all ? "all" : "one"}
          onChange={(v) => change([], v === "all")}
          options={[
            { value: "one", label: t("This workspace") },
            { value: "all", label: t("All workspaces") },
          ]}
        />
        {range && (
          <p className="text-xs text-fg2">
            {range.range}
            {range.current && " · " + t("In progress")}
          </p>
        )}
      </div>
      {account && (
        <p className="text-sm text-fg2">
          {t("Recorded use can include earlier sign-ins on this connection.")}{" "}
          {canConnect && (
            <Link
              className="text-accent-text underline wrap-anywhere"
              to={"/settings/ai?" + new URLSearchParams({ program: account.provider.id })}
            >
              {t("Review {name}", { name: account.label })}
            </Link>
          )}
        </p>
      )}
      {!!focus.length && (
        <div className="flex items-center gap-2 flex-wrap">
          <SlidersHorizontal size={16} aria-hidden />
          {focus.map((item) => (
            <Button
              size="sm"
              className="max-w-full"
              key={item.by}
              aria-label={t("Remove filter for {name}", { name: item.label ?? item.name })}
              onClick={() => change(focus.filter((f) => f.by !== item.by))}
            >
              <span className="truncate">{item.label ?? item.name}</span>
              <X size={14} aria-hidden className="shrink-0" />
            </Button>
          ))}
        </div>
      )}
      {range ? (
        <Totals
          key={JSON.stringify([all, provider])}
          ws={ws}
          range={range}
          all={all}
          filters={focus}
          plans={plans}
          accounts={allowed}
          onFocus={(f) => {
            if (f.by === "provider" && allowed.some((a) => a.provider.id === f.key)) openAccount(f.key);
            else change([...focus.filter((o) => o.by !== f.by), f]);
          }}
        />
      ) : (
        <>
          <p role="alert" className="text-sm text-fail">
            {t("Choose up to 90 days ending today or earlier.")}
          </p>
          {plans}
        </>
      )}
    </div>
  );
}

// A failed refetch can leave cached totals and exportable detail in the query.
// Keep the plan panel independent, and retry only the read that failed.
function UsageRead(props: ComponentProps<typeof Load<UsageRow[]>>) {
  const { query } = props;
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  return <Load {...props} />;
}

function Totals({
  ws,
  range,
  all,
  filters,
  plans,
  accounts,
  onFocus,
}: {
  ws: Workspace;
  range: Window;
  all: boolean;
  filters: Focus[];
  plans: ReactNode;
  accounts: ReturnType<typeof usageAccounts>;
  onFocus: (f: Focus) => void;
}) {
  const nextGroup = (exclude?: Group) =>
    (["provider", "model", "agent"] as const).find(
      (b) => b !== exclude && !filters.some((f) => f.by === b),
    ) ?? "day";
  const [split, show] = useState<Group | "workspace">(all ? "workspace" : nextGroup());
  const { byId } = useAgents();
  const span: Span = {
    from: range.from,
    to: range.to,
    workspace_id: all ? undefined : ws.id,
    by: "workspace",
  };
  for (const f of filters) {
    if (f.by === "model") span.model = f.key;
    else if (f.by === "agent") span.agent_id = f.key;
    else span.provider_id = f.key;
  }
  // Distinct runs cannot be added across providers, agents, days or models.
  const total = useOp("usage.summary", span, options);
  const prior = useOp(
    "usage.summary",
    { ...span, from: range.prior, to: range.from },
    { ...options, enabled: !all },
  );
  const days = useOp(
    "usage.summary",
    { ...span, by: "day" },
    { ...options, enabled: !all && range.days > 1 },
  );
  const detail = useOp("usage.summary", { ...span, by: split }, options);
  const name = (r: UsageRow) => {
    if (split === "day") return dayLabel(Date.parse(r.key + "T00:00Z"));
    if (split === "model") return r.key || t("Not known");
    if (split === "agent") {
      if (r.key === "@workflow-model") return t("Workflow model steps");
      return byId.get(r.key)?.name ?? t("Former or unnamed agent");
    }
    return r.label || t("Not known");
  };
  const breakdown = (rows: UsageRow[]) => {
    const data =
      split === "day"
        ? rows
        : rows.toSorted((a, b) => (b.cost_micros ?? -1) - (a.cost_micros ?? -1) || b.turns - a.turns);
    return (
      <>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <Segmented<Group | "workspace">
            label={t("Show by")}
            value={split}
            onChange={show}
            options={([all ? "workspace" : "day", "provider", "agent", "model"] as const).map((v) => ({
              value: v,
              label: category(v),
            }))}
          />
          {data.length > 0 && (
            <Button
              size="sm"
              icon={ArrowDownToLine}
              onClick={() => download(data, name, ws, range, all, split, filters)}
            >
              {t("Download CSV")}
            </Button>
          )}
        </div>
        <div className="divide-y divide-line mt-2">
          {data.map((r) => {
            const filterable =
              !all && split !== "workspace" && split !== "day" && !filters.some((f) => f.by === split);
            // Show the sign-in only on screen. Exports use provider names.
            const label =
              split === "provider"
                ? (accounts.find((a) => a.provider.id === r.key)?.label ?? name(r))
                : name(r);
            return (
              <div key={r.key} className="flex flex-wrap gap-3 py-3 items-start">
                <div className="min-w-0 flex-1">
                  {filterable ? (
                    <button
                      className="group inline-flex text-left items-center gap-1 font-medium hover:underline max-w-full text-accent-text"
                      aria-label={t("Filter by {name}", { name: label })}
                      onClick={() => {
                        onFocus({ by: split, key: r.key, name: name(r) });
                        show(nextGroup(split));
                      }}
                    >
                      <span className="wrap-anywhere">{label}</span>
                      <ChevronRight aria-hidden size={14} className="shrink-0" />
                    </button>
                  ) : (
                    <h4 className="font-medium wrap-anywhere">{label}</h4>
                  )}
                  <p className="text-sm text-fg2">
                    {tn(r.runs, "1 piece of work", "{n} pieces of work")} ·{" "}
                    {tn(r.turns, "1 turn", "{n} turns")}
                  </p>
                  {!!missing(r) && <p className="mt-1 text-xs text-fg2">{missing(r)}</p>}
                </div>
                <div className="max-w-full nums text-right">
                  <p className="font-semibold">{dollars(r.cost_micros) ?? t("No price given")}</p>
                  {tokens(r) != null && (
                    <p className="text-xs text-fg2">{t("{n} tokens", { n: count(tokens(r)!) })}</p>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </>
    );
  };
  return (
    <>
      <UsageRead
        query={total}
        empty={
          <div className="rounded-xl bg-wash p-6">
            <h3 className="font-medium">{t("No recorded AI use in this period")}</h3>
            <p className="mt-1 text-sm text-fg2">
              {t(
                "Try different dates or clear a filter. Requests appear here after a provider reports back.",
              )}
            </p>
          </div>
        }
      >
        {(rows) => (
          <>
            {!all && rows[0] && (
              <Summary now={rows[0]} previous={prior.error ? undefined : prior.data?.[0]} range={range} />
            )}
            {prior.error && !all && <ErrorNote error={prior.error} onRetry={() => void prior.refetch()} />}
            <p className="text-sm text-fg2">
              {t(
                "Recorded costs are in US dollars. They exclude unpriced turns, plan fees and outside services. Check your provider’s invoice for the amount billed.",
              )}
            </p>
          </>
        )}
      </UsageRead>
      {plans}
      {!total.error && !!total.data?.length && (
        <>
          {!all && range.days > 1 && (
            <UsageRead query={days}>{(history) => <Trend history={history} range={range} />}</UsageRead>
          )}
          <UsageRead query={detail}>{breakdown}</UsageRead>
        </>
      )}
    </>
  );
}

function Summary({ now, previous, range }: { now: UsageRow; previous?: UsageRow; range: Window }) {
  const totals = [
    [t("Recorded cost"), dollars(now.cost_micros) ?? t("No price given")],
    [t("AI turns"), count(now.turns)],
    [t("Tokens"), tokens(now) == null ? t("Not known") : count(tokens(now)!)],
  ] as const;
  return (
    <div className="rounded-xl border border-line overflow-hidden bg-surface">
      <div className="grid grid-cols-3 gap-2 p-4">
        {totals.map(([key, value]) => (
          <div key={key}>
            <p className="text-sm text-fg2">{key}</p>
            <strong className="nums break-words text-xl font-semibold tracking-tight narrow:text-base">
              {value}
            </strong>
          </div>
        ))}
      </div>
      <div className="px-4 pb-3 text-sm space-y-1 text-fg2">
        {tokens(now) != null && (
          <p>
            {t("{input} read, including {cached} reused · {output} written", {
              input: count(now.tokens_in),
              cached: count(now.tokens_cached),
              output: count(now.tokens_out),
            })}
          </p>
        )}
        {!!missing(now) && <p>{missing(now)}</p>}
      </div>
      {previous && (
        <p className="bg-wash text-xs text-fg2 px-4 py-2">
          {range.priorRange} · {tn(previous.turns, "1 turn", "{n} turns")} ·{" "}
          {dollars(previous.cost_micros) ?? t("No price given")}
          {missing(previous) && " · " + missing(previous)}
        </p>
      )}
    </div>
  );
}

function download(
  rows: UsageRow[],
  name: (r: UsageRow) => string,
  ws: Workspace,
  range: Window,
  all: boolean,
  by: Group | "workspace",
  focus: Focus[],
) {
  const header = [
    "workspace",
    "from",
    "through",
    "timezone",
    "group",
    "label",
    ...focus.map((f) => f.by + "_filter"),
    "runs",
    "turns",
    "input_tokens",
    "cached_tokens_in_input",
    "output_tokens",
    "cost_usd",
    "turns_without_cost",
    "turns_without_tokens",
  ];
  const data = rows.map((r) => [
    all ? (by === "workspace" ? name(r) : t("All workspaces")) : ws.name,
    isoDay(range.first),
    isoDay(range.last),
    ws.timezone,
    by,
    by === "day" ? r.key : name(r),
    ...focus.map((f) => f.name),
    r.runs,
    r.turns,
    tokens(r) == null ? null : r.tokens_in,
    tokens(r) == null ? null : r.tokens_cached,
    tokens(r) == null ? null : r.tokens_out,
    r.cost_micros == null ? null : r.cost_micros / 1000000,
    r.turns_without_cost,
    r.turns_without_tokens,
  ]);
  const url = URL.createObjectURL(
    new Blob(["\uFEFF", csv(header, data)], { type: "text/csv;charset=utf-8" }),
  );
  Object.assign(document.createElement("a"), {
    href: url,
    download: "ai-usage-" + isoDay(range.first) + "-" + isoDay(range.last) + ".csv",
  }).click();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
}
