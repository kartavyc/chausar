/** One step: its settings, or what happened at it in the run that is being shown. */
import { Copy, Ellipsis, FlaskConical, Play, Trash2 } from "lucide-react";
import type { OnNodeError, WorkflowEdge, WorkflowProblem } from "@/contracts";
import { t } from "@/i18n";
import { Field, IconButton, Menu, Segmented, Select, StateIcon, Textarea } from "@/kit";
import {
  type Config,
  type Def,
  type Step,
  canConnect,
  configure,
  connect,
  disconnect,
  find,
  patch,
  portOf,
  waysOut,
} from "./model";
import { Fold } from "./fold";
import type { Names } from "./names";
import type { RunLook } from "./overlay";
import { Num, Setup, elsewhere } from "./setup";
import { Span } from "./rows";
import { Side } from "./side";
import { StepIcon } from "./step-icon";
import { StepResult } from "./step-result";
import { ValuesProvider } from "./values";
import { kindNames, nameOf } from "./words";

export type Tab = "setup" | "result";

export function StepPanel({
  step,
  def,
  workflow,
  names,
  problems,
  look,
  tab,
  onTab,
  change,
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
  look?: RunLook;
  /** Which side of a step to show while a run is looked at. Kept while going from step to step. */
  tab: Tab;
  onTab: (t: Tab) => void;
  change: (f: (d: Def) => Def, merge?: string) => void;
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
          defaultValue={nameOf(step)}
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
            look && step.kind !== "trigger"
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
          <StepResult look={look} step={result} />
        ) : (
          <ValuesProvider workflow={workflow} node={step.id} run={look?.run.id} def={def}>
            {listed.length > 0 && <Problems list={listed} />}
            <p className="-mb-2 text-sm text-mute">{t(kindNames[step.kind])}</p>
            <Setup
              key={step.id}
              step={step}
              def={def}
              workflow={workflow}
              names={names}
              problems={problems}
              set={set}
              change={change}
            />
            <Onward step={step} def={def} change={change} />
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

/** What comes next, for people who do not want to draw lines. */
function Onward({ step, def, change }: { step: Step; def: Def; change: (f: (d: Def) => Def) => void }) {
  const ways = waysOut(step);
  if (!ways.length) return null;
  return (
    <Fold title={t("What comes next")}>
      {ways.map((p) => {
        const out = def.edges.filter((e) => e.from === step.id && portOf(e) === p.id);
        const free = def.nodes.filter(
          (n) => canConnect(def, step.id, n.id, p.id) && !out.some((e) => e.to === n.id),
        );
        return (
          <div key={p.id} className="flex flex-col gap-1.5">
            {p.label && <p className="font-medium">{p.label}</p>}
            {out.map((e: WorkflowEdge) => (
              <div key={e.to} className="flex items-center gap-1">
                <span className="min-w-0 flex-1 truncate rounded-md border border-line px-2.5 py-1">
                  {nameOf(find(def, e.to))}
                </span>
                <IconButton
                  size="sm"
                  icon={Trash2}
                  label={t("Do not go to {step}", { step: nameOf(find(def, e.to)) })}
                  onClick={() => change((d) => disconnect(d, e))}
                />
              </div>
            ))}
            {free.length > 0 && (
              <Select
                label={p.label ? t("Go to, for {path}", { path: p.label }) : t("Go to")}
                value=""
                placeholder={out.length ? t("Also go to") : t("Choose a step")}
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
  s % 86400 === 0 ? `${s / 86400}d` : s % 3600 === 0 ? `${s / 3600}h` : `${Math.ceil(s / 60)}m`;
const toSecs = (v: string) =>
  Number.parseInt(v) * ({ m: 60, h: 3600, d: 86400, w: 604800 }[v.slice(-1)] ?? 60);
