import { type ReactNode, useState } from "react";
import type { Figure, Query, Summary } from "@/contracts";
import { type OpName, useHasAll, useOp, useWorkspace } from "@/engine";
import { FigureLink } from "@/features/money/figures";
import { taskWords } from "@/features/work/words";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, SearchField, StateLabel, Waiting, full, money } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { evidenceDate, researchCitation, researchLimit } from "./report-research";
import { type Citation, type Topic, workspaceDay } from "./report-starters";

const refresh = { topics: ["objects", "money", "privacy", "devices", "workspaces"], every: 60_000 };
const records = ["objects.query", "objects.get", "objects.type_get"] as const;
const link = "block min-h-9 w-full py-1.5 text-left wrap-anywhere hover:underline";

function useAvailable(ops: readonly OpName[]) {
  const can = useCan();
  return useHasAll(ops) && ops.every(can);
}

function unavailable() {
  return <p>{t("These sources aren’t available here. Add the details you know.")}</p>;
}

function metrics(s: Summary) {
  return [
    { label: t("Payments received"), figures: s.received, basis: "amount" },
    { label: t("Refunds"), figures: s.refunded, basis: "amount" },
    { label: t("Expenses"), figures: s.expenses, basis: "amount" },
    { label: t("Still owed across all open invoices"), figures: s.outstanding, basis: "balance" },
  ] as const;
}

function period(s: Summary) {
  return t("Money · {from} to {to}", { from: s.from, to: s.to });
}

function hasRecords(f: Figure) {
  return Number.isSafeInteger(f.minor) && f.ids.length > 0;
}

// Static report text is a dated copy. Do not copy customer names or private record IDs.
export function moneyCopy(s: Summary) {
  const lines = metrics(s).map(({ label, figures }) => {
    const amounts = Object.values(figures).map((f) =>
      hasRecords(f)
        ? money(f) + " " + f.currency + " (" + t("Source records · {n}", { n: f.ids.length }) + ")"
        : t("Amount unavailable"),
    );
    return "- " + label + " · " + (amounts.join(", ") || t("No matching records"));
  });
  return [period(s), "", ...lines].join("\n");
}

// Keep the contributing record sets in memory only for the life of this draft.
// The same total and count can belong to entirely different transactions.
export function moneyEvidence(s: Summary) {
  const proof = metrics(s).map(({ figures }) =>
    Object.keys(figures)
      .sort()
      .map((key) => {
        const f = figures[key]!;
        return [key, f.currency, f.minor, [...f.ids].sort()];
      }),
  );
  return { from: s.from, to: s.to, text: moneyCopy(s), proof: JSON.stringify(proof) };
}

export type MoneyEvidence = ReturnType<typeof moneyEvidence>;
export const useMoneyAccess = () => useAvailable(["money.summary", ...records]);

export function MoneySources({
  insert,
  replace,
}: {
  insert?: (evidence: MoneyEvidence) => void;
  replace?: boolean;
}) {
  const allowed = useMoneyAccess();
  const [from, start] = useState("");
  const [to, end] = useState("");
  const custom = !!from || !!to;
  const valid = !custom || (!!from && !!to && from <= to);
  const q = useOp("money.summary", custom ? { from, to } : {}, { ...refresh, enabled: allowed && valid });
  if (!allowed) return unavailable();
  return (
    <div className="space-y-2 text-sm">
      {insert && (
        <details>
          <summary className="cursor-pointer font-medium text-link">{t("Choose report dates")}</summary>
          <div className="flex flex-wrap items-end gap-2">
            <Field label={t("First day")}>
              <Input type="date" value={from} onChange={(e) => start(e.target.value)} />
            </Field>
            <Field label={t("Last day")}>
              <Input type="date" value={to} onChange={(e) => end(e.target.value)} />
            </Field>
            <Button
              size="sm"
              onClick={() => {
                start("");
                end("");
              }}
            >
              {t("Month to date")}
            </Button>
          </div>
          <p>{t("The outstanding balance always covers all open invoices today.")}</p>
        </details>
      )}
      {!valid ? (
        <p role="status">{t("Choose both dates in order.")}</p>
      ) : q.error ? (
        <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
      ) : !q.data ? (
        <Waiting rows={2} />
      ) : (
        <MoneyFigures s={q.data} insert={insert} replace={replace} busy={q.isFetching} />
      )}
    </div>
  );
}

function MoneyFigures({
  s,
  insert,
  replace,
  busy,
}: {
  s: Summary;
  insert?: (evidence: MoneyEvidence) => void;
  replace?: boolean;
  busy: boolean;
}) {
  return (
    <div className="space-y-2 text-sm">
      <h3 className="font-medium">{period(s)}</h3>
      <dl className="divide-y divide-line">
        {metrics(s).map(({ label, figures, basis }) => (
          <div key={label} className="flex flex-wrap justify-between gap-x-3 gap-y-1 py-2">
            <dt className="text-fg2">{label}</dt>
            <dd className="flex min-w-0 flex-wrap gap-2">
              {!Object.keys(figures).length && t("No matching records")}
              {Object.values(figures).map((f) =>
                !hasRecords(f) ? (
                  <span className="nums" key={f.currency}>
                    {t("Amount unavailable")}
                  </span>
                ) : (
                  <FigureLink key={f.currency} label={label} f={f} basis={basis} />
                ),
              )}
            </dd>
          </div>
        ))}
      </dl>
      {insert && metrics(s).some(({ figures }) => Object.values(figures).some(hasRecords)) && (
        <Button
          className="h-auto! min-h-8 max-w-full whitespace-normal! py-1"
          size="sm"
          disabled={busy}
          onClick={() => insert(moneyEvidence(s))}
        >
          {replace ? t("Replace the figures shown above") : t("Insert these figures in the report")}
        </Button>
      )}
    </div>
  );
}

export type SourcePicker = {
  selected: Citation[];
  toggle: (item: Citation) => void;
};

function SourceRow({
  item,
  picker,
  open,
  refreshing,
  children,
}: {
  item: Citation;
  picker?: SourcePicker;
  open: () => void;
  refreshing: boolean;
  children: ReactNode;
}) {
  if (!picker)
    return (
      <button type="button" className={link} onClick={open}>
        {children}
      </button>
    );
  const selected = picker.selected.find((c) => c.key === item.key);
  return (
    <button
      type="button"
      aria-pressed={!!selected}
      disabled={
        refreshing || (!selected && item.version !== undefined && picker.selected.length >= researchLimit)
      }
      className="flex min-h-10 w-full items-center justify-between gap-3 border-b border-line py-2 text-left hover:bg-hover disabled:opacity-50"
      onClick={() => picker.toggle(item)}
    >
      <bdi className="min-w-0 wrap-anywhere">{selected?.text ?? item.text}</bdi>
      <span className="shrink-0 font-medium text-link">{selected ? t("Remove") : t("Include")}</span>
    </button>
  );
}

function Records({ title, query, picker }: { title: string; query: Query; picker?: SourcePicker }) {
  const { timezone: timeZone, id } = useWorkspace();
  const q = useOp("objects.query", { ...query, limit: 4 }, refresh);
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!q.data) return <Waiting rows={2} />;
  const rows = q.data.rows ?? [];
  return (
    <div>
      <h3 className="font-medium">{title}</h3>
      {rows.map((r) => {
        if (r.workspace_id !== id || r.type !== query.type || r.archived || r.merged_into) return null;
        const name = r.title || t("Untitled");
        const when =
          r.type === "appointment" && typeof r.fields.starts_at === "number"
            ? full(r.fields.starts_at, { timeZone }) +
              (typeof r.fields.ends_at === "number" ? " – " + full(r.fields.ends_at, { timeZone }) : "")
            : r.type === "commitment" && typeof r.fields.due_on === "string"
              ? t("Due on {date}", { date: r.fields.due_on })
              : r.type === "evidence"
                ? evidenceDate(r, timeZone)
                : t("Updated on {date}", { date: full(r.updated_at, { timeZone }) });
        const kind =
          r.type === "appointment"
            ? t("Booked appointment")
            : r.type === "commitment"
              ? t("Commitment")
              : t("Saved evidence");
        return (
          <SourceRow
            key={r.id}
            item={
              r.type === "evidence"
                ? researchCitation(r, timeZone)
                : { key: r.id, text: [kind, name, when].join(" · ") }
            }
            picker={picker}
            refreshing={q.isFetching}
            open={() => openPanel("entry", r.id)}
          >
            <bdi className="text-link">{name}</bdi>
            <span className="block text-fg2">{when}</span>
          </SourceRow>
        );
      })}
      {!q.data.total && <p className="py-1 text-fg2">{t("No matching records")}</p>}
      {q.data.total > rows.length && (
        <p>{t("Showing {n} of {total}", { n: rows.length, total: q.data.total })}</p>
      )}
    </div>
  );
}

function WorkSources({ search, picker, due }: { search: string; picker?: SourcePicker; due?: string }) {
  const { id, timezone: timeZone } = useWorkspace();
  const q = useOp(
    "tasks.board",
    { search, ...(due && { focus: "open" as const }) },
    { ...refresh, topics: [...refresh.topics, "tasks"] },
  );
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!q.data) return <Waiting rows={2} />;
  const tasks = q.data.tasks.filter(
    (task) =>
      task.workspace_id === id &&
      (!due || (task.due_at != null && workspaceDay(timeZone, task.due_at) <= due)),
  );
  return (
    <div>
      <h3 className="font-medium">{due ? t("Tasks due today or overdue") : t("From the work board")}</h3>
      {tasks.slice(0, 5).map((task) => {
        const updated = t("Updated on {date}", { date: full(task.updated_at, { timeZone }) });
        const deadline =
          task.due_at == null ? "" : t("Due on {date}", { date: full(task.due_at, { timeZone }) });
        const text = [t("Task"), task.title, t(taskWords[task.state]?.[1] ?? task.state), deadline, updated]
          .filter(Boolean)
          .join(" · ");
        return (
          <SourceRow
            key={task.id}
            item={{ key: task.id, text }}
            picker={picker}
            refreshing={q.isFetching}
            open={() => openPanel("task", task.id)}
          >
            <bdi className="block text-link">{task.title}</bdi>
            <span className="flex flex-wrap items-center gap-x-2 text-fg2">
              <StateLabel state={task.state} words={taskWords} />
              {deadline || updated}
            </span>
          </SourceRow>
        );
      })}
      {!tasks.length && !q.data.more && <p>{t("No matching tasks")}</p>}
      {(q.data.more || tasks.length > 5) && <p>{t("Some tasks are not shown. Narrow your search.")}</p>}
    </div>
  );
}

// briefings.today can ask a model for a summary. These previews only read local records.
export function ReportSources({ topic, picker }: { topic: Topic; picker?: SourcePicker }) {
  const { timezone } = useWorkspace();
  const [filter, setFilter] = useState("");
  const search = filter.trim();
  const work = useAvailable(["tasks.board", "tasks.get"]) && canOpen("task");
  const read = useAvailable(records) && canOpen("entry");
  if (topic === "figures") return <MoneySources />;
  if (topic === "status" ? !work : !read && (topic !== "day" || !work)) return unavailable();
  const placeholder = {
    day: t("Find an appointment, promise or task"),
    meeting: t("Find a booked appointment"),
    research: t("Search saved evidence"),
    status: t("Search tasks, results or agents"),
  }[topic];
  return (
    <div className="min-w-0 space-y-3 text-sm">
      <SearchField value={filter} onChange={setFilter} placeholder={placeholder} />
      {topic === "status" ? (
        <WorkSources search={search} picker={picker} />
      ) : topic === "research" ? (
        <>
          <Records
            picker={picker}
            title={t("Recently updated evidence")}
            query={{ type: "evidence", search, sort: [{ field: "updated_at", dir: "desc" }] }}
          />
          <p className="text-fg2">
            {picker
              ? t(
                  "This lists saved evidence only. Check each claim against the original. No web search has run.",
                )
              : t("Add links to your request or attach files in chat. No web search has run.")}
          </p>
        </>
      ) : !read ? (
        unavailable()
      ) : (
        <Records
          picker={picker}
          title={
            topic === "day"
              ? t("Today’s booked appointments")
              : t("Appointments booked for today and the next 7 days")
          }
          query={{
            type: "appointment",
            search,
            where: [
              { field: "state", op: "eq", value: "scheduled" },
              { field: "starts_at", op: "within_days", value: { next: topic === "day" ? 0 : 7 } },
            ],
            sort: [{ field: "starts_at", dir: "asc" }],
          }}
        />
      )}
      {topic === "day" && read && (
        <Records
          picker={picker}
          title={t("Promises due or overdue")}
          query={{
            type: "commitment",
            search,
            where: [
              { field: "state", op: "in", value: ["open", "missed"] },
              { field: "due_on", op: "lte", value: workspaceDay(timezone) },
            ],
            sort: [{ field: "due_on", dir: "asc" }],
          }}
        />
      )}
      {topic === "day" &&
        (work ? <WorkSources due={workspaceDay(timezone)} search={search} picker={picker} /> : unavailable())}
    </div>
  );
}
