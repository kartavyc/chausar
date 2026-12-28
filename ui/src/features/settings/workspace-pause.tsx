import { useState } from "react";
import { useAction, useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Section, Waiting, full } from "@/kit";
import { useOwner } from "@/shell/role";

export function WorkspacePause() {
  const owner = useOwner();
  const available = useHasAll(["workspaces.pause_status", "workspaces.set_paused"]);
  const ws = useWorkspace();
  const server = useCurrentServer();
  return owner && available ? <Controls key={JSON.stringify([server.id, ws.id])} /> : null;
}

function Controls() {
  const workspace = useWorkspace();
  const status = useOp("workspaces.pause_status", {}, { topics: ["holds", "jobs"] });
  const change = useAction("workspaces.set_paused", { quiet: true });
  const [review, setReview] = useState<string>();
  const current = status.data;
  const paused = current?.hold?.why === "operator";
  const confirming = review !== undefined && review === current?.revision;
  const result = change.data?.revision === current?.revision ? change.data : undefined;
  function apply() {
    if (!current || current.workspace_id !== workspace.id || !confirming) return;
    change.mutate(
      { paused: !paused, revision: current.revision },
      {
        onSettled: () => {
          setReview(undefined);
          void status.refetch();
        },
      },
    );
  }
  if (current?.hold && !paused) return null;
  return (
    <Section title={t("Work in {name}", { name: workspace.name })}>
      {status.error ? (
        <ErrorNote error={status.error} onRetry={() => void status.refetch()} />
      ) : !current || current.workspace_id !== workspace.id ? (
        <Waiting />
      ) : (
        <div className="space-y-3">
          <p role="status" className="font-medium">
            {paused && current.hold
              ? t("Paused since {when}", { when: full(current.hold.since) })
              : t("Accepting new work")}
          </p>
          {paused && result && result.stopped_runs > 0 && (
            <p>{tn(result.stopped_runs, "Stopped 1 run.", "Stopped {n} runs.")}</p>
          )}
          <p className="text-fg2">
            {t(
              "Pausing stops agent and workflow runs, including approved actions waiting to start. Actions already sent may still finish.",
            )}
          </p>
          <p className="text-fg2">
            {t(
              "While paused, Chausar refuses new chat requests, incoming mail and webhooks. A service may retry or sync messages later.",
            )}
          </p>
          <p className="text-fg2">
            {t(
              "Resuming skips missed routine and workflow times. Stopped runs and queued chat messages need your attention. Other background jobs can continue.",
            )}
          </p>
          {paused && current.running_jobs > 0 && (
            <p role="status">
              {tn(
                current.running_jobs,
                "1 background job is still running.",
                "{n} background jobs are still running.",
              )}
            </p>
          )}
          {change.error && <ErrorNote error={change.error} />}
          {confirming ? (
            <div className="space-y-2">
              <p role="status">
                {paused
                  ? t("Resume work in {name}?", { name: workspace.name })
                  : t("Stop current runs and pause {name}?", { name: workspace.name })}
              </p>
              <div className="flex flex-wrap gap-2">
                <Button kind={paused ? "primary" : "danger"} busy={change.isPending} onClick={apply}>
                  {paused ? t("Confirm resume") : t("Confirm pause")}
                </Button>
                <Button disabled={change.isPending} onClick={() => setReview(undefined)}>
                  {t("Cancel")}
                </Button>
              </div>
            </div>
          ) : (
            <Button
              disabled={change.isPending || status.isFetching}
              onClick={() => {
                change.reset();
                setReview(current.revision);
              }}
            >
              {paused ? t("Resume workspace") : t("Pause workspace")}
            </Button>
          )}
        </div>
      )}
    </Section>
  );
}
