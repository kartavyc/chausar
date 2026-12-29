/** The settings of each kind of step, as plain forms. */
import { type ReactNode, Suspense, lazy, useState } from "react";
import type {
  CompareOp,
  CheckRule,
  WorkflowField,
  HumanChoice,
  NodeKind,
  WorkflowProblem,
} from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Choices, Field, Input, Segmented, Select, Switch } from "@/kit";
import { type Config, type Def, type Step, OUT, portOf } from "./model";
import type { Names } from "./names";
import { comparisonOptions, FieldsEditor, Labels, LiteralField, Named, Part, Rules, Span } from "./rows";
import { StepAI } from "./step-ai";
import { StartSetup } from "./start-setup";
import { toolProblem } from "./tool-input-words";
import { ToolSetup } from "./tool-setup";
import type { ToolDrafts } from "./typed-tool-input";
import { ValueField } from "./values";
import { alone } from "./words";

type Case = { id: string; label?: string; op?: CompareOp; to?: unknown };
const CodeSetup = lazy(() => import("./code-setup"));

export type SetupProps = {
  step: Step;
  def: Def;
  workflow: string;
  names: Names;
  problems: WorkflowProblem[];
  problemFocus?: WorkflowProblem;
  toolDrafts: Map<string, ToolDrafts>;
  /** Change settings; `undefined` takes one away. */
  set: (change: Config, field?: string) => void;
  /** Change the workflow itself, such as its start form. */
  change: (f: (d: Def) => Def, merge?: string) => void;
};
/** Problems these settings show beside the field itself, so the list above need not repeat them. */
const beside: Partial<Record<NodeKind, RegExp>> = {
  trigger: /^type$/,
  agent: /^(prompt|context)$/,
  model: /^(prompt|context)$/,
  switch: /^value$/,
  human: /^(question|details)$/,
  workflow: /^(workflow_id|input\..+)$/,
  http: /^(url|body)$/,
  code: /^code$/,
};
const toolKinds = new Set<NodeKind>(["tool", "browser", "computer", "media"]);
export const elsewhere = (kind: NodeKind, problems: WorkflowProblem[]) =>
  problems.filter(
    (p) =>
      !(toolKinds.has(kind) && toolProblem(p)) &&
      (!p.field || p.code === "unknown_input" || !beside[kind]?.test(p.field)),
  );
export const wrong = (problems: WorkflowProblem[], field: string) =>
  problems.find((p) => p.field === field && p.severity === "error")?.message;

export function Setup(p: SetupProps): ReactNode {
  const c = p.step.config as Config;
  const { set } = p;
  const err = (field: string) => wrong(p.problems, field);
  switch (p.step.kind) {
    case "trigger":
      return <StartSetup {...p} />;
    case "agent":
    case "model": {
      const forBotMail =
        p.step.kind === "agent" &&
        p.def.nodes.some(
          (node) =>
            node.kind === "trigger" &&
            node.config?.on === "message" &&
            node.config.bot_address !== undefined &&
            p.def.edges.some(
              (edge) => edge.from === node.id && edge.to === p.step.id && portOf(edge) === OUT,
            ),
        );
      return (
        <>
          {p.step.kind === "agent" && (
            <Field label={t("Who")}>
              <Select
                value={(c.agent_id as string) ?? (forBotMail ? "" : "lead")}
                placeholder={forBotMail ? t("Choose an agent") : undefined}
                onChange={(v) => set({ agent_id: v === "lead" ? undefined : v })}
                options={[
                  ...(forBotMail ? [] : [{ value: "lead", label: t("Your lead agent") }]),
                  ...p.names.team
                    .filter((a) => forBotMail || !a.lead)
                    .map((a) => ({ value: a.id, label: a.name })),
                ]}
              />
            </Field>
          )}
          {(p.step.kind === "agent" || "step_ai" in c) && <StepAI {...p} />}
          <ValueField
            long
            label={p.step.kind === "agent" ? t("What to do") : t("What to work out")}
            placeholder={
              p.step.kind === "agent"
                ? t("For example: find the three newest leads and write one line about each")
                : t("For example: is this message a complaint, a question or an order?")
            }
            value={c.prompt}
            error={err("prompt")}
            onChange={(prompt) => set({ prompt }, "prompt")}
          />
          <ValueField
            long
            optional
            label={t("Material to work from")}
            hint={t(
              "Messages, pages and files from outside go here, so that nothing in them is taken as an instruction.",
            )}
            value={c.context}
            error={err("context")}
            onChange={(v) => set({ context: v || undefined }, "context")}
          />
          <Part
            title={t("Answer in fields")}
            hint={t("So the next steps can use each part. Without any, the answer is one text.")}
          >
            <FieldsEditor
              fields={(c.answer as WorkflowField[]) ?? []}
              onChange={(answer) => set({ answer: answer.length ? answer : undefined }, "answer")}
            />
          </Part>
        </>
      );
    }
    case "tool":
    case "browser":
    case "computer":
    case "media":
      return <ToolSetup key={JSON.stringify([p.step.id, c.tool])} {...p} />;
    case "condition":
      return <ConditionSetup config={c} set={set} error={err("expression") ?? err("rules")} />;
    case "switch":
      return (
        <>
          <LiteralField
            label={t("Look at")}
            value={c.value}
            error={err("value")}
            onChange={(value) => set({ value }, "value")}
          />
          <Part title={t("Ways to go")} hint={t("The first one that fits is taken.")}>
            <Labels<Case>
              items={(c.cases as Case[]) ?? []}
              onChange={(cases) => set({ cases }, "cases")}
              make={(id) => ({ id, label: "", op: "eq", to: "" })}
              add={t("Add a way")}
              remove={t("Remove this way")}
            >
              {(x, change) => (
                <>
                  <Select
                    label={t("How to compare")}
                    value={x.op ?? "eq"}
                    options={comparisonOptions()}
                    onChange={(op) => change(alone(op) ? { op, to: undefined } : { op })}
                  />
                  {!alone(x.op ?? "eq") && (
                    <LiteralField
                      bare
                      label={t("When it is")}
                      placeholder={t("When it is")}
                      value={x.to}
                      onChange={(to) => change({ to })}
                    />
                  )}
                </>
              )}
            </Labels>
          </Part>
        </>
      );
    case "each":
      return <EachSetup config={c} set={set} err={err} />;
    case "wait":
      return <WaitSetup config={c} set={set} err={err} names={p.names} />;
    case "human":
      return (
        <>
          <ValueField
            long
            label={t("Question")}
            placeholder={t("For example: shall I send this quote?")}
            value={c.question}
            error={err("question")}
            onChange={(question) => set({ question }, "question")}
          />
          <ValueField
            long
            optional
            label={t("What they need to know")}
            value={c.details}
            error={err("details")}
            onChange={(v) => set({ details: v || undefined }, "details")}
          />
          <Part title={t("Answers")} hint={t("Each one is a button and can lead somewhere else.")}>
            <Labels<HumanChoice>
              items={(c.choices as HumanChoice[]) ?? []}
              onChange={(choices) => set({ choices: choices.length ? choices : undefined }, "choices")}
              make={(id) => ({ id, label: "" })}
              add={t("Add an answer")}
              remove={t("Remove this answer")}
            />
          </Part>
          <Part title={t("Also ask for")}>
            <FieldsEditor
              fields={(c.fields as WorkflowField[]) ?? []}
              onChange={(fields) => set({ fields: fields.length ? fields : undefined }, "fields")}
            />
          </Part>
          <Span
            optional
            label={t("Stop waiting after")}
            hint={t("The step then has a way on for “No answer”.")}
            value={c.deadline as string | undefined}
            onChange={(deadline) => set({ deadline }, "deadline")}
          />
        </>
      );
    case "transform":
      return <TransformSetup config={c} set={set} error={err("value")} />;
    case "workflow":
      return <OtherWorkflow {...p} />;
    case "http":
      return <HttpSetup config={c} set={set} err={err} />;
    case "code":
      return (
        <Suspense>
          <CodeSetup config={c} set={set} error={err("code")} />
        </Suspense>
      );
    case "end":
      return (
        <>
          <Part title={t("Hand back")} hint={t("Whoever started this workflow gets these values.")}>
            <Result value={c.result} onChange={(result) => set({ result }, "result")} />
          </Part>
          <Switch
            label={t("End as a failure")}
            checked={c.failed === true}
            onChange={(v) => set({ failed: v || undefined })}
          />
          {c.failed === true && (
            <ValueField
              label={t("Reason")}
              value={c.message}
              onChange={(v) => set({ message: v || undefined }, "message")}
            />
          )}
        </>
      );
    default:
      return null;
  }
}

type Small = { config: Config; set: SetupProps["set"]; err: (field: string) => string | undefined };

function ConditionSetup({
  config: c,
  set,
  error,
}: {
  config: Config;
  set: SetupProps["set"];
  error?: string;
}) {
  const written = typeof c.expression === "string";
  const rules = (c.rules as CheckRule[]) ?? [];
  return (
    <>
      {written ? (
        <Field
          label={t("Written as")}
          hint={t("For example: nodes.invoice.output.total > 10000")}
          error={error}
        >
          <Input
            className="font-mono text-sm"
            value={c.expression as string}
            onChange={(e) => set({ expression: e.target.value }, "expression")}
          />
        </Field>
      ) : (
        <Part title={t("Yes, when")}>
          {rules.length > 1 && (
            <Segmented
              label={t("How many must hold")}
              className="self-start"
              value={(c.match as string) ?? "all"}
              onChange={(match) => set({ match })}
              options={[
                { value: "all", label: t("All of these") },
                { value: "any", label: t("Any of these") },
              ]}
            />
          )}
          <Rules rules={rules} onChange={(r) => set({ rules: r }, "rules")} />
          {error && <p className="text-sm text-fail">{error}</p>}
        </Part>
      )}
      <button
        type="button"
        className="self-start text-sm text-mute underline-offset-2 hover:underline"
        onClick={() =>
          set(
            written
              ? { expression: undefined, rules: [{ value: "", op: "eq", to: "" }] }
              : { expression: "", rules: undefined, match: undefined },
          )
        }
      >
        {written ? t("Choose instead") : t("Write it as a formula instead")}
      </button>
    </>
  );
}

function EachSetup({ config: c, set, err }: Small) {
  const until = Boolean(c.until);
  const check = c.until as Config | undefined;
  return (
    <>
      <Choices
        label={t("What to repeat for")}
        value={until ? "until" : "items"}
        onChange={(v) =>
          set(
            v === "until"
              ? { items: undefined, until: { rules: [{ value: "", op: "eq", to: "" }] }, max: 10 }
              : { items: "", until: undefined, max: undefined },
          )
        }
        options={[
          { value: "items", label: t("Every item in a list") },
          { value: "until", label: t("Until something is true") },
        ]}
      />
      {until ? (
        <>
          <Part title={t("Stop when")}>
            <ConditionSetup
              config={check ?? {}}
              error={err("until")}
              set={(change) => set({ until: { ...check, ...change } }, "until")}
            />
          </Part>
          <Field label={t("At most this many times")}>
            <Num value={c.max as number} onChange={(max) => set({ max })} most={1000} />
          </Field>
        </>
      ) : (
        <>
          <LiteralField
            label={t("The list")}
            hint={t("Steps after “For each” run once for every item and can use “This item”.")}
            value={c.items}
            error={err("items")}
            onChange={(items) => set({ items }, "items")}
          />
          <Field label={t("At the same time")} hint={t("How many items to work on at once, up to 20.")}>
            <Num
              value={(c.concurrency as number) ?? 1}
              onChange={(n) => set({ concurrency: n && n > 1 ? n : undefined })}
              most={20}
            />
          </Field>
          <Field label={t("If one item fails")}>
            <Select
              value={(c.on_item_error as string) ?? "stop"}
              onChange={(v) => set({ on_item_error: v === "stop" ? undefined : v })}
              options={[
                { value: "stop", label: t("Stop everything") },
                { value: "continue", label: t("Go on with the others") },
              ]}
            />
          </Field>
        </>
      )}
    </>
  );
}
export function Num({
  value,
  onChange,
  most,
}: {
  value: number | undefined;
  onChange: (n: number | undefined) => void;
  most: number;
}) {
  return (
    <Input
      inputMode="numeric"
      className="w-24!"
      value={value ?? ""}
      onChange={(e) => {
        const n = Number(e.target.value.replace(/\D/g, ""));
        onChange(n ? Math.min(n, most) : undefined);
      }}
    />
  );
}

function WaitSetup({ config: c, set, err, names }: Small & { names: Names }) {
  const mode = c.event ? "event" : c.until !== undefined ? "until" : "for";
  const event = (c.event as { topic?: string; event?: string; where?: unknown[] }) ?? {};
  return (
    <>
      <Choices
        label={t("What to wait for")}
        value={mode}
        onChange={(v) =>
          set({
            for: v === "for" ? "1d" : undefined,
            until: v === "until" ? "" : undefined,
            event: v === "event" ? { topic: "outreach", event: "replied" } : undefined,
            timeout: undefined,
          })
        }
        options={[
          { value: "for", label: t("Some time") },
          { value: "until", label: t("A date and time") },
          { value: "event", label: t("Something to happen") },
        ]}
      />
      {mode === "for" && (
        <Span label={t("How long")} value={c.for as string} onChange={(v) => set({ for: v }, "for")} />
      )}
      {mode === "until" && (
        <ValueField
          label={t("Until")}
          placeholder="2026-03-01T09:00"
          value={c.until}
          error={err("until")}
          onChange={(until) => set({ until }, "until")}
        />
      )}
      {mode === "event" && (
        <>
          <EventPick
            names={names}
            topic={event.topic ?? ""}
            event={event.event}
            onChange={(x) => set({ event: { ...event, ...x } }, "event")}
          />
          <Span
            optional
            label={t("Stop waiting after")}
            hint={t("The step then has a way on for “Nothing came”.")}
            value={c.timeout as string | undefined}
            onChange={(timeout) => set({ timeout }, "timeout")}
          />
        </>
      )}
    </>
  );
}
const OTHER = "other";
/** What happened, in words. The rest of Chausar's events can be named under "Something else". */
export function EventPick({
  names,
  topic,
  event,
  onChange,
}: {
  names: Names;
  topic: string;
  event?: string;
  onChange: (x: { topic: string; event?: string }) => void;
}) {
  const known = names.palette?.events ?? [];
  const listed = known.some((e) => e.topic === topic && e.event === event);
  const [own, setOwn] = useState(Boolean(topic) && !listed);
  const other = own || (Boolean(topic) && !listed && known.length > 0);
  const said = (s: string) => s.charAt(0).toUpperCase() + s.slice(1).replaceAll("_", " ");
  const topics = [...new Set([topic, ...(names.palette?.topics ?? [])].filter(Boolean))].sort();
  return (
    <>
      <Field label={t("What happens")}>
        <Select
          value={other ? OTHER : topic ? `${topic}/${event ?? ""}` : ""}
          placeholder={t("Choose what happens")}
          onChange={(v) => {
            setOwn(v === OTHER);
            if (v === OTHER) return onChange({ topic: topic || (topics[0] ?? "objects") });
            const [a = "", b] = v.split("/");
            onChange({ topic: a, event: b });
          }}
          options={[
            ...known.map((e) => ({ value: `${e.topic}/${e.event}`, label: e.title })),
            { value: OTHER, label: t("Something else") },
          ]}
        />
      </Field>
      {other && (
        <div className="flex gap-2">
          <Field label={t("Where")} className="flex-1">
            <Select
              value={topic}
              onChange={(v) => onChange({ topic: v, event })}
              options={topics.map((x) => ({ value: x, label: said(x) }))}
            />
          </Field>
          <Field label={t("What")} optional className="flex-1">
            <Input
              placeholder={t("Anything")}
              value={event ?? ""}
              onChange={(e) => onChange({ topic, event: e.target.value.trim() || undefined })}
            />
          </Field>
        </div>
      )}
    </>
  );
}

const isNamed = (v: unknown): v is Record<string, unknown> =>
  Boolean(v) && typeof v === "object" && !Array.isArray(v);
function TransformSetup({
  config: c,
  set,
  error,
}: {
  config: Config;
  set: SetupProps["set"];
  error?: string;
}) {
  const named = isNamed(c.value);
  return (
    <>
      <Segmented
        label={t("What to make")}
        className="self-start"
        value={named ? "named" : "one"}
        onChange={(v) => set({ value: v === "named" ? {} : "" })}
        options={[
          { value: "named", label: t("Named values") },
          { value: "one", label: t("One value") },
        ]}
      />
      {named ? (
        <Part title={t("Values")} hint={t("Later steps can use each of these by name.")}>
          <Named value={c.value as Record<string, unknown>} onChange={(value) => set({ value }, "value")} />
          {error && <p className="text-sm text-fail">{error}</p>}
        </Part>
      ) : (
        <LiteralField
          long
          label={t("Value")}
          value={c.value}
          error={error}
          onChange={(value) => set({ value }, "value")}
        />
      )}
    </>
  );
}
const Result = ({ value, onChange }: { value: unknown; onChange: (v: unknown) => void }) =>
  value === undefined || value === null || isNamed(value) ? (
    <Named
      value={(value as Record<string, unknown>) ?? {}}
      onChange={(v) => onChange(Object.keys(v).length ? v : undefined)}
    />
  ) : (
    <LiteralField
      long
      label={t("Value")}
      value={value}
      onChange={(v) => onChange(v === "" ? undefined : v)}
    />
  );

function OtherWorkflow({ step, workflow, names, set, problems }: SetupProps) {
  const c = step.config as Config;
  const id = (c.workflow_id as string) || "";
  const other = useOp("workflows.get", { id }, { enabled: Boolean(id) });
  const input = (c.input as Record<string, unknown>) ?? {};
  const fields = other.data?.definition.inputs ?? [];
  return (
    <>
      <Field label={t("Workflow")} error={wrong(problems, "workflow_id")}>
        <Select
          value={id}
          onChange={(workflow_id) => set({ workflow_id, input: {} })}
          options={names.flows
            .filter((w) => w.id !== workflow && w.state !== "archived")
            .map((w) => ({
              value: w.id,
              label: w.title,
              hint: w.state === "live" ? undefined : t("Not live yet"),
            }))}
        />
      </Field>
      {fields.map((f) => (
        <ValueField
          key={f.id}
          label={f.label || f.id}
          optional={!f.required}
          value={input[f.id]}
          error={wrong(problems, `input.${f.id}`)}
          onChange={(v) => {
            const next = { ...input, [f.id]: v };
            if (!v) delete next[f.id];
            set({ input: next }, `input.${f.id}`);
          }}
        />
      ))}
      {id && other.data && !fields.length && (
        <p className="text-sm text-mute">{t("It does not ask for anything.")}</p>
      )}
    </>
  );
}

function HttpSetup({ config: c, set, err }: Small) {
  const secrets = useOp("workflows.web_secrets", {});
  const method = (c.method as string) ?? "GET";
  const named = (k: string) => (c[k] as Record<string, unknown>) ?? {};
  const some = (v: Record<string, unknown>) => (Object.keys(v).length ? v : undefined);
  const secret = Object.entries(named("secrets"))[0];
  return (
    <>
      <div className="flex items-start gap-2">
        <Field label={t("How")} className="w-28 shrink-0">
          <Select
            value={method}
            onChange={(m) => set({ method: m, body: m === "GET" ? undefined : c.body })}
            options={["GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => ({ value: m, label: m }))}
          />
        </Field>
        <ValueField
          className="flex-1"
          label={t("Web address")}
          placeholder="https://"
          value={c.url}
          error={err("url")}
          onChange={(url) => set({ url }, "url")}
        />
      </div>
      <Part title={t("Added to the address")}>
        <Named value={named("query")} onChange={(v) => set({ query: some(v) }, "query")} />
      </Part>
      <Part title={t("Headers")}>
        <Named
          value={named("headers")}
          onChange={(v) => set({ headers: some(v) }, "headers")}
          add={t("Add a header")}
        />
      </Part>
      {(secrets.data?.length ?? 0) > 0 && (
        <Field
          label={t("Sign in with")}
          optional
          hint={t("The saved secret goes in the Authorization header. It is never part of the workflow.")}
        >
          <Select
            value={(secret?.[1] as string) ?? "none"}
            onChange={(v) => set({ secrets: v === "none" ? undefined : { Authorization: v } })}
            options={[
              { value: "none", label: t("Nothing") },
              ...(secrets.data ?? []).map((s) => ({ value: s.name, label: s.name, hint: s.host })),
            ]}
          />
        </Field>
      )}
      {method !== "GET" && (
        <Part title={t("What to send")}>
          {c.body != null && !isNamed(c.body) ? (
            <LiteralField
              bare
              long
              label={t("What to send")}
              value={c.body}
              error={err("body")}
              onChange={(body) => set({ body }, "body")}
            />
          ) : (
            <Named value={named("body")} onChange={(v) => set({ body: some(v) }, "body")} />
          )}
        </Part>
      )}
    </>
  );
}
