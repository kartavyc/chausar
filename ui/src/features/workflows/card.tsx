import { Handle, type NodeProps, Position, useConnection, useUpdateNodeInternals } from "@xyflow/react";
import { Plus, TriangleAlert } from "lucide-react";
import { createContext, use, useLayoutEffect, useRef } from "react";
import type { WorkflowStepView } from "@/contracts";
import { t } from "@/i18n";
import { Elapsed, StateIcon, cx } from "@/kit";
import { type Port, IN, OUT, canEnter } from "./connections";
import type { Step } from "./model";
import { asks, busy } from "./overlay";
import { StepIcon } from "./step-icon";
import { nameOf, stepState } from "./words";

export type CardData = {
  step: Step;
  agentChanged?: boolean;
  ports: (Port & { open: boolean })[];
  detail: string;
  top: boolean;
  down: boolean;
  problem?: { severity: "error" | "warning"; message: string };
  run?: WorkflowStepView;
  /** A run is shown and this step has not come up in it. */
  idle: boolean;
};
export const BoardContext = createContext<{
  readOnly: boolean;
  add: (from: string, port: string, anchor: HTMLElement) => void;
  insert: (edge: string, anchor: HTMLElement) => void;
  cut: (edge: string) => void;
}>({ readOnly: true, add: () => {}, insert: () => {}, cut: () => {} });

const dot =
  "size-2.5! rounded-full! border! border-field! bg-surface! min-w-0! min-h-0! after:absolute after:-inset-2 hover:border-accent! hover:bg-accent!";

/** One step on the canvas: an icon, its name, and what it does. */
export function Card({ data, selected }: NodeProps & { data: CardData }) {
  const { step, ports, detail, problem, run, idle } = data;
  const { readOnly, add } = use(BoardContext);
  // A handle can change sides on a drag without the card changing size.
  const update = useUpdateNodeInternals();
  const handles = JSON.stringify([data.top, data.down, ports.map((p) => p.id)]);
  const previous = useRef(handles);
  useLayoutEffect(() => {
    if (previous.current === handles) return;
    previous.current = handles;
    update(step.id);
  }, [handles, step.id, update]);
  const drawing = useConnection((c) => c.inProgress);
  const state = run && stepState(run);
  const several = ports.length > 1 || (ports[0] && ports[0].id !== OUT);
  const waiting = asks(run);
  const working = busy(run);
  return (
    <div
      data-workflow-step={step.id}
      className={cx(
        "w-60 rounded-md border bg-surface text-left shadow-[0_1px_2px_rgb(16_24_40/0.04)]",
        selected
          ? "border-focus outline-1 outline-focus"
          : waiting
            ? "border-wait-ring"
            : run?.state === "failed"
              ? "border-fail-line"
              : working
                ? "border-accent"
                : "border-line-strong",
        data.agentChanged && "ring-2 ring-accent ring-offset-2",
        (idle || run?.state === "skipped") && "opacity-55",
      )}
    >
      {data.agentChanged && (
        <p className="border-b border-line px-3 py-1 text-sm text-accent-text">
          {t("Agent suggests a change")}
        </p>
      )}
      {canEnter(step) && (
        <Handle
          id={IN}
          type="target"
          position={data.top ? Position.Top : Position.Left}
          isConnectable={!readOnly}
          className={cx(dot, !data.top && "top-7!", readOnly && "opacity-0")}
        />
      )}
      <div className="flex items-start gap-2.5 px-3 py-2">
        <StepIcon step={step} className="mt-0.5" />
        <div className="min-w-0 flex-1">
          <p className="truncate font-medium leading-5">{nameOf(step)}</p>
          <p className="truncate text-sm leading-5 text-mute">{detail}</p>
        </div>
        {state ? (
          <StateIcon tone={state.tone} className="mt-0.5" />
        ) : (
          problem && (
            <TriangleAlert
              size={15}
              aria-label={problem.message}
              className={cx("mt-0.5 shrink-0", problem.severity === "error" ? "text-fail" : "text-mute")}
            />
          )
        )}
      </div>
      {state && run && (waiting || working || run.state === "failed") && (
        <p
          className={cx(
            "flex items-center gap-1.5 border-t border-line px-3 py-1 text-sm",
            waiting ? "text-wait-strong" : run.state === "failed" ? "text-fail" : "text-fg2",
          )}
        >
          <span className="truncate">{state.text}</span>
          {run.progress && (
            <span className="nums">
              {t("{n} of {total}", { n: run.progress.finished, total: run.progress.total })}
            </span>
          )}
          {working && run.started_at && <Elapsed since={run.started_at} className="ml-auto text-mute" />}
        </p>
      )}
      {several ? (
        <ul className="border-t border-line py-0.5">
          {ports.map((p) => (
            <li key={p.id} className="relative flex h-6 items-center justify-end px-3 text-sm text-fg2">
              <span className={cx("truncate", run?.ports.includes(p.id) && "font-medium text-fg")}>
                {p.label}
              </span>
              <Out port={p} step={step} readOnly={readOnly} drawing={drawing} add={add} />
            </li>
          ))}
        </ul>
      ) : (
        ports[0] && (
          <Out
            port={ports[0]}
            step={step}
            readOnly={readOnly}
            drawing={drawing}
            add={add}
            single
            down={data.down}
          />
        )
      )}
    </div>
  );
}

function Out({
  port,
  step,
  readOnly,
  drawing,
  add,
  single,
  down,
}: {
  port: Port & { open: boolean };
  step: Step;
  readOnly: boolean;
  drawing: boolean;
  add: (from: string, port: string, anchor: HTMLElement) => void;
  single?: boolean;
  down?: boolean;
}) {
  return (
    <>
      <Handle
        id={port.id}
        type="source"
        position={down ? Position.Bottom : Position.Right}
        isConnectable={!readOnly}
        className={cx(dot, single && !down && "top-7!", readOnly && "opacity-0")}
      />
      {port.open && !readOnly && !drawing && port.id !== "error" && (
        <span
          className={cx(
            "nodrag nopan pointer-events-none absolute left-full flex -translate-y-1/2 items-center pl-1.5",
            single ? "top-7" : "top-1/2",
          )}
        >
          <span className="h-px w-4 bg-line-strong" aria-hidden />
          <button
            type="button"
            aria-label={
              port.label
                ? t("Add a step after {step}, {path}", { step: nameOf(step), path: port.label })
                : t("Add a step after {step}", { step: nameOf(step) })
            }
            onClick={(e) => {
              e.stopPropagation();
              add(step.id, port.id, e.currentTarget);
            }}
            className="pointer-events-auto grid size-5 place-items-center rounded-sm border border-line-strong bg-surface text-mute hover:border-accent hover:text-accent-text"
          >
            <Plus size={13} aria-hidden />
          </button>
        </span>
      )}
    </>
  );
}
