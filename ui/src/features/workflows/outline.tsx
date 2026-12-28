/** The workflow as an indented list: the same steps as on the canvas, for reading and for a phone. */
import { CornerDownRight, Plus, TriangleAlert } from "lucide-react";
import { useMemo } from "react";
import type { WorkflowProblem } from "@/contracts";
import { t } from "@/i18n";
import { StateIcon, cx } from "@/kit";
import { type Def, type Line, OUT, type Step, outline, portOf } from "./model";
import type { Names } from "./names";
import { type RunLook, asks, busy } from "./overlay";
import { StepIcon } from "./step-icon";
import { type AgentEdits, agentLabel } from "./agent-focus";
import { detail, nameOf, stepState } from "./words";

type Props = {
  def: Def;
  names: Names;
  look?: RunLook;
  problems?: WorkflowProblem[];
  selected: readonly string[];
  agentChanges?: readonly string[];
  agentEdits?: AgentEdits;
  onSelect: (ids: string[]) => void;
  /** Leave out to look only. */
  onAdd?: (
    place: { after: string; port: string } | { on: { from: string; port?: string; to: string } },
    anchor: HTMLElement,
  ) => void;
};

export function Outline(p: Props) {
  const lines = useMemo(() => outline(p.def), [p.def]);
  return (
    <div className="mx-auto w-full max-w-[42rem] px-6 py-5 narrow:px-3">
      <Lines lines={lines} {...p} />
    </div>
  );
}
function Lines({ lines, ...p }: Props & { lines: Line[] }) {
  return (
    <ol data-rows className="flex flex-col gap-1.5">
      {lines.map((l, i) => {
        if (l.is === "step") {
          const next = lines[i + 1];
          const open = p.onAdd && next?.is === "step" ? edgeTo(p.def, l.step, next.step) : undefined;
          return (
            <li key={l.step.id}>
              <StepRow step={l.step} {...p} />
              {open && (
                <AddHere
                  label={t("Add a step after {step}", { step: nameOf(l.step) })}
                  onClick={(el) =>
                    p.onAdd?.({ on: { from: open.from, port: open.port ?? undefined, to: open.to } }, el)
                  }
                />
              )}
            </li>
          );
        }
        if (l.is === "branch")
          return (
            <li
              key={`${l.from}.${l.port.id}.${i}`}
              className="ml-4 border-l border-line pl-4 narrow:ml-2 narrow:pl-2.5"
            >
              <p className="py-1 text-sm font-medium text-fg2">{l.port.label}</p>
              {l.lines.length ? (
                <Lines lines={l.lines} {...p} />
              ) : (
                <p className="pb-1 text-sm text-mute">{t("Straight on")}</p>
              )}
            </li>
          );
        if (l.is === "onward")
          return (
            <li key={`to.${l.to.id}.${i}`}>
              <button
                type="button"
                onClick={() => p.onSelect([l.to.id])}
                className="flex items-center gap-2 rounded-sm px-1 py-0.5 text-sm text-mute hover:bg-hover"
              >
                <CornerDownRight size={14} aria-hidden />
                {t("Goes on at “{step}”", { step: nameOf(l.to) })}
              </button>
            </li>
          );
        if (!p.onAdd) return null;
        return (
          <li key={`add.${l.from}.${l.port}`}>
            <button
              type="button"
              onClick={(e) => p.onAdd?.({ after: l.from, port: l.port }, e.currentTarget)}
              className="flex h-9 w-full items-center gap-2 rounded-md border border-dashed border-line-strong px-3 text-left text-mute hover:border-field hover:text-fg touch:h-11"
            >
              <Plus size={15} aria-hidden />
              {t("Add a step")}
            </button>
          </li>
        );
      })}
    </ol>
  );
}
const edgeTo = (def: Def, a: Step, b: Step) =>
  def.edges.find((e) => e.from === a.id && e.to === b.id && (portOf(e) === OUT || portOf(e) === "done"));

const AddHere = ({ label, onClick }: { label: string; onClick: (el: HTMLElement) => void }) => (
  <button
    type="button"
    aria-label={label}
    title={t("Add a step here")}
    onClick={(e) => onClick(e.currentTarget)}
    className="mx-auto -mb-1.5 flex h-3 w-full items-center justify-center text-transparent transition-colors hover:text-accent-text focus-visible:text-accent-text touch:h-6 touch:text-mute"
  >
    <Plus size={13} aria-hidden />
  </button>
);

function StepRow({
  step,
  def,
  names,
  look,
  problems,
  selected,
  agentChanges,
  agentEdits,
  onSelect,
}: Props & { step: Step }) {
  const run = look?.steps.get(step.id);
  const label = agentLabel(step.id, agentChanges, agentEdits);
  const state = run && stepState(run);
  const problem =
    !look &&
    (problems?.find((p) => p.node === step.id && p.severity === "error") ??
      problems?.find((p) => p.node === step.id));
  const on = selected.includes(step.id);
  const waiting = asks(run);
  return (
    <button
      type="button"
      data-row
      aria-pressed={on}
      onClick={() => onSelect([step.id])}
      className={cx(
        "flex min-h-13 w-full items-start gap-3 rounded-md border bg-surface px-3 py-2 text-left hover:bg-hover",
        on
          ? "border-focus outline-1 outline-focus"
          : waiting
            ? "border-wait-ring"
            : busy(run)
              ? "border-accent"
              : "border-line",
        label && "ring-2 ring-accent ring-offset-2",
        look && (!run || run.state === "skipped") && "opacity-55",
      )}
    >
      <StepIcon step={step} className="mt-0.5" />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium">{nameOf(step)}</span>
        {label && <span className="block text-sm text-accent-text">{label}</span>}
        <span className="line-clamp-2 text-sm text-mute">{detail(step, def, names)}</span>
      </span>
      {state ? (
        <span
          className={cx(
            "flex shrink-0 items-center gap-1.5 text-sm",
            waiting ? "text-wait-strong" : run?.state === "failed" ? "text-fail" : "text-mute",
          )}
        >
          <StateIcon tone={state.tone} />
          <span className="narrow:hidden">{state.text}</span>
        </span>
      ) : (
        problem && (
          <TriangleAlert
            size={15}
            aria-label={problem.message}
            className={cx("mt-0.5 shrink-0", problem.severity === "error" ? "text-fail" : "text-mute")}
          />
        )
      )}
    </button>
  );
}
