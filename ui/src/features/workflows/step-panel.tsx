/** One step: its settings, or what happened at it in the run that is being shown. */
import { Copy, Ellipsis, FlaskConical, Play, Trash2 } from "lucide-react";
import type { OnNodeError, WorkflowProblem } from "@/contracts";
import { t } from "@/i18n";
import { Field, IconButton, Menu, Segmented, Select, StateIcon, Switch, Textarea } from "@/kit";
import type { DataConnectionRefusal } from "./connection-feedback";
import { ConnectionsPanel } from "./connections-panel";
import { type Config, type Def, type Step, configure, patch } from "./model";
import { Fold } from "./fold";
import type { Names } from "./names";
import type { RunLook } from "./overlay";
import { Num, Setup, elsewhere } from "./setup";
import { Span } from "./rows";
import { Side } from "./side";
import { StepIcon } from "./step-icon";
import { StepResult } from "./step-result";
import type { ToolDrafts } from "./typed-tool-input";
import { ValuesProvider } from "./values";
import { kindNames, nameOf } from "./words";

export type Tab = "setup" | "result";

export function StepPanel({
  step,
  def,
  workflow,
  names,
  problems,
  problemFocus,
  toolDrafts,
  look,
  tab,
  onTab,
  change,
  mayEdit,
  dataConnection,
  connectionFocus,
  onClose,
  onTry,
  onFrom,
  onDuplicate,
  onRemove,
}: {
  step: Step;
  def: Def;
  workflow: string;
  names: Names;
  problems: WorkflowProblem[];
  problemFocus?: WorkflowProblem;
  toolDrafts: Map<string, ToolDrafts>;
  look?: RunLook;
  /** Which side of a step to show while a run is looked at. Kept while going from step to step. */
  tab: Tab;
  onTab: (t: Tab) => void;
  change: (f: (d: Def) => Def, merge?: string) => void;
  mayEdit: boolean;
  dataConnection?: DataConnectionRefusal;
  connectionFocus: number;
  onClose: () => void;
  onTry: () => void;
  onFrom: (run: string) => void;
  onDuplicate: () => void;
  onRemove: () => void;
}) {
  const result = look?.steps.get(step.id);
  const shown = result ? tab : "setup";
  const listed = elsewhere(step.kind, problems);
  const set = (c: Config, field?: string) =>
    change((d) => configure(d, step.id, c), field ? `${step.id}.${field}` : undefined);
  return (
    <Side
      lead={<StepIcon step={step} />}
      title={
        <input
          key={step.id}
          aria-label={t("Name of the step")}
          value={step.title ?? nameOf(step)}
          placeholder={nameOf(step)}
          onChange={(e) => change((d) => patch(d, step.id, { title: e.target.value }), `${step.id}.title`)}
          className="-ml-1 h-8 w-full truncate rounded-sm bg-transparent px-1 font-semibold hover:bg-hover focus:bg-surface"
        />
      }
      actions={
        <Menu
          label={t("More for this step")}
          trigger={<IconButton icon={Ellipsis} label={t("More for this step")} plainTip />}
          items={[
            step.kind !== "trigger" && { label: t("Try up to here"), icon: FlaskConical, onSelect: onTry },
            look && step.kind !== "trigger" && !step.paused
              ? { label: t("Run again from here"), icon: Play, onSelect: () => onFrom(look.run.id) }
              : null,
            { label: t("Make a copy"), icon: Copy, shortcut: "mod+d", onSelect: onDuplicate },
            "separator",
            { label: t("Remove"), icon: Trash2, danger: true, onSelect: onRemove },
          ]}
        />
      }
      onClose={onClose}
    >
      <div className="flex flex-col gap-5">
        {result && (
          <Segmented
            label={t("What to show")}
            className="self-start"
            value={shown}
            onChange={onTab}
            options={[
              { value: "setup", label: t("Settings") },
              { value: "result", label: t("What happened") },
            ]}
          />
        )}
        {shown === "result" && look && result ? (
          <StepResult key={result.id} look={look} step={result} />
        ) : (
          <ValuesProvider workflow={workflow} node={step.id} run={look?.run.id} def={def}>
            {listed.length > 0 && <Problems list={listed} />}
            <p className="-mb-2 text-sm text-mute">{t(kindNames[step.kind])}</p>
            <Switch
              label={t("Pause this branch")}
              hint={t(
                "Runs skip this step and stop this path here. Make the change live to apply it to future live runs.",
              )}
              checked={step.paused === true}
              disabled={!mayEdit}
              onChange={(paused) => change((d) => patch(d, step.id, { paused: paused || undefined }))}
            />
            <Setup
              step={step}
              def={def}
              workflow={workflow}
              names={names}
              problems={problems}
              problemFocus={problemFocus}
              toolDrafts={toolDrafts}
              set={set}
              change={change}
            />
            <ConnectionsPanel
              step={step}
              def={def}
              change={change}
              failure={dataConnection}
              focus={connectionFocus}
            />
            <Care step={step} def={def} change={change} />
          </ValuesProvider>
        )}
      </div>
    </Side>
  );
}

export function Problems({ list }: { list: WorkflowProblem[] }) {
  return (
    <ul className="flex flex-col gap-2 rounded-md border border-line bg-inner px-3 py-2.5">
      {list.map((p, i) => (
        <li key={i} className="flex gap-2">
          <StateIcon tone={p.severity === "error" ? "trouble" : "quiet"} className="mt-0.5" />
          <span>
            <span className="block">{p.message}</span>
            <span className="block text-sm text-mute">{p.fix}</span>
          </span>
        </li>
      ))}
    </ul>
  );
}

/** What to do when it does not work, and other things most steps never need. */
function Care({
  step,
  def,
  change,
}: {
  step: Step;
  def: Def;
  change: (f: (d: Def) => Def, merge?: string) => void;
}) {
  const put = (c: Partial<Step>, field?: string) =>
    change((d) => patch(d, step.id, c), field ? `${step.id}.${field}` : undefined);
  const into = def.edges.filter((e) => e.to === step.id).length;
  const works = !["trigger", "end", "condition", "switch"].includes(step.kind);
  return (
    <Fold title={t("If it does not work, and notes")}>
      {works && (
        <>
          <Field label={t("If it does not work")}>
            <Select<OnNodeError>
              value={step.on_error ?? "stop"}
              onChange={(v) => put({ on_error: v === "stop" ? undefined : v })}
              options={[
                { value: "stop", label: t("Stop and tell me") },
                { value: "continue", label: t("Go on without it") },
                {
                  value: "branch",
                  label: t("Do something else"),
                  hint: t("Adds a way on called “If it fails”."),
                },
              ]}
            />
          </Field>
          <Field
            label={t("Try up to")}
            hint={t("Times in all. Things that were sent or paid are never repeated by a retry.")}
          >
            <Num
              most={10}
              value={step.retry?.attempts ?? 1}
              onChange={(n) => put({ retry: n && n > 1 ? { ...step.retry, attempts: n } : undefined })}
            />
          </Field>
          {step.kind !== "human" && step.kind !== "wait" && (
            <Span
              optional
              label={t("Give up after")}
              value={step.timeout_secs ? secs(step.timeout_secs) : undefined}
              onChange={(v) => put({ timeout_secs: v ? toSecs(v) : undefined }, "timeout")}
            />
          )}
        </>
      )}
      {into > 1 && (
        <Field label={t("When several paths lead here")}>
          <Select
            value={step.join ?? "all"}
            onChange={(v) => put({ join: v === "all" ? undefined : v })}
            options={[
              { value: "all", label: t("Wait for all that are still coming") },
              { value: "any", label: t("Go on with the first") },
            ]}
          />
        </Field>
      )}
      <Field label={t("Note")} optional>
        <Textarea
          value={step.note ?? ""}
          onChange={(e) => put({ note: e.target.value || undefined }, "note")}
          className="min-h-16"
        />
      </Field>
      <p className="text-sm text-mute">
        {t("In formulas this step is {name}.", { name: `nodes.${step.id}.output` })}
      </p>
    </Fold>
  );
}
const secs = (s: number) =>
  s % 86400 === 0 ? `${s / 86400}d` : s % 3600 === 0 ? `${s / 3600}h` : s % 60 === 0 ? `${s / 60}m` : `${s}s`;
const toSecs = (v: string) =>
  Number.parseInt(v) * ({ s: 1, m: 60, h: 3600, d: 86400, w: 604800 }[v.slice(-1)] ?? 60);
