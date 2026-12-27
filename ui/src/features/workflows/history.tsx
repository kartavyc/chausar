import { History } from "lucide-react";
import type { WorkflowRunState } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Empty, List, Load, Page, Select } from "@/kit";
import { go, usePlace } from "@/shell/router";
import { RunRow, SkippedTimes } from "./runs-side";
import { runWords } from "./words";

const pageSize = 30;
const states: WorkflowRunState[] = ["waiting", "running", "queued", "failed", "done", "cancelled"];

/** Shareable filters, including the position in history. A new filter always starts at the newest run. */
export default function HistoryScreen() {
  const { query } = usePlace();
  const state = states.find((s) => s === query.get("state"));
  const workflow = query.get("workflow") || undefined;
  const trials = query.get("trials") === "1";
  const stamp = Number(query.get("before"));
  const before = Number.isSafeInteger(stamp) && stamp > 0 ? stamp : undefined;
  const workflows = useOp("workflows.list", { archived: true }, { topics: ["workflows"] });
  // Read one extra to avoid an empty final page when the last page is full.
  const runs = useOp(
    "workflows.runs",
    {
      workflow_id: workflow,
      include_skips: !!workflow,
      states: state ? [state] : [],
      trials,
      before,
      limit: pageSize + 1,
    },
    { topics: ["workflow_runs", "workflow_steps", "runs", "workflows"] },
  );
  function change(key: string, value: string) {
    const q = new URLSearchParams(query);
    if (key !== "before") q.delete("before");
    if (value) q.set(key, value);
    else q.delete(key);
    go("/workflows/runs" + (q.size ? "?" + q.toString() : ""), { replace: key !== "before" });
  }
  const back = new URLSearchParams(query);
  back.set("history", "1");
  const choices = (workflows.data?.workflows ?? []).map((w) => ({ value: w.id, label: w.title }));
  if (workflow && !choices.some((w) => w.value === workflow))
    choices.push({ value: workflow, label: t("Selected workflow") });
  return (
    <Page
      title={t("Run history")}
      up={{ to: "/workflows", label: t("Workflows") }}
      tools={
        <>
          <Select
            quiet
            className="max-w-64"
            label={t("Workflow")}
            value={workflow ?? "all"}
            onChange={(v) => change("workflow", v === "all" ? "" : v)}
            options={[{ value: "all", label: t("All workflows and routines") }, ...choices]}
          />
          <Select
            quiet
            label={t("Run status")}
            value={state ?? "all"}
            onChange={(v) => change("state", v === "all" ? "" : v)}
            options={[
              { value: "all", label: t("All statuses") },
              ...states.map((s) => ({ value: s, label: t(runWords[s]![1]) })),
            ]}
          />
          <Checkbox
            checked={trials}
            label={t("Include trials")}
            onChange={(v) => change("trials", v ? "1" : "")}
          />
          {before && (
            <Button size="sm" onClick={() => change("before", "")}>
              {t("Latest runs")}
            </Button>
          )}
        </>
      }
    >
      <SkippedTimes times={runs.data?.skipped} />
      <Load
        query={runs}
        isEmpty={(p) => !p.runs.length}
        empty={
          <Empty
            icon={History}
            title={t("No matching runs")}
            action={
              workflow || state || before ? (
                <Button onClick={() => go("/workflows/runs?trials=1")}>{t("Show all runs")}</Button>
              ) : !trials ? (
                <Button onClick={() => change("trials", "1")}>{t("Include trials")}</Button>
              ) : undefined
            }
          />
        }
      >
        {(p) => (
          <>
            <List aria-label={t("Runs")}>
              {p.runs.slice(0, pageSize).map((r) => (
                <RunRow key={r.id} run={r} named details to={`/workflows/runs/${r.id}?${back}`} />
              ))}
            </List>
            {p.runs.length > pageSize && (
              <Button
                className="mt-3"
                onClick={() => change("before", String(p.runs[pageSize - 1]?.created_at))}
              >
                {t("Show older ones")}
              </Button>
            )}
          </>
        )}
      </Load>
    </Page>
  );
}
