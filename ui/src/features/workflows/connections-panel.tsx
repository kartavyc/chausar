import { Trash2 } from "lucide-react";
import type { WorkflowEdge } from "@/contracts";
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
  waysOut,
} from "./connections";
import { Fold } from "./fold";
import { type Def, type Step, find } from "./model";
import { nameOf } from "./words";

type Props = { step: Step; def: Def; change: (f: (d: Def) => Def) => void };

/** Draw the same paths from the step settings, including lines the canvas cannot draw. */
export function ConnectionsPanel({ step, def, change }: Props) {
  const ways = waysOut(step);
  const lines = [...new Map(def.edges.map((e) => [edgeId(e), e])).values()];
  const out = lines.filter((e) => e.from === step.id);
  const broken = out.filter((e) => connectionIssue(def, e, e));
  const incoming = lines.filter((e) => e.to === step.id && endpointIssue(find(def, e.from), step, portOf(e)));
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
      key={broken.length + incoming.length > 0 ? "repair" : "connect"}
      title={t("What comes next")}
      open={broken.length + incoming.length > 0}
    >
      {broken.map((e) => (
        <LineSettings key={edgeId(e)} line={e} step={step} def={def} change={change} />
      ))}
      {incoming.map((e) => (
        <div key={edgeId(e)} className="flex items-center gap-1">
          <p className="flex-1 text-sm text-fail">
            {t("Check the line from {step}.", { step: nameOf(find(def, e.from)) })}
          </p>
          {cut(e)}
        </div>
      ))}
      {ways.map((p) => {
        const joined = out.filter((e) => portOf(e) === p.id && !broken.includes(e));
        const free = def.nodes.filter((n) => !connectionIssue(def, edge(step.id, p.id, n.id)));
        return (
          <div key={p.id} className="flex flex-col gap-1.5">
            {p.label && <p className="font-medium">{p.label}</p>}
            {joined.map((e) => (
              <LineSettings key={edgeId(e)} line={e} step={step} def={def} change={change} />
            ))}
            {free.length > 0 && (
              <Select
                label={p.label ? t("Go to, for {path}", { path: p.label }) : t("Go to")}
                value=""
                placeholder={joined.length ? t("Also go to") : t("Choose a step")}
                onChange={(to) => change((d) => connect(d, step.id, p.id, to))}
                options={free.map((n) => ({ value: n.id, label: nameOf(n) }))}
              />
            )}
          </div>
        );
      })}
    </Fold>
  );
}

function LineSettings({ line, step, def, change }: Props & { line: WorkflowEdge }) {
  const target = nameOf(find(def, line.to));
  const port = portOf(line);
  const issue = connectionIssue(def, line, line);
  const replace = (path: string, to: string) => change((d) => connect(d, step.id, path, to, line));
  const targets = def.nodes.filter(
    (n) => n.id !== line.to && !connectionIssue(def, edge(step.id, port, n.id), line),
  );
  const paths = waysOut(step).filter(
    (p) => p.id !== port && !connectionIssue(def, edge(step.id, p.id, line.to), line),
  );
  return (
    <div className="flex flex-col gap-1.5">
      {issue && <p className="text-sm text-fail">{t("Repair the line to {step}.", { step: target })}</p>}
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
      {issue && paths.length > 0 && (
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
