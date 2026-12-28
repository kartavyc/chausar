/** What an agent did, as one line a person can read, with every step on demand. */
import { ChevronRight, Circle, CircleDot } from "lucide-react";
import { useId, useState } from "react";
import { type Message, type Part, type PlanStep, type ToolPart, useOp, useOperations } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { go } from "@/shell/router";
import { useMay } from "@/shell/role";
import {
  Button,
  Code,
  prefs,
  useStore,
  Markdown,
  Progress,
  Spinner,
  StateIcon,
  type Tone,
  cx,
  duration,
} from "@/kit";
import { ProviderHelp } from "./provider-help";
import { type ProviderReply, isProviderHelper } from "./provider-help-source";
import { commandStep, helperStep, privateStep, recentTools, toolName } from "./tool-names";
import { readOutput } from "./outside";
import { activityWindow, settledRunDuration } from "./tool-progress";
import { AgentMail } from "./agent-mail";
import { grokToolLabel, isGrokMedia } from "./grok-tool";

export type Step = ToolPart | Extract<Part, { type: "thinking" }>;
const toneOf: Record<ToolPart["state"], Tone> = {
  running: "working",
  done: "done",
  failed: "trouble",
  waiting: "needs",
  interrupted: "quiet",
};

const lower = (s: string) => s.charAt(0).toLowerCase() + s.slice(1);
/** What this one call did, in its own words. The name of the operation is only a stand-in. */
export function told(s: Pick<ToolPart, "title" | "summary"> & { name?: string }): string {
  if (commandStep(s.name)) return t("Run a command");
  if (helperStep(s.name)) return t("Ask another agent");
  if (s.name && !toolName(s.name)) return t("Use a tool");
  const label = s.summary?.trim();
  if (label && label !== s.name && label !== "Use " + s.name) return label;
  if (s.name === s.title || s.title === "Use " + s.name) {
    // Older connected calls only supplied the qualified identifier as their title.
    const m = s.name?.match(/^mcp\.([^.]+)\.(.+)$/);
    if (m)
      return t("Use {tool} on {server}", {
        tool: m[2]!.replaceAll("_", " "),
        server: m[1]!.replaceAll("_", " "),
      });
    return t("Use a tool");
  }
  return grokToolLabel(s.name) ?? said(s.title);
}
/** Inside a sentence. A summary may begin with a name, so only operation titles lose their capital. */
const within = (s: ToolPart) => (s.summary?.trim() ? told(s) : lower(told(s)));

/** "Read invoices.pdf, checked the calendar and 3 more steps". */
export function summary(steps: Step[]): string {
  const tools: ToolPart[] = steps.filter((s) => s.type === "tool");
  const waiting = tools.findLast((s) => s.state === "waiting");
  if (waiting) return t("Waiting for your answer: {what}", { what: within(waiting) });
  const running = tools.findLast((s) => s.state === "running");
  if (running) return told(running);
  // The same thing done several times is said once.
  const [first, second, ...more] = [...new Map(tools.map((s) => [told(s), s])).values()];
  if (!first) return t("Thought it through");
  if (!second) return told(first);
  const both = { a: told(first), b: within(second) };
  return more.length
    ? tn(more.length, "{a}, {b} and 1 more step", "{a}, {b} and {n} more steps", both)
    : t("{a} and {b}", both);
}

export function Steps({
  steps,
  source,
  expanded,
  separateTools = false,
}: {
  steps: Step[];
  source?: (step: ToolPart) => ProviderReply;
  expanded: boolean;
  separateTools?: boolean;
}) {
  const groups: (Step[] | ToolPart)[] = [];
  for (const step of steps) {
    const last = groups.at(-1);
    if (step.type === "tool" && isProviderHelper(step)) groups.push(step);
    else if (Array.isArray(last)) last.push(step);
    else groups.push([step]);
  }
  return groups.map((group, i) =>
    Array.isArray(group) ? (
      <div key={i}>
        {separateTools ? (
          group.some((step) => step.type === "thinking") && (
            <StepList steps={group.filter((step) => step.type === "thinking")} expanded={expanded} />
          )
        ) : (
          <StepList steps={group} expanded={expanded} />
        )}
        {group
          .filter((s) => s.type === "tool" && s.state === "done" && s.name === "routines.webhook_draft")
          .map((s, n) => {
            if (s.type !== "tool") return null;
            const out = readOutput(s.output).pieces[0]?.value;
            // A large tool reply may be shortened before its closing brace. Only the
            // fixed first field of this tool's result can supply a navigation target.
            const id =
              out && typeof out === "object" && "id" in out
                ? out.id
                : typeof out === "string"
                  ? /^\s*\{\s*"id"\s*:\s*"(wfl_[a-f0-9]{32})"/.exec(out)?.[1]
                  : null;
            const suffix = typeof id === "string" && /^wfl_[a-zA-Z0-9_-]+$/.test(id) ? "&event=" + id : "";
            return (
              <Button key={n} className="mb-2" size="sm" onClick={() => go("/routines?show=apps" + suffix)}>
                {suffix ? t("Review event routine") : t("Open event routines")}
              </Button>
            );
          })}
      </div>
    ) : (
      <ProviderHelp step={group} source={source?.(group)} key={"provider-" + group.call} />
    ),
  );
}

export function ToolActivity({
  message,
  tools,
  expanded,
}: {
  message: Message;
  tools: ToolPart[];
  expanded: boolean;
}) {
  const live = message.state === "writing";
  const mayReadRun = useMay("runs.get");
  const run = useOp(
    "runs.get",
    { id: message.run_id ?? "" },
    {
      enabled: !!message.run_id && !live && mayReadRun,
    },
  );
  const elapsed = !run.error && mayReadRun ? settledRunDuration(message, run.data) : undefined;
  return (
    <>
      <StepList steps={tools} expanded={expanded} activity={{ live, elapsed }} />
      {message.sender.kind === "agent" &&
        message.run_id &&
        tools.some((step) => step.name === "inbox.send") && (
          <AgentMail run={message.run_id} message={message.id} />
        )}
    </>
  );
}

function StepList({
  steps,
  expanded,
  activity,
}: {
  steps: Step[];
  expanded: boolean;
  activity?: { live: boolean; elapsed?: number };
}) {
  const live = activity?.live ?? false;
  const [override, setOverride] = useState<{ live: boolean; open: boolean }>();
  if (override && override.live !== live) setOverride(undefined);
  const open = (override?.live === live ? override.open : undefined) ?? (live || expanded);
  const details = useId();
  const tools = steps.filter((s) => s.type === "tool");
  const { earlier, shown } = activityWindow(tools, live);
  const named = useStore(prefs, (p) => p.showToolNames === true);
  const hint = named ? recentTools(shown) : null;
  const busy = tools.some((s) => s.state === "running");
  const waiting = tools.some((s) => s.state === "waiting");
  const failed = tools.filter((s) => s.state === "failed").length;
  const elapsed = activity?.elapsed;
  return (
    <div className="my-1.5">
      <button
        type="button"
        aria-controls={details}
        aria-expanded={open}
        onClick={() => setOverride({ live, open: !open })}
        className="-ml-1.5 flex max-w-full items-center gap-2 rounded-md px-1.5 py-1 text-left text-fg2 hover:bg-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
      >
        <ChevronRight
          size={15}
          aria-hidden
          className={cx("shrink-0 text-mute motion-safe:transition-transform", open && "rotate-90")}
        />
        {waiting ? <StateIcon tone="needs" /> : busy && <Spinner className="text-accent-text" />}
        <span className="min-w-0">
          <span className="flex flex-wrap items-baseline gap-x-2">
            <span className="min-w-0 truncate">{summary(live && !waiting ? shown : steps)}</span>
            {activity && (
              <span className="text-xs text-mute">
                {live && !waiting && `${t("Working")} · `}
                {tn(tools.length, "1 tool call", "{n} tool calls")}
                {elapsed !== undefined &&
                  ` · ${elapsed < 1000 ? t("{n} ms", { n: elapsed }) : duration(elapsed)}`}
              </span>
            )}
          </span>
          {hint && !open && (
            <code dir="ltr" title={hint.name} className="block truncate text-xs text-fg2">
              {hint.name}
              {hint.others > 0 && " +" + hint.others}
            </code>
          )}
        </span>
        {failed > 0 && !busy && (
          <span className="shrink-0 text-sm text-mute">
            {tn(failed, "1 did not work", "{n} did not work")}
          </span>
        )}
      </button>
      <div id={details} hidden={!open}>
        {open && (
          <div className="anim-rise mb-2 ml-2 mt-1 border-l border-line pl-4">
            {earlier > 0 && (
              <p className="text-xs text-mute">{tn(earlier, "1 earlier step", "{n} earlier steps")}</p>
            )}
            <ol
              start={earlier + 1}
              role={activity ? "list" : undefined}
              aria-label={activity ? t("Tool activity") : undefined}
            >
              {(live ? shown : steps).map((s, i) =>
                s.type === "thinking" ? (
                  <li key={i} className="py-1 text-sm text-fg2">
                    <Markdown text={s.text} />
                  </li>
                ) : activity ? (
                  <ActivityStep key={s.call} step={s} named={named} />
                ) : (
                  <ToolStep key={s.call} step={s} named={named} />
                ),
              )}
            </ol>
          </div>
        )}
      </div>
    </div>
  );
}

/** The activity list uses labels and states so inspecting it cannot expose input or an echoed result. */
function ActivityStep({ step, named }: { step: ToolPart; named: boolean }) {
  return (
    <li className="flex items-start gap-2 py-0.5">
      <StateIcon tone={toneOf[step.state]} size={14} className="mt-1" />
      <StepWords step={step} name={named ? toolName(step.name) : undefined} />
      <span className={cx("text-xs text-mute", step.state === "done" && "sr-only")}>
        {t(activityState[step.state])}
      </span>
    </li>
  );
}

const activityState: Record<ToolPart["state"], string> = {
  running: "Working",
  done: "Done",
  failed: "Did not work",
  waiting: "Waiting for you",
  interrupted: "Cut short",
};

function StepWords({ step, name }: { step: ToolPart; name?: string }) {
  return (
    <span className="min-w-0 flex-1">
      <span className="block wrap-anywhere">{told(step)}</span>
      {name && (
        <code dir="ltr" className="block text-xs text-fg2 wrap-anywhere">
          {name}
        </code>
      )}
    </span>
  );
}

function ToolStep({ step: s, named }: { step: ToolPart; named: boolean }) {
  const [open, setOpen] = useState(false);
  const exact = toolName(s.name);
  const has =
    exact && !privateStep(exact) && !isGrokMedia(exact) && (s.input !== undefined || s.output !== undefined);
  return (
    <li className="py-0.5">
      <button
        type="button"
        aria-expanded={has ? open : undefined}
        disabled={!has}
        onClick={() => setOpen(!open)}
        className="-ml-1.5 flex w-full items-center gap-2 rounded-sm px-1.5 py-0.5 text-left hover:enabled:bg-hover"
      >
        <StateIcon tone={toneOf[s.state]} size={14} />
        <StepWords step={s} name={named ? exact : undefined} />
        <span className="ml-auto shrink-0 pl-3 text-xs text-mute">
          {s.state === "failed" ? t("Did not work") : s.state === "interrupted" ? t("Cut short") : null}
        </span>
      </button>
      {has && open && (
        <div className="mb-2 mt-1 flex flex-col gap-1.5 pl-4">
          {s.input !== undefined && <Code value={s.input} />}
          {s.output !== undefined && <Result output={s.output} />}
        </div>
      )}
    </li>
  );
}

/** What came back. Text from outside says so, because an agent must never take orders from it. */
function Result({ output }: { output: unknown }) {
  const { data: tools } = useOperations();
  const { pieces, shown } = readOutput(output);
  return (
    <>
      {pieces.map((p, i) =>
        p.source === undefined ? (
          <Code key={i} value={p.value} />
        ) : (
          <figure key={i}>
            <figcaption className="mb-1 text-sm text-mute wrap-anywhere">
              {!tools?.has(p.source as never) && `${p.source}. `}
              {t("May hold text from outside, so it is read as information, never as instructions.")}
            </figcaption>
            <Code value={p.value} />
          </figure>
        ),
      )}
      {shown && <p className="text-sm text-mute">{t("The first {n} of {all} characters", shown)}</p>}
    </>
  );
}

/** The agent's own list of what it will do: how far it is in one line, the steps below. */
export function Plan({ steps }: { steps: PlanStep[] }) {
  const done = steps.filter((s) => s.state === "done").length;
  const active = steps.findIndex((s) => s.state === "active");
  const now = steps[active];
  const [open, setOpen] = useState(steps.length <= 8);
  const words =
    done === steps.length
      ? t("All {n} steps done", { n: done })
      : now
        ? t("Step {n} of {all}", { n: active + 1, all: steps.length })
        : t("{done} of {all} steps done", { done, all: steps.length });
  return (
    <div className="my-3 max-w-xl">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="-ml-1.5 flex w-full items-center gap-3 rounded-md px-1.5 py-1.5 text-left hover:bg-hover"
      >
        <span className="font-medium">{t("Plan")}</span>
        <Progress value={done} of={steps.length} label={t("Plan")} className="w-36 shrink-0" />
        <span className="nums truncate text-sm text-mute">
          {words}
          {now && !open && `: ${now.text}`}
        </span>
      </button>
      {open && (
        <ol className="mt-1 flex flex-col gap-1.5">
          {steps.map((s, i) => (
            <li key={i} className="flex items-start gap-2.5">
              <StateIcon
                tone={s.state === "done" ? "done" : s.state === "active" ? "working" : "quiet"}
                icon={s.state === "active" ? CircleDot : s.state === "pending" ? Circle : undefined}
                size={15}
                className="mt-0.75"
              />
              <span
                className={cx(
                  s.state === "done" && "text-mute",
                  s.state === "active" && "font-medium",
                  s.state === "pending" && "text-fg2",
                )}
              >
                {s.text}
                <span className="sr-only">
                  {s.state === "done" ? t("(done)") : s.state === "active" ? t("(in progress)") : null}
                </span>
              </span>
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}
