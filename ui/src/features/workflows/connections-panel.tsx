import { Trash2 } from "lucide-react";
import { type Ref, useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { IconButton, Select } from "@/kit";
import {
  connect,
  connectionIssue,
  disconnect,
  edge,
  edgeId,
  endpointIssue,
  portOf,
  type Port,
  same,
  waysOut,
} from "./connections";
import { type DataConnectionRefusal, connectionFeedback, refusedLine } from "./connection-feedback";
import { type DataPortType, type WorkflowEdge, dataLabel, outputTypes } from "./data-ports";
import { Fold } from "./fold";
import { type Def, type Step, find } from "./model";
import { nameOf } from "./words";

type Props = { step: Step; def: Def; change: (f: (d: Def) => Def) => void };

/** Draw the same paths from the step settings, including lines the canvas cannot draw. */
export function ConnectionsPanel({
  step,
  def,
  change,
  failure,
  focus,
}: Props & { failure?: DataConnectionRefusal; focus: number }) {
  const ways = waysOut(step);
  const exact = refusedLine(def, failure);
  const byPath = new Map<string, WorkflowEdge>();
  const duplicates = new Set<string>();
  for (const e of def.edges) {
    const id = edgeId(e);
    const existing = byPath.get(id);
    if (existing) duplicates.add(id);
    if (!existing || e === exact || (existing !== exact && e.type)) byPath.set(id, e);
  }
  const lines = [...byPath.values()];
  const out = lines.filter((e) => e.from === step.id);
  const serverReason = (e: WorkflowEdge) => (exact && same(exact, e) ? failure?.reason : undefined);
  const broken = out.flatMap((e) => {
    const reason =
      serverReason(e) ??
      connectionIssue(def, e, e) ??
      (e.type && duplicates.has(edgeId(e)) ? "duplicate" : undefined);
    return reason ? [{ e, reason }] : [];
  });
  const incoming = lines.flatMap((e) => {
    if (e.to !== step.id || e.from === e.to) return [];
    const reason = serverReason(e) ?? endpointIssue(find(def, e.from), step, e, def.inputs);
    return reason ? [{ e, reason }] : [];
  });
  const review = failure?.node === step.id ? (exact ?? broken[0]?.e ?? incoming[0]?.e) : undefined;
  const repairFocus = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (review && focus) repairFocus.current?.focus();
  }, [review, focus]);
  if (!ways.length && !broken.length && !incoming.length) return null;
  const cut = (e: WorkflowEdge) => (
    <IconButton
      size="sm"
      icon={Trash2}
      label={t("Remove this line")}
      onClick={() => change((d) => disconnect(d, e))}
    />
  );
  return (
    <Fold
      key={review && focus ? focus : broken.length + incoming.length > 0 ? "repair" : "connect"}
      title={t("What comes next")}
      open={broken.length + incoming.length > 0}
    >
      {broken.map(({ e, reason }) => (
        <LineSettings
          key={edgeId(e)}
          line={e}
          step={step}
          def={def}
          change={change}
          reason={reason}
          focusRef={review && same(review, e) ? repairFocus : undefined}
        />
      ))}
      {incoming.map(({ e, reason }) => (
        <div key={edgeId(e)} className="flex items-start gap-1">
          <div className="min-w-0 flex-1">
            <Repair
              def={def}
              line={e}
              reason={reason}
              focusRef={review && same(review, e) ? repairFocus : undefined}
            />
          </div>
          {cut(e)}
        </div>
      ))}
      {ways.map((p) => {
        const joined = out.filter((e) => portOf(e) === p.id && !broken.some((line) => same(line.e, e)));
        return (
          <div key={p.id} className="flex flex-col gap-1.5">
            {p.label && <p className="font-medium">{p.label}</p>}
            {joined.map((e) => (
              <LineSettings key={edgeId(e)} line={e} step={step} def={def} change={change} />
            ))}
            <AddConnection step={step} def={def} change={change} port={p} joined={joined.length > 0} />
          </div>
        );
      })}
    </Fold>
  );
}

const ORDER = "order";
const typeChoices = (
  types: readonly DataPortType[],
): { value: typeof ORDER | DataPortType; label: string }[] => [
  { value: ORDER, label: t("Order only") },
  ...types.map((value) => ({ value, label: dataLabel(value) })),
];

function AddConnection({ step, def, change, port, joined }: Props & { port: Port; joined: boolean }) {
  const [chosen, setChosen] = useState<typeof ORDER | DataPortType>(ORDER);
  const offered = outputTypes(step, port.id, def.inputs);
  const type = chosen !== ORDER && offered.includes(chosen) ? chosen : null;
  const free = def.nodes.filter((n) => !connectionIssue(def, edge(step.id, port.id, n.id, type)));
  if (!free.length && !type) return null;
  return (
    <>
      {offered.length > 0 && (
        <Select
          label={port.label ? t("New line type for {path}", { path: port.label }) : t("New line type")}
          value={type ?? ORDER}
          options={typeChoices(offered)}
          onChange={setChosen}
        />
      )}
      {free.length > 0 ? (
        <Select
          label={port.label ? t("Go to, for {path}", { path: port.label }) : t("Go to")}
          value=""
          placeholder={joined ? t("Also go to") : t("Choose a step")}
          onChange={(to) => change((d) => connect(d, step.id, port.id, to, undefined, type))}
          options={free.map((n) => ({ value: n.id, label: nameOf(n) }))}
        />
      ) : (
        <p className="text-sm text-mute" role="status">
          {t("No available step accepts this data.")}
        </p>
      )}
      {type && (
        <p className="text-sm text-mute">{t("Choose the value to use in the next step’s settings.")}</p>
      )}
    </>
  );
}

function LineSettings({
  line,
  step,
  def,
  change,
  reason,
  focusRef,
}: Props & { line: WorkflowEdge; reason?: string; focusRef?: Ref<HTMLParagraphElement> }) {
  const target = nameOf(find(def, line.to));
  const port = portOf(line);
  const replace = (path: string, to: string, type = line.type) =>
    change((d) => connect(d, step.id, path, to, line, type));
  const targets = def.nodes.filter(
    (n) => n.id !== line.to && !connectionIssue(def, edge(step.id, port, n.id, line.type), line),
  );
  const paths = waysOut(step).filter(
    (p) => p.id !== port && !connectionIssue(def, edge(step.id, p.id, line.to, line.type), line),
  );
  const validTypes = outputTypes(step, port, def.inputs).filter(
    (type) => !connectionIssue(def, edge(step.id, port, line.to, type), line),
  );
  const orderWorks = !connectionIssue(def, edge(step.id, port, line.to), line);
  const typeOptions = typeChoices(validTypes).filter((opt) => opt.value !== ORDER || orderWorks);
  return (
    <div className="flex flex-col gap-1.5">
      {reason && <Repair def={def} line={line} reason={reason} focusRef={focusRef} />}
      <div className="flex items-center gap-1">
        {targets.length ? (
          <Select
            className="flex-1"
            label={t("Change destination from {step}", { step: target })}
            value=""
            placeholder={target}
            options={targets.map((n) => ({ value: n.id, label: nameOf(n) }))}
            onChange={(to) => replace(port, to)}
          />
        ) : (
          <span className="min-w-0 flex-1 truncate rounded-md border border-line px-2.5 py-1">{target}</span>
        )}
        <IconButton
          size="sm"
          icon={Trash2}
          label={t("Do not go to {step}", { step: target })}
          onClick={() => change((d) => disconnect(d, line))}
        />
      </div>
      {(line.type || validTypes.length > 0) &&
        typeOptions.length > 0 &&
        reason !== "crosses_loop" &&
        reason !== "circle" && (
          <Select<typeof ORDER | DataPortType>
            label={t("Line type to {step}", { step: target })}
            value={line.type && !validTypes.includes(line.type) ? undefined : (line.type ?? ORDER)}
            placeholder={line.type ? dataLabel(line.type) : undefined}
            options={typeOptions}
            onChange={(type) => replace(port, line.to, type === ORDER ? null : type)}
          />
        )}
      {reason && paths.length > 0 && (
        <Select
          label={t("Choose a path to {step}", { step: target })}
          value=""
          placeholder={t("Choose a path")}
          options={paths.map((p) => ({ value: p.id, label: p.label || t("Continue") }))}
          onChange={(path) => replace(path, line.to)}
        />
      )}
    </div>
  );
}

function Repair({
  def,
  line,
  reason,
  focusRef,
}: {
  def: Def;
  line: WorkflowEdge;
  reason: string;
  focusRef?: Ref<HTMLParagraphElement>;
}) {
  const feedback = connectionFeedback(def, line, reason);
  return (
    <div>
      <p ref={focusRef} tabIndex={-1} className="text-sm text-fail">
        {feedback?.message ?? t("Repair the line to {step}.", { step: nameOf(find(def, line.to)) })}
      </p>
      {feedback && <p className="text-sm text-mute">{feedback.fix}</p>}
    </div>
  );
}
