/** One run on its own page, drawn with the version it was started with. Nothing here changes the workflow. */
import { ListTree, Network } from "lucide-react";
import { useMemo, useState } from "react";
import type { WorkflowRunView } from "@/contracts";
import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, IconButton, List, Page, Segmented, Waiting, useStore } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { go, usePlace } from "@/shell/router";
import type { ScreenProps } from "@/shell/feature";
import { Canvas } from "./canvas";
import { defOf, find } from "./model";
import { useNames } from "./names";
import { Outline } from "./outline";
import { asks, useLook, useRun } from "./overlay";
import { RunStrip } from "./run-strip";
import { RunRow } from "./runs-side";
import { Side } from "./side";
import { StepIcon } from "./step-icon";
import { StepResult } from "./step-result";
import { viewing } from "./view";
import { nameOf, needsYou } from "./words";

export default function RunScreen({ params }: ScreenProps) {
  const id = params.id ?? "";
  return <RunPage key={id} id={id} />;
}

function RunPage({ id }: { id: string }) {
  // Keep the drawing while loading another pass, never a different run's actions.
  const [iter, setIter] = useState<string | undefined>();
  const q = useRun(id, iter, true);
  return q.data ? (
    <Run key={id} run={q.data} query={q} onRound={setIter} />
  ) : (
    <Page title={t("Workflow run")} up={{ to: "/workflows", label: t("Workflows") }}>
      {q.error ? <ErrorNote error={q.error} onRetry={() => void q.refetch()} /> : <Waiting rows={3} />}
    </Page>
  );
}

function Run({
  run,
  query,
  onRound,
}: {
  run: WorkflowRunView;
  query: ReturnType<typeof useRun>;
  onRound: (iter: string | undefined) => void;
}) {
  const def = useMemo(() => defOf(run.definition), [run.definition]);
  const names = useNames();
  const look = useLook(run, def);
  const narrow = useNarrow();
  const chosen = useStore(viewing, (s) => s.view);
  const as = narrow ? "list" : chosen;
  const waiting = run.steps.find((s) => s.id === run.waits.find(needsYou)?.step_id) ?? run.steps.find(asks);
  // A failed run offers receipt review on the strip, even for a different pass.
  const [picked, setPicked] = useState<string | null>(
    run.state === "failed" ? null : (waiting?.node_id ?? null),
  );
  const step = find(def, picked);
  const result = step && look?.steps.get(step.id);
  const own = run.workflow_id;
  const history = new URLSearchParams(usePlace().query);
  const fromHistory = history.get("history") === "1";
  history.delete("history");
  return (
    <Page
      flush
      width="full"
      title={run.title}
      up={
        fromHistory
          ? {
              to: "/workflows/runs" + (history.size ? "?" + history.toString() : ""),
              label: t("Run history"),
            }
          : own
            ? { to: `/workflows/${own}`, label: t("Workflow") }
            : run.routine_id
              ? { to: "/routines", label: t("Routines") }
              : { to: "/workflows", label: t("Workflows") }
      }
      actions={
        <>
          {!narrow && (
            <span className="flex">
              <IconButton
                icon={Network}
                label={t("Show as a drawing")}
                pressed={as === "canvas"}
                onClick={() => viewing.set({ view: "canvas" })}
              />
              <IconButton
                icon={ListTree}
                label={t("Show as a list")}
                pressed={as === "list"}
                onClick={() => viewing.set({ view: "list" })}
              />
            </span>
          )}
          {own && (
            <Button onClick={() => go(`/workflows/${own}?run=${run.id}`)}>{t("Open the workflow")}</Button>
          )}
        </>
      }
    >
      <div className="flex h-full min-h-0">
        <div className="flex min-w-0 flex-1 flex-col">
          <RunStrip
            query={query}
            onStep={(node) => {
              onRound(undefined);
              setPicked(node);
            }}
          />
          {run.children.length > 0 && (
            <div className="border-b border-line px-4 py-2">
              <h2 className="text-sm text-mute">
                {tn(run.children.length, "It started one other run", "It started {n} other runs")}
              </h2>
              <List aria-label={t("Runs it started")}>
                {run.children.map((c) => (
                  <RunRow key={c.id} run={c} named to={`/workflows/runs/${c.id}`} />
                ))}
              </List>
            </div>
          )}
          <div className="min-h-0 flex-1">
            {as === "canvas" ? (
              <Canvas
                def={def}
                names={names}
                look={look}
                selected={step ? [step.id] : []}
                onSelect={(ids) => setPicked(ids.at(-1) ?? null)}
              />
            ) : (
              <div className="h-full overflow-y-auto">
                <Outline
                  def={def}
                  names={names}
                  look={look}
                  selected={step ? [step.id] : []}
                  onSelect={(ids) => setPicked(ids[0] ?? null)}
                />
              </div>
            )}
          </div>
        </div>
        {step && look && (
          <Side lead={<StepIcon step={step} />} title={nameOf(step)} onClose={() => setPicked(null)}>
            {query.isPlaceholderData ? (
              <Waiting rows={3} />
            ) : result ? (
              <StepResult key={result.id} look={look} step={result}>
                {result.progress && <Rounds run={run.id} step={result.id} onRound={onRound} look={look} />}
              </StepResult>
            ) : (
              <p className="text-mute">
                {run.finished_at ? t("The run did not come here.") : t("The run has not come here yet.")}
              </p>
            )}
          </Side>
        )}
      </div>
    </Page>
  );
}

/** Every time round a loop, with the ones that failed at hand. */
export function Rounds({
  run,
  step,
  look,
  onRound,
}: {
  run: string;
  step: string;
  look: { run: WorkflowRunView; steps: Map<string, { id: string; iter: string; node_id: string }> };
  onRound: (iter: string | undefined) => void;
}) {
  const [bad, setBad] = useState(false);
  const q = useOp("workflows.run_rounds", { id: step }, { topics: ["workflow_steps", "workflow_runs"] });
  const rounds = q.data?.filter((r) => !bad || r.error);
  const loop = [...look.steps.values()].find((s) => s.id === step);
  const shown = look.run.rounds[step] as number | undefined;
  if (!loop) return null;
  const name = (n: number) => `${loop.iter ? `${loop.iter}/` : ""}${loop.node_id}:${n}`;
  return (
    <section>
      <div className="mb-1 flex items-center gap-2">
        <h3 className="flex-1 text-sm text-mute">{t("Times round")}</h3>
        <Segmented
          label={t("Which ones")}
          value={bad ? "bad" : "all"}
          onChange={(v) => setBad(v === "bad")}
          options={[
            { value: "all", label: t("All") },
            { value: "bad", label: t("Did not work") },
          ]}
        />
      </div>
      {q.error && <ErrorNote error={q.error} onRetry={() => void q.refetch()} />}
      <ol className="flex max-h-48 flex-wrap gap-1 overflow-y-auto" data-run={run}>
        {rounds?.map((r) => (
          <li key={r.n}>
            <button
              type="button"
              aria-pressed={shown === r.n}
              aria-label={r.error ? t("Pass {n} failed", { n: r.n + 1 }) : undefined}
              title={r.error?.message}
              onClick={() => onRound(name(r.n))}
              className={
                shown === r.n
                  ? "nums h-7 min-w-8 rounded-sm border border-focus px-1.5 text-sm"
                  : `nums h-7 min-w-8 rounded-sm border border-line px-1.5 text-sm hover:bg-hover ${r.error ? "text-fail" : "text-fg2"}`
              }
            >
              {r.n + 1}
            </button>
          </li>
        ))}
      </ol>
      {rounds?.length === 0 && <p className="text-sm text-mute">{t("None")}</p>}
    </section>
  );
}
