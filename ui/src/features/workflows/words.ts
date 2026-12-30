/** What steps, runs and checks are called on screen. */
import {
  AppWindow,
  Bot,
  Braces,
  Brain,
  CalendarClock,
  Code,
  Database,
  Flag,
  GitBranch,
  Globe,
  Hourglass,
  Image,
  Link2,
  type LucideIcon,
  Mail,
  MessageCircleQuestionMark,
  Play,
  Repeat,
  Route,
  Webhook,
  Workflow,
  Wrench,
  Zap,
} from "lucide-react";
import type {
  CompareOp,
  NodeKind,
  WorkflowSchedule,
  WorkflowRunCause,
  WorkflowRunRow,
  WorkflowRunWait,
} from "@/contracts";
import { kindLabel } from "../workflow-media/fields";
import { mediaKind } from "../workflow-media/request";
import { t, tn } from "@/i18n";
import { said as translated } from "@/i18n/said";
import type { StateWords, Tone } from "@/kit";
import { money } from "@/kit/format";
import { isMoney } from "@/kit/view/spec";
import { type Config, type Step, find } from "./model";
import type { Def } from "./model";

export const icons: Record<NodeKind, LucideIcon> = {
  trigger: Play,
  agent: Bot,
  model: Brain,
  tool: Wrench,
  condition: GitBranch,
  switch: Route,
  each: Repeat,
  wait: Hourglass,
  human: MessageCircleQuestionMark,
  transform: Braces,
  workflow: Workflow,
  browser: Globe,
  computer: AppWindow,
  media: Image,
  http: Link2,
  code: Code,
  end: Flag,
};
const starts: Record<string, LucideIcon> = {
  manual: Play,
  schedule: CalendarClock,
  webhook: Webhook,
  object: Database,
  message: Mail,
  event: Zap,
};
export const iconOf = (n: Step): LucideIcon =>
  (n.kind === "trigger" && starts[String((n.config as Config).on)]) || icons[n.kind];

export const kindNames: Record<NodeKind, string> = {
  trigger: "Start",
  agent: "Ask an agent",
  model: "Think it through",
  tool: "Use a tool",
  condition: "Yes or no",
  switch: "Choose a path",
  each: "Repeat",
  wait: "Wait",
  human: "Ask a person",
  transform: "Prepare data",
  workflow: "Run a workflow",
  browser: "Use the browser",
  computer: "Use an app",
  media: "Make media",
  http: "Call a web address",
  code: "Run code",
  end: "Finish",
};
export const nameOf = (n: Step | undefined) => (n ? n.title?.trim() || t(kindNames[n.kind]) : t("A step"));

export const workflowWords: StateWords = {
  draft: ["quiet", "Draft"],
  live: ["done", "Live"],
  paused: ["quiet", "Paused"],
  archived: ["quiet", "Put away"],
};
export const runWords: StateWords = {
  queued: ["quiet", "In line"],
  running: ["working", "Running"],
  waiting: ["quiet", "Waiting", Hourglass],
  needs_you: ["needs", "Needs you"],
  done: ["done", "Done"],
  failed: ["trouble", "Did not work"],
  cancelled: ["quiet", "Stopped"],
};

/** Waits that only a person can end. The rest end by themselves. */
const forYou = new Set<string>(["person", "approval", "connection", "receipt", "check"]);
/** Someone else is busy with it, so to the person it is simply running. */
const atWork = new Set<string>(["agent", "workflow", "loop"]);
type Held = { kind: string; asks?: string | null; because?: string; until?: number | null };
/** An agent at work can also need the person, for a sign-in or an answer. */
export const needsYou = (w: Held) => forYou.has(w.kind) || Boolean(w.asks);
/** What is in the way, in a sentence. */
export const inTheWay = (w: Held | undefined) => w?.asks || w?.because;
export const runState = (r: { state: string; waits?: WorkflowRunWait[] }) =>
  r.state !== "waiting" || !r.waits?.length
    ? r.state
    : r.waits.some(needsYou)
      ? "needs_you"
      : r.waits.some((w) => atWork.has(w.kind) && !w.until)
        ? "running"
        : r.state;

/** How a step stands in a run, in a word or two. */
export function stepState(s: { state: string; wait?: Held | null }): {
  tone: Tone;
  text: string;
} {
  switch (s.state) {
    case "ready":
      return { tone: "working", text: t("Next") };
    case "running":
      return { tone: "working", text: t("Working") };
    case "waiting": {
      const kind = s.wait?.kind ?? "";
      const words: Record<string, string> = {
        person: "Waiting for your answer",
        approval: "Waiting for your approval",
        connection: "Waiting for a connection",
        receipt: "Please check this",
        check: "Please check this",
        time: "Waiting for the time",
        event: "Waiting for something to happen",
        retry: "Trying again soon",
        agent: "An agent is on it",
        workflow: "Running",
        loop: "Going through the list",
      };
      const text = t(words[kind] ?? "Waiting");
      if (s.wait?.asks) return { tone: "needs", text: t("Its agent needs you") };
      if (kind === "agent" && s.wait?.until) return { tone: "quiet", text: t("Waiting") };
      if (needsYou({ kind })) return { tone: "needs", text };
      return { tone: atWork.has(kind) ? "working" : "quiet", text };
    }
    case "done":
      return { tone: "done", text: t("Done") };
    case "skipped":
      return { tone: "quiet", text: t("Not needed this time") };
    case "failed":
      return { tone: "trouble", text: t("Did not work") };
    default:
      return { tone: "quiet", text: t("On hold") };
  }
}

export function startPlace(host: WorkflowRunRow["started_on"]) {
  if (host === "this_server") return t("Started on this Chausar server");
  if (host === "another_server") return t("Started on another Chausar server");
  return t("Start location unknown");
}

export function causeWords(c: WorkflowRunCause, via?: WorkflowRunRow["via"]): string {
  if (via === "retry") return t("New attempt with published settings");
  if (via === "script_request" && c.source === "manual" && c.by === "owner")
    return t("Requested by a local script");
  if (via === "scheduled_script" && c.source === "schedule" && c.by === "system:routines")
    return t("Started by a scheduled script check");
  const by = c.by.split(":")[0];
  switch (c.source) {
    case "manual":
      if (by === "agent") return t("Started by an agent");
      if (by === "workflow") return t("From another workflow");
      if (c.by === "owner") return t("Requested by the owner");
      if (by === "person") return t("Requested by {who}", { who: t("another person") });
      return by === "system" ? t("Started by Chausar") : t("Requester not recorded");
    case "agent":
      return t("Started by an agent");
    case "schedule":
      return t("Scheduled");
    case "webhook":
      if (via === "agent_webhook") return t("An agent sent an event through the webhook");
      if (via === "webhook") return t("A verified web request started this run");
      return t("From a web call");
    case "object":
      return t("A record changed");
    case "message":
      return t("A message came in");
    case "event":
      return t("Something happened");
    case "workflow":
      return t("From another workflow");
    case "routine":
      return t("Routine");
    case "test":
      return t("Test");
    default:
      return t("Start source unknown");
  }
}

export const compareWords: Record<CompareOp, string> = {
  eq: "is",
  ne: "is not",
  gt: "is more than",
  gte: "is at least",
  lt: "is less than",
  lte: "is at most",
  contains: "contains",
  not_contains: "does not contain",
  in: "is one of",
  empty: "is empty",
  not_empty: "is not empty",
  is_true: "is yes",
  is_false: "is no",
  within_days: "is within this many days",
};
/** Checks that need nothing to compare with. */
export const alone = (op: string) => ["empty", "not_empty", "is_true", "is_false"].includes(op);

// --- one line about a step -----------------------------------------------------------------------

const title = (id: string) => {
  const s = id.replaceAll(/[_-]+/g, " ").trim();
  return s.charAt(0).toUpperCase() + s.slice(1);
};
/** `nodes.get_invoices.output.total` as a person would say it: `Total`. */
export function valueName(expr: string, def?: Def): string {
  const path = (expr.split("|")[0] as string).trim();
  const parts = path.split(".");
  if (!/^[\w.]+$/.test(path)) return path;
  const last = parts.at(-1) as string;
  if (parts[0] === "nodes" && (parts.length <= 3 || /^\d+$/.test(last))) {
    const step = def && find(def, parts[1]);
    return step ? t("Result of {step}", { step: nameOf(step) }) : title(parts[1] ?? path);
  }
  if (path === "item") return t("This item");
  if (path === "trigger") return t("What started it");
  if (path === "index") return t("Number in the list");
  if (path === "today") return t("Today's date");
  return title(last);
}
/** A text with values in it, readable in one line. */
export const plain = (v: unknown, def?: Def): string =>
  typeof v === "string"
    ? v
        .replace(/\{\{\s*([\s\S]*?)\s*\}\}/g, (_, e: string) => valueName(e, def))
        .replace(/\s+/g, " ")
        .trim()
    : v === null || v === undefined
      ? ""
      : typeof v === "object"
        ? Array.isArray(v)
          ? tn(v.length, "1 item", "{n} items")
          : isMoney(v) && Object.keys(v).length === 2
            ? money(v, { exact: true }) + " " + v.currency
            : Object.keys(v).map(title).join(", ")
        : typeof v === "boolean"
          ? v
            ? t("yes")
            : t("no")
          : String(v);

const spans: Record<string, [string, string]> = {
  s: ["1 second", "{n} seconds"],
  m: ["1 minute", "{n} minutes"],
  h: ["1 hour", "{n} hours"],
  d: ["1 day", "{n} days"],
  w: ["1 week", "{n} weeks"],
};
export function spanWords(text: unknown): string {
  const m = /^\s*(\d+)\s*([smhdw])/.exec(String(text ?? "").toLowerCase());
  const w = m && spans[m[2] as string];
  return w ? tn(Number(m[1]), w[0], w[1]) : String(text ?? "");
}

const days = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
export const dayName = (n: number) => t(days[n % 7] as string);
/** The common schedules in words. Anything else shows as the engine says it, once saved. */
export function scheduleWords(s: WorkflowSchedule | undefined, readback?: string): string {
  if (!s) return t("No time set");
  if (s.every) return t("Every {time}", { time: spanWords(s.every).replace(/^1 /, "") });
  if (s.at) return t("Once, on {date}", { date: s.at.replace("T", " ") });
  if (s.crons?.length) {
    const engineWords = readback?.split(" · ");
    return s.crons.map((cron, i) => cronWords(cron) ?? engineWords?.[i] ?? t("On a schedule")).join(" · ");
  }
  return s.cron ? (cronWords(s.cron) ?? readback ?? t("On a schedule")) : t("No time set");
}

function cronWords(cron: string): string | undefined {
  const m = /^(\d+)\s+(\d+)\s+(\S+)\s+\*\s+(\S+)$/.exec(cron.trim());
  if (!m) return;
  const time = `${(m[2] as string).padStart(2, "0")}:${(m[1] as string).padStart(2, "0")}`;
  const [dom, dow] = [m[3] as string, m[4] as string];
  if (dom === "*" && dow === "*") return t("Every day at {time}", { time });
  if (dom === "*" && dow === "1-5") return t("Weekdays at {time}", { time });
  if (dom === "*" && /^[\d,]+$/.test(dow))
    return t("{days} at {time}", {
      days: dow
        .split(",")
        .map((d) => dayName(Number(d)))
        .join(", "),
      time,
    });
  if (/^\d+$/.test(dom) && dow === "*") return t("On day {day} of every month at {time}", { day: dom, time });
}

type Names = {
  event?: (topic: string, event?: string) => string | undefined;
  tool?: (name: string) => string | undefined;
  agent?: (id: string) => string | undefined;
  workflow?: (id: string) => string | undefined;
};
/** The tool, or what it is given when the step is already called after the tool. */
function toolLine(n: Step, names: Names, p: (v: unknown) => string): string {
  const c = n.config as Config;
  if (!c.tool) return t("Choose a tool");
  const what = names.tool?.(String(c.tool)) ?? title(String(c.tool).replace(".", " "));
  const display = String(c.tool).startsWith("content.") ? translated(what) : what;
  if (what !== nameOf(n) && display !== nameOf(n)) return display;
  const input = c.input as Record<string, unknown> | undefined;
  const kind = mediaKind(input?.kind);
  if (c.tool === "content.generate" && kind) return kindLabel(kind);
  const said = Object.values(input ?? {}).find((v) => typeof v === "string" && p(v));
  return said ? p(said) : t("Nothing filled in yet");
}
/** What this step does, in one line under its title. */
export function detail(n: Step, def: Def, names: Names = {}): string {
  if (n.paused) return t("Branch paused");
  const c = n.config as Config;
  const p = (v: unknown) => plain(v, def);
  switch (n.kind) {
    case "trigger":
      switch (c.on) {
        case "schedule":
          return scheduleWords(c.schedule as WorkflowSchedule);
        case "webhook":
          return t("When its web address is called");
        case "object": {
          const change = (c.change as string[] | undefined) ?? ["created"];
          return change.join() === "created"
            ? t("When a new {type} is added", {
                type: title(String(c.type ?? "")).toLowerCase() || t("record"),
              })
            : t("When a {type} changes", { type: title(String(c.type ?? "")).toLowerCase() || t("record") });
        }
        case "message": {
          const parts = [
            c.channel === "any_email" ? t("Any email account") : c.channel,
            c.mailbox ? t("One account") : null,
            c.folder_id !== undefined
              ? c.folder_id
                ? t("Folder or label {id}", { id: String(c.folder_id) })
                : t("Choose a folder or label")
              : null,
            c.sender,
            c.from,
            c.subject,
            c.has_files === true
              ? t("Only with files")
              : c.has_files === false
                ? t("Only without files")
                : null,
            c.contains,
          ];
          return parts.filter(Boolean).join(" · ") || t("When a message comes in");
        }
        case "event":
          if (names.event?.(String(c.topic), c.event as string | undefined))
            return names.event(String(c.topic), c.event as string | undefined) as string;
          return t("When something happens in {area}", {
            area: title(String(c.topic ?? "")).toLowerCase() || "…",
          });
        default:
          return t("When you run it");
      }
    case "agent":
    case "model": {
      const who = n.kind === "agent" && c.agent_id ? names.agent?.(String(c.agent_id)) : undefined;
      return [who, p(c.prompt)].filter(Boolean).join(": ") || t("Say what to do");
    }
    case "tool":
    case "browser":
    case "computer":
    case "media":
      return toolLine(n, names, p);
    case "condition": {
      if (c.expression) return p(`{{ ${String(c.expression)} }}`);
      const rules = (c.rules as { value: unknown; op?: CompareOp; to?: unknown }[] | undefined) ?? [];
      const r = rules[0];
      if (!r || p(r.value) === "") return t("Say what to check");
      const one = [p(r.value), t(compareWords[r.op ?? "eq"]), alone(r.op ?? "eq") ? "" : p(r.to)]
        .join(" ")
        .trim();
      return rules.length > 1 ? tn(rules.length - 1, "{one} and 1 more", "{one} and {n} more", { one }) : one;
    }
    case "switch":
      return p(c.value) ? t("By {value}", { value: p(c.value) }) : t("Say what to look at");
    case "each":
      return c.until
        ? t("Until it is done")
        : p(c.items)
          ? t("For every one in {list}", { list: p(c.items) })
          : t("Choose a list");
    case "wait":
      if (c.event) return t("Until something happens");
      return c.until
        ? t("Until {time}", { time: p(c.until) })
        : c.for
          ? t("For {time}", { time: spanWords(c.for) })
          : t("Say how long");
    case "human":
      return p(c.question) || t("Write the question");
    case "transform":
      return p(c.value) || t("Choose the values");
    case "workflow":
      return c.workflow_id
        ? (names.workflow?.(String(c.workflow_id)) ?? t("Another workflow"))
        : t("Choose a workflow");
    case "http":
      return c.url
        ? `${String(c.method ?? "GET")} ${p(c.url).replace(/^https?:\/\//, "")}`
        : t("Enter an address");
    case "code":
      return t("JavaScript");
    case "end":
      return c.failed
        ? t("Ends as a failure")
        : p(c.result)
          ? t("Hands back {values}", { values: p(c.result) })
          : t("Ends here");
    default:
      return "";
  }
}
