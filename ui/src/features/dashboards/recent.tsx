import { useState } from "react";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Row, StateLabel, Time, Waiting, cx } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useAsleep } from "@/shell/asleep";
import { runWords, runState } from "@/features/workflows/words";

const groups = ["recent", "active", "waiting", "failed", "done"] as const;
type Group = (typeof groups)[number];
const category = (state: string): Group | null => {
  if (["failed", "over_budget", "blocked"].includes(state)) return "failed";
  if (["waiting", "needs_you", "queued"].includes(state)) return "waiting";
  if (["working", "running", "checking"].includes(state)) return "active";
  return state === "done" ? "done" : null;
};
// The cap applies to each list separately. Agent turns and workflows are different records.
// One workflow may contain several turns, so never count them as completed customer outcomes.
export function Recent() {
  const agents = useHas("runs.list");
  const workflows = useHas("workflows.runs");
  const asleep = useAsleep();
  const [filter, set] = useState<Group>("recent");
  const [expanded, expand] = useState(false);
  const a = useOp("runs.list", { limit: 50 }, { topics: ["tasks", "messages"], every: 60000 });
  const w = useOp(
    "workflows.runs",
    { limit: 50 },
    { topics: ["workflow_runs", "workflow_steps"], every: 60000 },
  );
  if (!agents && !workflows) return null;
  const waiting = (agents && a.isPending) || (workflows && w.isPending);
  const problem = a.error ?? w.error;
  if (problem)
    return (
      <ErrorNote
        error={problem}
        onRetry={() => {
          if (agents) void a.refetch();
          if (workflows) void w.refetch();
        }}
      />
    );
  if (waiting) return <Waiting rows={1} />;
  const records = [
    ...(a.data ?? []).map((run) => ({
      id: run.id,
      title: run.title,
      state: run.state,
      at: run.created_at,
      kind: "agent",
    })),
    ...(w.data?.runs ?? []).map((run) => ({
      id: run.id,
      title: run.title,
      state: runState(run),
      at: run.created_at,
      kind: "workflow",
    })),
  ].sort((x, y) => y.at - x.at);
  if (!records.length) return null;
  const status = (s: string) => (asleep && category(s) === "active" ? "waiting" : s);
  const subset = (f: Group) => records.filter((row) => f === "recent" || category(status(row.state)) === f);
  const labels = {
    recent: t("Recent activity"),
    active: t("Running"),
    waiting: t("Waiting"),
    failed: t("Blocked or failed"),
    done: t("Done"),
  };
  const visible = subset(filter);
  return (
    <section aria-label={t("Agents and workflows")} className="mb-7">
      <h2 className="font-semibold">{t("Agents and workflows")}</h2>
      <p className="mb-3 text-sm text-mute">
        {t("Latest 50 agent runs and 50 workflow runs. Open a count to see the work behind it.")}
      </p>
      <div className="mb-2 grid grid-cols-5 gap-2 narrow:grid-cols-2">
        {groups.map((k) => (
          <button
            type="button"
            key={k}
            aria-pressed={filter === k}
            onClick={() => {
              set(k);
              expand(false);
            }}
            className={cx(
              "rounded-lg border px-3 py-2 text-left hover:bg-hover",
              filter === k ? "border-accent bg-hover" : "border-line bg-surface",
            )}
          >
            <span className="block text-sm text-fg2">{labels[k]}</span>
            <span
              className={cx(
                "text-xl font-semibold tabular-nums",
                k === "failed" && subset(k).length > 0 && "text-fail",
              )}
            >
              {subset(k).length}
            </span>
          </button>
        ))}
      </div>
      {visible.length ? (
        <List aria-label={labels[filter]}>
          {visible.slice(0, expanded ? undefined : 4).map((r) => (
            <Row
              key={r.kind + r.id}
              title={r.title || (r.kind === "agent" ? t("Agent") : t("Workflow"))}
              stack
              sub={r.kind === "agent" ? t("Agent") : t("Workflow")}
              meta={
                <>
                  <Time at={r.at} />
                  <StateLabel state={status(r.state)} words={r.kind === "workflow" ? runWords : undefined} />
                </>
              }
              {...(r.kind === "workflow"
                ? { to: "/workflows/runs/" + r.id }
                : { onOpen: () => openPanel("run", r.id) })}
            />
          ))}
        </List>
      ) : (
        <p className="py-3 text-sm text-mute">{t("No recent work in this group.")}</p>
      )}
      {visible.length > 4 && (
        <Button kind="ghost" size="sm" onClick={() => expand(!expanded)}>
          {expanded ? t("Show fewer") : t("Show all {n}", { n: visible.length })}
        </Button>
      )}
    </section>
  );
}
