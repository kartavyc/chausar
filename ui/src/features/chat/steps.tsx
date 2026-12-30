/** What an agent did, as one line a person can read, with every step on demand. */
import { ChevronRight, CircleDot } from "lucide-react";
import { useId, useState } from "react";
import { type Message, type Part, type ToolPart, useOp, useOperations } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { go } from "@/shell/router";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { Button, Code, prefs, useStore, Markdown, StateIcon, type Tone, cx, duration } from "@/kit";
import { ProviderHelpers } from "./provider-help";
import { type ProviderReply, isProviderHelper } from "./provider-help-source";
import { commandStep, helperStep, privateStep, recentTools, toolName } from "./tool-names";
import { readOutput } from "./outside";
import {
  askedToConnect,
  activityWindow,
  requestedSite,
  settledRunDuration,
  siteRequest,
} from "./tool-progress";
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
export function told(s: Pick<ToolPart, "title" | "summary" | "input"> & { name?: string }): string {
  if (commandStep(s.name)) return t("Run a command");
  if (helperStep(s.name)) return t("Ask another agent");
  if (s.name && !toolName(s.name)) return t("Use a tool");
  if (siteRequest(s.name)) {
    // An operation summary can echo a full URL. The approval itself reviews the exact address.
    const site = requestedSite(s);
    const action =
      s.name === "browser.open" || s.name === "browser.navigate"
        ? t("Open a web page")
        : t("Read a web page");
    return site ? t("{action} on {site}", { action, site }) : action;
  }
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

// Keep the original part objects so each row can open its durable position.
export function groupSteps(steps: Step[]) {
  const groups: (Step[] | { helpers: ToolPart[] })[] = [];
  for (const step of steps) {
    const last = groups.at(-1);
    if (step.type === "tool" && isProviderHelper(step)) {
      if (last && !Array.isArray(last)) last.helpers.push(step);
      else groups.push({ helpers: [step] });
    } else if (Array.isArray(last)) last.push(step);
    else groups.push([step]);
  }
  return groups;
}

function SavedRoutine({ output }: { output: unknown }) {
  const mayRead = useMay("routines.get");
  const value = readOutput(output).pieces[0]?.value;
  const id =
    value && typeof value === "object" && "id" in value
      ? value.id
      : typeof value === "string"
        ? /^\s*\{\s*"id"\s*:\s*"(rtn_[a-f0-9]{32})"/.exec(value)?.[1]
        : null;
  if (!mayRead || typeof id !== "string" || !/^rtn_[a-f0-9]{32}$/.test(id)) return null;
  return (
    <Button className="mb-2" size="sm" onClick={() => openPanel("routine", id)}>
      {t("Review routine")}
    </Button>
  );
}

function eventReview(output: unknown) {
  const value = readOutput(output).pieces[0]?.value;
  // A long reply can be cut off. Only read its fixed opening fields,
  // never IDs or revisions in the instructions or event values.
  if (typeof value === "string") {
    const match =
      /^\s*\{\s*"id"\s*:\s*"(wfl_[a-f0-9]{32})"\s*,\s*"draft"\s*:\s*\{\s*"id"\s*:\s*"\1"\s*,\s*"revision"\s*:\s*(\d+)\s*,/.exec(
        value,
      );
    return match ? "&event=" + match[1] + "&proposal=" + match[2] : "";
  }
  if (!value || typeof value !== "object" || !("id" in value) || !("draft" in value)) return "";
  const { id, draft } = value;
  if (typeof id !== "string" || !/^wfl_[a-zA-Z0-9_-]+$/.test(id)) return "";
  return draft && typeof draft === "object" && "revision" in draft && Number.isSafeInteger(draft.revision)
    ? "&event=" + id + "&proposal=" + draft.revision
    : "";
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
  return groupSteps(steps).map((group, i) =>
    Array.isArray(group) ? (
      <div key={i}>
        {separateTools ? (
          group.some((step) => step.type === "thinking") && (
            <StepList steps={group.filter((step) => step.type === "thinking")} expanded={expanded} />
          )
        ) : (
          <StepList steps={group} expanded={expanded} />
        )}
        {group.map(
          (step, n) =>
            step.type === "tool" &&
            step.state === "done" &&
            step.name === "routines.save" && <SavedRoutine key={n} output={step.output} />,
        )}
        {group
          .filter((s) => s.type === "tool" && s.state === "done" && s.name === "routines.webhook_draft")
          .map((s, n) => {
            if (s.type !== "tool") return null;
            const suffix = eventReview(s.output);
            return (
              <Button key={n} className="mb-2" size="sm" onClick={() => go("/routines?show=apps" + suffix)}>
                {suffix ? t("Review event routine") : t("Open event routines")}
              </Button>
            );
          })}
      </div>
    ) : (
      <ProviderHelpers steps={group.helpers} source={source} key={i} />
    ),
  );
}

export function ToolActivity({
  message,
  tools,
  live = message.state === "writing",
  earlierReply,
  expanded,
}: {
  message: Message;
  tools: ToolPart[];
  live?: boolean;
  earlierReply?: boolean;
  expanded: boolean;
}) {
  const mayReadRun = useMay("runs.get");
  const run = useOp(
    "runs.get",
    { id: message.run_id ?? "" },
    {
      enabled: !!message.run_id && !earlierReply && message.state !== "writing" && mayReadRun,
    },
  );
  const elapsed =
    !earlierReply && !run.error && mayReadRun ? settledRunDuration(message, run.data) : undefined;
  return (
    <>
      <StepList
        steps={tools}
        expanded={expanded}
        activity={{ live, elapsed, hasRun: !!message.run_id, requested: askedToConnect(message, tools) }}
      />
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
  activity?: { live: boolean; elapsed?: number; hasRun: boolean; requested: boolean };
}) {
  const live = activity?.live ?? false;
  // A manual toggle lasts through updates to this activity, until it settles
  // or the reader changes the default in another window.
  const mode = live ? "live" : expanded ? "expanded" : "collapsed";
  const [override, setOverride] = useState<{ mode: typeof mode; open: boolean }>();
  if (override && override.mode !== mode) setOverride(undefined);
  const open = override?.mode === mode ? override.open : live || expanded;
  const details = useId();
  const tools = steps.filter((s) => s.type === "tool");
  const [all, setAll] = useState(false);
  const [issuesOnly, setIssuesOnly] = useState(false);
  const problems = tools.filter((s) => s.state === "failed" || s.state === "interrupted");
  const failed = problems.filter((s) => s.state === "failed").length;
  const interrupted = problems.length - failed;
  const filterable = !!activity && problems.length > 0 && problems.length < tools.length && tools.length > 6;
  const filtered = filterable && issuesOnly;
  const { earlier, shown } = activityWindow(tools, live);
  const rows = filtered ? problems : live && !all ? shown : steps;
  const waiting = tools.findLast((s) => s.state === "waiting");
  const sites = new Set(tools.map(requestedSite).filter(Boolean));
  const title = activity?.requested
    ? t("The agent asked you to connect an account.")
    : waiting && !live
      ? t("Decision requested for {what}", { what: within(waiting) })
      : live && tools.some((s) => s.state === "running" || s.state === "waiting")
        ? summary(tools)
        : summary(live ? shown : steps);
  const named = useStore(prefs, (p) => p.showToolNames === true);
  const hint = named ? recentTools(tools) : null;
  const elapsed = activity?.elapsed;
  return (
    <div className="my-1.5">
      <button
        type="button"
        aria-controls={details}
        aria-expanded={open}
        onClick={() => setOverride({ mode, open: !open })}
        className="-ml-1.5 flex max-w-full items-center gap-2 rounded-md px-1.5 py-1 text-left text-sm text-fg2 hover:bg-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent motion-safe:transition-colors"
      >
        <ChevronRight
          size={15}
          aria-hidden
          className={cx("shrink-0 text-mute motion-safe:transition-transform", open && "rotate-90")}
        />
        {waiting && live ? (
          <StateIcon tone="needs" />
        ) : failed > 0 && !activity?.requested ? (
          <StateIcon tone="trouble" />
        ) : null}
        <span className="min-w-0">
          <span className="flex flex-wrap items-baseline gap-x-2">
            <bdi className={cx("min-w-0", waiting || activity?.requested ? "wrap-anywhere" : "truncate")}>
              {title}
            </bdi>
            {/* A lone transcript step without a run already names the whole action. */}
            {activity && (!activity.requested || open) && (live || activity.hasRun || tools.length > 1) && (
              <span className="text-xs text-mute">
                {live && !waiting && `${t("Working")} · `}
                {tn(tools.length, "1 tool call", "{n} tool calls")}
                {sites.size > 1 && ` · ${t("{n} sites requested", { n: sites.size })}`}
                {elapsed !== undefined &&
                  ` · ${elapsed < 1000 ? t("{n} ms", { n: elapsed }) : duration(elapsed)}`}
              </span>
            )}
            {failed > 0 && !activity?.requested && (
              <span className="text-xs text-fail">{tn(failed, "1 did not work", "{n} did not work")}</span>
            )}
            {interrupted > 0 && (
              <span className="text-xs text-fg2">{tn(interrupted, "1 cut short", "{n} cut short")}</span>
            )}
          </span>
          {hint && !open && (
            <code dir="ltr" title={hint.name} className="block truncate text-xs text-fg2">
              {hint.name}
              {hint.others > 0 && " +" + hint.others}
            </code>
          )}
        </span>
      </button>
      <div id={details} hidden={!open}>
        {open && (
          <div className="anim-rise mt-1 mb-2 ml-1.5 border-l border-line pl-3.5 text-sm">
            {(earlier > 0 || filterable) && (
              <div className="mb-1 flex flex-wrap gap-x-3 text-xs text-fg2">
                {earlier > 0 && !filtered && (
                  <button
                    type="button"
                    className="rounded-sm py-1 underline decoration-line-strong underline-offset-2 hover:text-fg hover:decoration-current focus-visible:outline-2 focus-visible:outline-accent"
                    aria-expanded={all}
                    aria-controls={details + "-list"}
                    onClick={() => setAll(!all)}
                  >
                    {all ? t("Show recent steps") : tn(earlier, "1 earlier step", "{n} earlier steps")}
                  </button>
                )}
                {filterable && (
                  <button
                    type="button"
                    className="rounded-sm py-1 underline decoration-line-strong underline-offset-2 hover:text-fg hover:decoration-current focus-visible:outline-2 focus-visible:outline-accent"
                    aria-pressed={filtered}
                    aria-controls={details + "-list"}
                    onClick={() => {
                      setIssuesOnly(!filtered);
                      if (filtered) setAll(true);
                    }}
                  >
                    {filtered ? t("Show all steps") : t("Show failed and interrupted steps")}
                  </button>
                )}
              </div>
            )}
            <ol
              id={details + "-list"}
              start={!all && !filtered ? earlier + 1 : 1}
              role={activity ? "list" : undefined}
              aria-label={activity ? t("Tool activity") : undefined}
            >
              {rows.map((s, i) =>
                s.type === "thinking" ? (
                  <li key={i} className="py-1 text-sm text-fg2">
                    <Markdown text={s.text} />
                  </li>
                ) : activity ? (
                  <ActivityStep
                    key={s.call || i}
                    step={s}
                    named={named}
                    live={live}
                    requested={activity.requested}
                  />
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
function ActivityStep({
  step,
  named,
  live,
  requested,
}: {
  step: ToolPart;
  named: boolean;
  live: boolean;
  requested: boolean;
}) {
  const priorWait = step.state === "waiting" && !live;
  return (
    <li className="flex items-start gap-2 py-0.5">
      <StateIcon
        tone={priorWait || requested ? "quiet" : toneOf[step.state]}
        icon={step.state === "running" ? CircleDot : undefined}
        size={14}
        className="mt-1"
      />
      <StepWords step={step} name={named ? toolName(step.name) : undefined} />
      <span
        className={cx(
          "max-w-[40%] text-right text-xs wrap-anywhere",
          step.state === "failed" && !requested ? "text-fail" : "text-fg2",
          step.state === "done" && "sr-only",
        )}
      >
        {requested
          ? t("The requested account was unavailable.")
          : priorWait
            ? t("Decision requested")
            : t(activityState[step.state])}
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
      <span className="block wrap-anywhere" dir="auto">
        {told(step)}
      </span>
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
