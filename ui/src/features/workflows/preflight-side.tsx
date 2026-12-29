import { ChevronRight, ClipboardCheck, FlaskConical, RefreshCw } from "lucide-react";
import { useState, type ReactNode } from "react";
import type { WorkflowChecked, WorkflowEdge, WorkflowProblem, WorkflowView } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, IconButton, Segmented, Select, StateIcon, Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import { MediaPrices } from "../workflow-media/cost";
import { fairName } from "./hands";
import { type Def, type Step, OUT, portOf, waysOut } from "./model";
import type { Names } from "./names";
import { effectOf, external, routes } from "./preflight";
import { Side } from "./side";
import { problemWords } from "./tool-input-words";
import type { Editing } from "./use-editing";
import { kindNames, nameOf } from "./words";

type Actions = {
  pick: (id: string, problem?: WorkflowProblem) => void;
  tests: () => void;
  settings: () => void;
};
type Props = Actions & { editing: Editing; names: Names; workflow: WorkflowView; close: () => void };

export function Preflight({ editing: e, names, workflow, close, ...actions }: Props) {
  const [chosen, choose] = useState("");
  const [mode, view] = useState<Mode>("steps");
  const idle = e.saving !== "unsaved" && e.saving !== "saving";
  const online = useHas("workflows.validate");
  const may = useMay("workflows.validate");
  const hasTests = useHas("workflows.tests");
  const canTest = useMay("workflows.tests");
  const check = useOp(
    "workflows.validate",
    { definition: e.credential ? undefined : e.def },
    { enabled: idle && may && !e.credential, topics: ["connections", "mcp_servers", "agents", "workflows"] },
  );
  const fits =
    e.saving === "saved" && workflow.hash === e.hash() && !workflow.unpublished && workflow.state === "live";
  return (
    <Side
      lead={<ClipboardCheck size={17} aria-hidden />}
      title={t("Before you run")}
      onClose={close}
      actions={
        online &&
        may && (
          <IconButton
            icon={RefreshCw}
            label={t("Check again")}
            size="sm"
            disabled={!idle || e.credential || check.isFetching}
            onClick={() => void check.refetch()}
          />
        )
      }
    >
      <div className="flex flex-col gap-3 text-sm [overflow-wrap:anywhere]">
        <p className="text-fg2">
          {fits
            ? t("Checking the live version. Nothing runs here.")
            : t("Checking the drawing shown here. Nothing runs here.")}
        </p>
        {e.credential ? (
          <p>{t("Remove the sign-in value from the workflow. Use a saved secret instead.")}</p>
        ) : !may || !online ? (
          <p>{t("Workflow checks are not available here.")}</p>
        ) : !idle || check.isFetching ? (
          <Waiting />
        ) : check.error ? (
          <ErrorNote error={check.error} onRetry={() => void check.refetch()} />
        ) : check.data ? (
          <Report
            chosen={chosen}
            choose={choose}
            mode={mode}
            view={view}
            def={e.def}
            names={names}
            checked={check.data}
            {...actions}
          />
        ) : (
          <Waiting />
        )}
        {hasTests && canTest && (
          <Button icon={FlaskConical} size="sm" onClick={actions.tests}>
            {t("Open saved tests")}
          </Button>
        )}
      </div>
    </Side>
  );
}

type Mode = "steps" | "actions" | "stops";
type Row = {
  step: Step;
  note?: ReactNode;
  children?: ReactNode;
  pick: Actions["pick"];
  problem?: WorkflowProblem;
};
function Jump({ step, pick, note, children, problem }: Row) {
  return (
    <li className="border-b border-line last:border-0">
      <button
        type="button"
        onClick={() => pick(step.id, problem)}
        className="flex w-full items-center gap-2 rounded-md px-1 py-2 text-left hover:bg-hover"
      >
        <span className="min-w-0 flex-1">
          <span className="block font-medium">{nameOf(step)}</span>
          {note && <span className="mt-0.5 block text-fg2">{note}</span>}
        </span>
        <ChevronRight size={15} aria-hidden className="shrink-0 text-mute" />
      </button>
      {children}
    </li>
  );
}

const effectWords = {
  send: "Sends data outside",
  publish: "Publishes",
  spend: "Spends money",
  delete: "Deletes",
  admin: "Changes access or settings",
  act: "Takes an action",
  write: "Changes workspace data",
  read: "Reads data",
  fetch: "Looks up outside data",
  unknown: "Action not known yet",
  dynamic: "Decided when it runs",
} as const;

function assigned(step: Step, names: Names) {
  const id = step.config?.agent_id;
  const name = id ? fairName(names.agent(String(id))) : fairName(names.team.find((x) => x.lead)?.name);
  return name ? t("Agent · {name}", { name }) : id ? t("Agent name unavailable") : t("Your lead agent");
}
function pathLabel(step: Step, edge: WorkflowEdge) {
  const p = portOf(edge);
  if (step.kind === "human" && p === OUT)
    return step.on_error === "continue" ? t("Any answer or a failure") : t("Any answer");
  if (p === OUT) return "";
  const choices =
    step.kind === "human" ? step.config?.choices : step.kind === "switch" ? step.config?.cases : null;
  if (choices && (!Array.isArray(choices) || choices.some((c) => !c || typeof c !== "object")))
    return t("Unknown path");
  return String(waysOut(step).find((port) => port.id === p)?.label || t("Unknown path"));
}
function stopRule(n: Step) {
  return [
    n.on_error === "continue"
      ? t("Go on without it")
      : n.on_error === "branch"
        ? t("Take the failure path")
        : t("Stop on failure"),
    n.retry?.attempts && n.retry.attempts > 1 ? t("Up to {n} attempts", { n: n.retry.attempts }) : null,
    n.kind === "each" && n.config?.on_item_error === "continue" ? t("Skip failed items") : null,
    n.kind === "end" && n.config?.failed ? t("Ends as a failure") : null,
  ]
    .filter(Boolean)
    .join(" · ");
}

function Report({
  chosen,
  choose,
  mode,
  view,
  def,
  checked,
  names,
  pick,
  settings,
}: Actions & {
  def: Def;
  checked: WorkflowChecked;
  names: Names;
  chosen: string;
  choose: (s: string) => void;
  mode: Mode;
  view: (m: Mode) => void;
}) {
  const start = def.nodes.some((n) => n.kind === "trigger" && n.id === chosen) ? chosen : "";
  const { starts, steps, outgoing, unanswered, path, joins, broken } = routes(def, start);
  const errors = checked.problems.filter((p) => p.severity === "error");
  const warnings = checked.problems.length - errors.length;
  const valid = checked.ok && !broken && !!starts.length;
  const effects = steps
    .map((step) => ({ step, effect: effectOf(step, checked) }) as const)
    .filter((x) => x.effect !== null);
  const risky = effects.filter((x) => external(x.effect));
  const questions = steps.filter((n) => n.kind === "human");
  const count = steps.filter((n) => n.kind !== "trigger").length;
  const stepsById = new Map(def.nodes.map((n) => [n.id, n]));
  const waits = def.settings?.timeout_minutes;
  function next(n: Step) {
    return (outgoing.get(n.id) ?? [])
      .map((e) => {
        const label = pathLabel(n, e);
        return [label, nameOf(stepsById.get(e.to))].filter(Boolean).join(" → ");
      })
      .join(" · ");
  }
  function detail(n: Step) {
    if (n.kind === "trigger") return checked.starts[starts.indexOf(n)] ?? null;
    if (n.kind === "human")
      return [
        typeof n.config?.question === "string" ? n.config.question : null,
        n.config?.deadline ? t("Answer within {time}", { time: String(n.config.deadline) }) : null,
        next(n),
      ]
        .filter(Boolean)
        .join(" · ");
    if (n.kind === "agent") return assigned(n, names);
    if (n.kind === "model") return t("Uses AI without tools, even in a trial.");
    if (n.kind === "workflow") return names.workflow(String(n.config?.workflow_id)) ?? t("Another workflow");
    if (n.kind === "tool" || n.kind === "browser" || n.kind === "computer" || n.kind === "media")
      return names.tool(String(n.config?.tool)) ?? t(kindNames[n.kind]);
    return [t(kindNames[n.kind]), ["condition", "switch", "each", "wait"].includes(n.kind) ? next(n) : null]
      .filter(Boolean)
      .join(" · ");
  }
  return (
    <>
      <div role="status" className="space-y-1 rounded-lg border border-line bg-surface px-3 py-2.5">
        <div className="flex items-center gap-2 font-medium">
          <StateIcon tone={valid ? (warnings ? "needs" : "done") : "trouble"} />
          {valid
            ? tn(def.nodes.length, "1 step checked", "{n} steps checked")
            : errors.length
              ? tn(errors.length, "1 thing to put right", "{n} things to put right")
              : t("Check the connections between steps")}
        </div>
        {warnings > 0 && <p className="text-fg2">{tn(warnings, "1 warning", "{n} warnings")}</p>}
        {!valid && <p className="text-fg2">{t("Fix the drawing before relying on these paths.")}</p>}
      </div>
      {checked.problems.length > 0 && (
        <ul className="max-h-48 overflow-y-auto rounded-md border border-line bg-surface px-2">
          {[...checked.problems]
            .sort((a, b) => Number(a.severity === "warning") - Number(b.severity === "warning"))
            .map((p, i) => {
              const step = p.node ? stepsById.get(p.node) : null;
              const problem = problemWords(p);
              const words = (
                <>
                  <span className="font-medium">{p.severity === "error" ? t("Fix this") : t("Warning")}</span>{" "}
                  · {problem.message} {problem.fix}
                </>
              );
              return step ? (
                <Jump key={i} step={step} note={words} pick={pick} problem={problem} />
              ) : (
                <li className="px-1 py-2" key={i}>
                  {words}
                </li>
              );
            })}
        </ul>
      )}
      {starts.length > 1 && (
        <Select
          label={t("Follow from")}
          value={start || "*"}
          onChange={(s) => choose(s === "*" ? "" : s)}
          options={[
            { value: "*", label: t("All starts") },
            ...starts.map((s, i) => ({
              value: s.id,
              label: s.title?.trim() || checked.starts[i] || nameOf(s),
            })),
          ]}
        />
      )}
      <p className="text-fg2">
        {[
          tn(count, "1 connected step", "{n} connected steps"),
          tn(questions.length, "1 question", "{n} questions"),
          tn(risky.length, "1 known sensitive action", "{n} known sensitive actions"),
        ].join(" · ")}
      </p>
      {effects.some(({ effect }) => effect === "dynamic" || effect === "unknown") && (
        <p className="text-fg2">{t("Other actions may depend on the run.")}</p>
      )}
      <Segmented<Mode>
        label={t("Workflow checks")}
        value={mode}
        onChange={view}
        options={[
          { value: "steps", label: t("Review") },
          { value: "actions", label: t("Permissions") },
          { value: "stops", label: t("Stops") },
        ]}
      />
      {mode === "steps" ? (
        <>
          <p className="text-fg2">
            {questions.length
              ? t("Questions wait for a person. Each connected step appears once, including alternate paths.")
              : t("No question asks a person to review this work. Action permissions still apply.")}
          </p>
          <MediaPrices settings={def.settings} steps={steps} pick={pick} />
          <ul aria-label={t("Connected steps")}>
            {steps.map((n) => (
              <Jump
                key={n.id}
                step={n}
                pick={pick}
                note={
                  <>
                    {n.kind === "human" || n.kind === "agent" ? (
                      <span className="font-medium text-fg">
                        {n.kind === "human" ? t("Ask a person") : t("Assigned")}
                        {" · "}
                      </span>
                    ) : null}
                    {detail(n)}
                  </>
                }
              />
            ))}
          </ul>
        </>
      ) : mode === "actions" ? (
        <>
          <p className="text-fg2">
            {t(
              "Answering a question never grants permission. Chausar checks each action when it runs. Existing permissions may already cover it.",
            )}
          </p>
          {!effects.length && <p>{t("No tool or AI actions on these paths.")}</p>}
          {!!effects.length && (
            <ul aria-label={t("Actions and permissions")}>
              {effects
                .toSorted((a, b) => Number(external(b.effect)) - Number(external(a.effect)))
                .map(({ step: n, effect }) => {
                  if (!effect) return null;
                  const trail = path(n.id);
                  return (
                    <Jump
                      key={n.id}
                      step={n}
                      pick={pick}
                      note={
                        n.kind === "agent"
                          ? t("Agent tools depend on the request.")
                          : n.kind === "model"
                            ? t("Uses AI without tools, even in a trial.")
                            : n.kind === "workflow"
                              ? t("Open that workflow to check its own steps.")
                              : t(effectWords[effect])
                      }
                    >
                      {valid && external(effect) && (
                        <details key={start} className="mb-2 rounded-md bg-inner px-2 py-2">
                          <summary className="cursor-pointer font-medium">
                            {unanswered.has(n.id)
                              ? t("Path without a human answer")
                              : t("These paths pass through a human answer")}
                          </summary>
                          <p className="mt-2 text-fg2">
                            {t(
                              "One route in the drawing. Conditions, loops and parallel work can change what runs.",
                            )}
                          </p>
                          <ol className="mt-2 space-y-1">
                            {trail.map(({ step, via }) => (
                              <li key={step.id}>
                                <button
                                  type="button"
                                  className="text-left text-accent-text hover:underline"
                                  onClick={() => pick(step.id)}
                                >
                                  {[nameOf(step), via ? pathLabel(step, via) : null]
                                    .filter(Boolean)
                                    .join(" → ")}
                                </button>
                              </li>
                            ))}
                          </ol>
                        </details>
                      )}
                    </Jump>
                  );
                })}
            </ul>
          )}
        </>
      ) : (
        <>
          <p className="text-fg2">
            {waits
              ? t("Stop the run after {n} minutes, including waits.", { n: waits })
              : t("No overall time limit is set here.")}
          </p>
          <Button size="sm" onClick={settings}>
            {t("Workflow settings")}
          </Button>
          <ul aria-label={t("Stop rules")}>
            {steps
              .filter((n) => n.kind !== "trigger")
              .map((n) => (
                <Jump
                  key={n.id}
                  step={n}
                  pick={pick}
                  note={[
                    stopRule(n),
                    joins.has(n.id)
                      ? n.join === "any"
                        ? t("First path to arrive")
                        : t("Wait for active paths")
                      : null,
                    n.kind === "human" && n.config?.deadline ? next(n) : null,
                    n.on_error === "branch"
                      ? (outgoing.get(n.id) ?? [])
                          .filter((e) => portOf(e) === "error")
                          .map((e) => nameOf(stepsById.get(e.to)))
                          .join(", ") || t("Unknown path")
                      : null,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                />
              ))}
          </ul>
        </>
      )}
    </>
  );
}
