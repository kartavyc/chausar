import { useState } from "react";
import type { Figure, Query, Summary } from "@/contracts";
import { type OpName, useHasAll, useOp, useWorkspace } from "@/engine";
import { FigureLink } from "@/features/money/figures";
import { taskWords } from "@/features/work/words";
import { t } from "@/i18n";
import { Button, ErrorNote, SearchField, StateLabel, Waiting, full, money } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { type Topic, workspaceDay } from "./report-starters";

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

function recordedAmount(f: Figure) {
  return Number.isSafeInteger(f.minor) && f.ids.length ? money(f) : t("Amount unavailable");
}

// Static report text is a dated copy. Do not copy customer names or private record IDs.
export function moneyCopy(s: Summary) {
  const lines = metrics(s).map(({ label, figures }) => {
    const amounts = Object.values(figures).map(recordedAmount);
    return "- " + label + " · " + (amounts.join(", ") || t("No matching records"));
  });
  return [period(s), "", ...lines].join("\n");
}

export function MoneySources({ insert }: { insert?: (text: string) => void }) {
  const allowed = useAvailable(["money.summary", ...records]);
  const q = useOp("money.summary", {}, { ...refresh, enabled: allowed });
  if (!allowed) return unavailable();
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  const s = q.data;
  if (!s) return <Waiting rows={2} />;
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
                insert || !f.ids.length ? (
                  <span className="nums" key={f.currency}>
                    {recordedAmount(f)}
                  </span>
                ) : (
                  <FigureLink key={f.currency} label={label} f={f} basis={basis} />
                ),
              )}
            </dd>
          </div>
        ))}
      </dl>
      {insert &&
        metrics(s).some(({ figures }) =>
          Object.values(figures).some((f) => f.ids.length && Number.isSafeInteger(f.minor)),
        ) && (
          <Button
            className="h-auto! min-h-8 max-w-full whitespace-normal! py-1"
            size="sm"
            disabled={q.isFetching}
            onClick={() => insert(moneyCopy(s))}
          >
            {t("Insert these figures in the report")}
          </Button>
        )}
    </div>
  );
}

function Records({ title, query }: { title: string; query: Query }) {
  const { timezone, id } = useWorkspace();
  const q = useOp("objects.query", { ...query, limit: 4 }, refresh);
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!q.data) return <Waiting rows={2} />;
  const rows = q.data.rows ?? [];
  return (
    <div>
      <h3 className="font-medium">{title}</h3>
      {rows.map((r) => {
        if (r.workspace_id !== id || r.type !== query.type) return null;
        const when =
          typeof r.fields.starts_at === "number"
            ? full(r.fields.starts_at, { timeZone: timezone })
            : typeof r.fields.due_on === "string"
              ? r.fields.due_on
              : t("Updated on {date}", { date: full(r.updated_at, { timeZone: timezone }) });
        return (
          <button type="button" className={link} key={r.id} onClick={() => openPanel("entry", r.id)}>
            <bdi className="text-link">{r.title || t("Untitled")}</bdi>
            <span className="block text-fg2">{when}</span>
          </button>
        );
      })}
      {!q.data.total && <p className="py-1 text-fg2">{t("No matching records")}</p>}
      {q.data.total > rows.length && (
        <p>{t("Showing {n} of {total}", { n: rows.length, total: q.data.total })}</p>
      )}
    </div>
  );
}

function WorkSources({ search }: { search: string }) {
  const { id, timezone } = useWorkspace();
  const q = useOp("tasks.board", { search }, { topics: ["tasks", "devices", "privacy"] });
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!q.data) return <Waiting rows={2} />;
  const { tasks, more } = q.data;
  return (
    <div>
      <h3 className="font-medium">{t("From the work board")}</h3>
      {tasks.slice(0, 5).map(
        (task) =>
          task.workspace_id === id && (
            <button key={task.id} type="button" className={link} onClick={() => openPanel("task", task.id)}>
              <bdi className="block text-link">{task.title}</bdi>
              <span className="flex flex-wrap items-center gap-x-2 text-fg2">
                <StateLabel state={task.state} words={taskWords} />
                {t("Updated on {date}", { date: full(task.updated_at, { timeZone: timezone }) })}
              </span>
            </button>
          ),
      )}
      {!tasks.length && <p>{t("No matching tasks")}</p>}
      {(more || tasks.length > 5) && <p>{t("Only the first five tasks are shown.")}</p>}
    </div>
  );
}

// briefings.today can ask a model for a summary. These previews only read local records.
export function ReportSources({ topic }: { topic: Topic }) {
  const { timezone } = useWorkspace();
  const [filter, setFilter] = useState("");
  const search = filter.trim();
  const work = useAvailable(["tasks.board", "tasks.get"]);
  const read = useAvailable(records);
  if (topic === "figures") return <MoneySources />;
  if (topic === "status" ? !work || !canOpen("task") : !read || !canOpen("entry")) return unavailable();
  const placeholder = {
    day: t("Find an appointment or promise"),
    meeting: t("Find a booked appointment"),
    research: t("Search saved evidence"),
    status: t("Search tasks, results or agents"),
  }[topic];
  return (
    <div className="min-w-0 space-y-3 text-sm">
      <SearchField value={filter} onChange={setFilter} placeholder={placeholder} />
      {topic === "status" ? (
        <WorkSources search={search} />
      ) : topic === "research" ? (
        <>
          <Records
            title={t("Recently updated evidence")}
            query={{ type: "evidence", search, sort: [{ field: "updated_at", dir: "desc" }] }}
          />
          <p className="text-fg2">
            {t("Add links to your request or attach files in chat. No web search has run.")}
          </p>
        </>
      ) : (
        <Records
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
      {topic === "day" && (
        <Records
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
    </div>
  );
}
