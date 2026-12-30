/** What happened at one step of a run: what went in, what came out, what it cost, what to do now. */
import { type ReactNode, useState } from "react";
import type { WorkflowStepView, WorkflowWait } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { ApprovalById } from "@/features/approvals/by-id";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Code,
  ErrorNote,
  Facts,
  StateLabel,
  Status,
  Time,
  Waiting,
  cost,
  duration,
  full,
} from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { useOwner } from "@/shell/role";
import { RunSources } from "@/features/chat/sources";
import { lookupReference, OrderResult, orderReference } from "../workflow-media/run-orders";
import { MediaPrompt, QuoteResult, isMediaStep, mediaCall, recordedQuote } from "../workflow-media/result";
import { passName } from "./current-retry";
import { Fold } from "./fold";
import { QuestionCard } from "./question";
import { type RunLook, asks, hasAgentResult, useRun } from "./overlay";
import { plain, stepState } from "./words";

export function StepResult({
  look,
  step: s,
  children,
}: {
  look: RunLook;
  step: WorkflowStepView;
  children?: ReactNode;
}) {
  const owner = useOwner();
  const workspace = useWorkspace();
  const check = hasAgentResult(look.run);
  const access = useRun(check ? look.run.id : undefined, s.iter || undefined);
  if (check && access.error) return <ErrorNote error={access.error} />;
  if (check && !access.data) return <Waiting rows={2} />;
  const state = stepState(s);
  const media = isMediaStep(look.run, s);
  const input = mediaCall(s)?.input;
  const live = look.run.mode === "live" && s.run_id === look.run.id && workspace.id === look.run.workspace_id;
  const order = live && owner && orderReference(s);
  const lookup = live && owner && lookupReference(s);
  const quote = live && recordedQuote(s);
  const approval = s.state === "waiting" && s.wait?.kind === "approval";
  const paused =
    s.state === "skipped" && look.run.definition.nodes?.some((n) => n.id === s.node_id && n.paused);
  const receipts = look.run.receipts.filter((r) => r.step === s.tag);
  const took = s.started_at && s.finished_at ? s.finished_at - s.started_at : null;
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Status tone={state.tone}>
          {order ? t("Order saved") : paused ? t("Skipped because this branch is paused") : state.text}
        </Status>
        <span className="nums text-sm text-mute">
          {[
            took !== null && took >= 1000 && duration(took),
            s.cost_micros ? cost(s.cost_micros) : null,
            s.pinned && t("from an earlier run"),
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
      </div>
      {s.iter && <p className="text-sm text-fg2">{passName(look.run, s.tag)}</p>}
      {s.error && <ErrorNote error={s.error} />}
      <WaitHelp look={look} step={s} />
      {quote && <QuoteResult step={s} credits={!!owner} />}
      {order && <OrderResult key={order.id} order={order} input={input} />}
      {lookup && <OrderResult key={lookup.id} order={lookup} />}
      {media && !order && !lookup && !quote && !approval && (
        <>
          {!s.error && <MediaPrompt input={input} />}
          {live && s.state === "done" && !s.pinned && !s.preview && (
            <p>{t("The saved result is unavailable.")}</p>
          )}
        </>
      )}
      {s.preview && (
        <p className="rounded-md border border-line bg-inner px-3 py-2">
          <span className="block text-sm text-mute">{t("In a real run")}</span>
          {s.preview.summary}
        </p>
      )}
      {children}
      {media && (s.input != null || s.output != null) ? (
        <Fold key={s.id} title={approval ? t("Original step settings") : t("Technical details")}>
          <Data title={t("What went in")} value={s.input} step={s} side="input" exact />
          <Data
            title={
              s.preview
                ? t("The made-up result the trial went on with")
                : order
                  ? t("Original order response")
                  : t("What came out")
            }
            value={s.output}
            step={s}
            side="output"
            exact
          />
        </Fold>
      ) : s.preview ? (
        <>
          <Data title={t("What it would get")} value={given(s)} step={s} side="input" />
          <Fold title={t("The made-up result the trial went on with")}>
            <Data value={s.output} step={s} side="output" />
          </Fold>
        </>
      ) : (
        <>
          <Data title={t("What came out")} value={s.output} step={s} side="output" />
          <RunSources output={s.output} />
          <Data title={t("What went in")} value={given(s)} step={s} side="input" />
        </>
      )}
      {receipts.length > 0 && (
        <section>
          <h3 className="mb-1 text-sm text-mute">{t("Done outside Chausar")}</h3>
          <ul className="divide-y divide-line rounded-md border border-line">
            {receipts.map((r) => (
              <li key={r.id}>
                <button
                  type="button"
                  onClick={() => openPanel("receipt", r.id)}
                  className="flex w-full items-center gap-3 rounded-md px-3 py-2 text-left hover:bg-hover"
                >
                  <span className="min-w-0 flex-1 truncate">{r.summary}</span>
                  <StateLabel state={r.state} />
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <Facts
        className="text-sm"
        rows={[
          [t("Started"), s.started_at && full(s.started_at)],
          [t("Finished"), s.finished_at && full(s.finished_at)],
          [t("Tries"), s.attempt > 1 && s.attempt],
        ]}
      />
    </div>
  );
}

/** A tool's own settings matter here, not the wrapping that says which tool it is. */
const given = (s: { input?: unknown }) => {
  const i = s.input as { tool?: unknown; input?: unknown } | null | undefined;
  return i && typeof i === "object" && "tool" in i && "input" in i ? i.input : s.input;
};

/** A value, and all of it when the engine shortened it. */
function Data({
  title,
  value,
  step,
  side,
  exact,
}: {
  title?: string;
  value: unknown;
  step: WorkflowStepView;
  side: "input" | "output";
  exact?: boolean;
}) {
  const [all, setAll] = useState(false);
  const whole = useOp("workflows.step_get", { id: step.id }, { enabled: all });
  if (value === null || value === undefined) return null;
  const expanded = all && whole.data?.id === step.id ? whole.data : undefined;
  const shown = expanded ? (side === "input" && !exact ? given(expanded) : expanded[side]) : value;
  return (
    <section>
      {title && <h3 className="mb-1 text-sm text-mute">{title}</h3>}
      {exact ? <Code value={shown} /> : <Readable value={shown} />}
      {all && whole.error && <ErrorNote error={whole.error} onRetry={() => void whole.refetch()} />}
      {step.shortened && !expanded && !whole.error && (
        <Button
          kind="ghost"
          size="sm"
          className="-ml-2 mt-1"
          busy={all && whole.isFetching}
          onClick={() => setAll(true)}
        >
          {t("Show all of it")}
        </Button>
      )}
    </section>
  );
}
/** The parts steps themselves write, in the reader's own words. Others are shown as they are named. */
function named(k: string): string | undefined {
  return (
    {
      text: t("The answer"),
      prompt: t("What was asked"),
      material: t("Material to work from"),
      fields: t("Fields"),
      title: t("Title"),
      body: t("Body"),
      status: t("Status"),
    } as Record<string, string>
  )[k];
}
/** What a person wants from a record: filled-in parts, without ids and the engine's own marks. */
function facts(value: unknown): [string, string][] | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const out: [string, string][] = [];
  for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
    if (v === null || v === undefined || v === "" || /(^|_)(id|ids|key|sha256|hash|revision)$/.test(k))
      continue;
    const label = named(k) ?? k.replaceAll("_", " ").replace(/^./, (x) => x.toUpperCase());
    if (Array.isArray(v)) {
      if (v.length)
        out.push([
          label,
          v.every((x) => typeof x !== "object") && v.join(", ").length < 200
            ? v.join(", ")
            : tn(v.length, "1 item", "{n} items"),
        ]);
    } else if (typeof v === "object") {
      if (Object.keys(v).length) out.push([label, plain(v)]);
    } else if (k.endsWith("_at") && typeof v === "number" && v > 1e12) out.push([label, full(v)]);
    else if (typeof v === "string" && /^\d{4}-\d\d-\d\dT\d\d:\d\d/.test(v) && Date.parse(v))
      out.push([label, full(Date.parse(v))]);
    else if (k === "by" && v === "owner") out.push([label, t("You")]);
    else out.push([label, v === true ? t("Yes") : v === false ? t("No") : String(v)]);
  }
  return out.length && out.length <= 16 && out.every(([, v]) => v.length < 600) ? out : null;
}
/** Read as a list of facts where that says enough. Anything else, and always on request, exactly. */
export function Readable({ value }: { value: unknown }) {
  const [exact, setExact] = useState(false);
  if (typeof value === "string" && value.length < 2000)
    return (
      <p className="whitespace-pre-wrap rounded-md border border-line bg-inner px-3 py-2 wrap-anywhere">
        {value || t("Nothing")}
      </p>
    );
  const told = facts(value);
  if (!told || exact) return <Code value={value} />;
  return (
    <div className="rounded-md border border-line bg-inner px-3 py-2">
      <Facts rows={told} />
      <button
        type="button"
        onClick={() => setExact(true)}
        className="mt-2 text-sm text-mute underline-offset-2 hover:underline"
      >
        {t("Show exactly")}
      </button>
    </div>
  );
}

/** The agent a step waits for: what it needs, and the way to its work. */
function AgentAtWork({ id, wait }: { id: string; wait: WorkflowWait }) {
  const { asks, because, until } = wait;
  const run = useOp("runs.get", { id }, { topics: ["runs"] }).data;
  const ai = run?.waiting.some((w) => w.kind === "provider" && !w.until);
  return (
    <div className={asks ? "rounded-md border border-wait-ring/60 bg-surface p-3" : undefined}>
      <p className="text-fg2">{asks || t(said(because) || "An agent is working on it.")}</p>
      {until && <p className="text-sm text-mute">{t("Until {time}", { time: full(until) })}</p>}
      <div className="mt-3 flex flex-wrap gap-2">
        {asks && ai && <Button onClick={() => go("/settings/ai")}>{t("AI settings")}</Button>}
        {run && (
          <Button onClick={() => go(`/chat/${run.conversation_id}`)}>{t("See the conversation")}</Button>
        )}
      </div>
    </div>
  );
}

/** A way out for a step that waits. */
export function WaitHelp({ look, step: s }: { look: RunLook; step: WorkflowStepView }) {
  const w = s.wait;
  const questions = useOp(
    "workflows.questions",
    { run_id: look.run.id },
    {
      enabled: s.state === "waiting" && (w?.kind === "person" || w?.kind === "check"),
      topics: ["workflow_steps", "workflow_runs"],
    },
  );
  if (s.state !== "waiting" || !w) return null;
  const q = questions.data?.find((x) => x.id === s.id);
  if (questions.error && (w.kind === "person" || w.kind === "check"))
    return <ErrorNote error={questions.error} onRetry={() => void questions.refetch()} />;
  if (q) return <QuestionCard key={q.id} question={q} />;
  const [area, id = ""] = w.key.split(/:(.*)/s);
  if (w.kind === "agent") return <AgentAtWork id={id} wait={w} />;
  if (w.kind === "approval") return <ApprovalById key={id} id={id} all />;
  return (
    <div className={asks(s) ? "rounded-md border border-wait-ring/60 bg-surface p-3" : undefined}>
      <p className="text-fg2">{said(w.because)}</p>
      {w.until && w.kind !== "time" && (
        <p className="text-sm text-mute">{t("Until {time}", { time: full(w.until) })}</p>
      )}
      {w.kind === "time" && w.until && (
        <p className="text-sm text-mute">
          <Time at={w.until} clock /> · {full(w.until)}
        </p>
      )}
      {w.kind === "connection" && (
        <Button
          className="mt-3"
          onClick={() => (canOpen("connector") ? openPanel("connector", id) : go("/connections"))}
        >
          {t("Connect it")}
        </Button>
      )}
      {w.kind === "receipt" && area === "receipt" && (
        <Button className="mt-3" onClick={() => openPanel("receipt", id)}>
          {t("Check what happened")}
        </Button>
      )}
    </div>
  );
}
