import type { Message, Part, Run, ToolPart } from "@/engine";
import { chatLinkDestination } from "./link-destination";
import { isProviderHelper } from "./provider-help-source";

const LIVE_STEP_LIMIT = 6;

/** Steering can start a new writer before the old message receives its final refresh. */
export function laterReply(message: Message, messages: readonly Message[]) {
  if (!message.run_id || message.sender.kind !== "agent") return;
  // The live store sorts by sequence. The newest writer normally needs just one check.
  for (let i = messages.length - 1; i >= 0; i--) {
    const other = messages[i]!;
    if (other.seq <= message.seq) break;
    if (
      other.run_id === message.run_id &&
      other.workspace_id === message.workspace_id &&
      other.conversation_id === message.conversation_id &&
      other.sender.kind === "agent" &&
      other.sender.agent_id === message.sender.agent_id
    )
      return other;
  }
}

/** Show only the requested public origin, never query text, page output or a redirect. */
export function siteRequest(name?: string) {
  return !!name && ["web.fetch", "browser.open", "browser.navigate", "firecrawl.scrape"].includes(name);
}
export function requestedSite({ name, input }: { name?: string; input?: unknown }) {
  if (!siteRequest(name)) return;
  if (!input || typeof input !== "object" || !("url" in input) || typeof input.url !== "string") return;
  return chatLinkDestination(input.url)?.origin;
}

/** Only the current writer can still finish a running part. Never patch the stored transcript. */
export function displayParts(parts: Part[], live: boolean): Part[] {
  return live
    ? parts
    : parts.map((part) =>
        part.type === "tool" && part.state === "running" ? { ...part, state: "interrupted" } : part,
      );
}

export function isActivityTool(step: Part): step is ToolPart {
  return step.type === "tool" && !isProviderHelper(step);
}

export function activityTools(steps: readonly Part[], live = true): ToolPart[] {
  // A call's later state replaces its earlier state. Repeated uses of the same tool
  // still have separate call IDs and each counts.
  const calls = new Map<string | number, ToolPart>();
  for (const step of steps) {
    if (!isActivityTool(step)) continue;
    // A legacy call without an identifier isn't evidence of a duplicate.
    const key = step.call || calls.size;
    const old = calls.get(key);
    if (old && step.state === "running" && old.state !== "running") continue;
    calls.set(key, step);
  }
  return [...calls.values()].map((s) =>
    !live && s.state === "running" ? { ...s, state: "interrupted" } : s,
  );
}

export function activityWindow(tools: ToolPart[], live: boolean) {
  const earlier = live ? Math.max(0, tools.length - LIVE_STEP_LIMIT) : 0;
  return { earlier, shown: earlier ? tools.slice(earlier) : tools };
}

type Timing = Pick<
  Run,
  "id" | "agent_id" | "workspace_id" | "conversation_id" | "state" | "started_at" | "ended_at"
>;

export function settledRunDuration(message: Message, run?: Timing): number | undefined {
  if (
    !run ||
    run.id !== message.run_id ||
    run.workspace_id !== message.workspace_id ||
    run.conversation_id !== message.conversation_id ||
    message.sender.kind !== "agent" ||
    run.agent_id !== message.sender.agent_id ||
    message.state === "writing" ||
    (message.state === "failed" && run.state === "done") ||
    (message.state === "stopped" && run.state !== "stopped") ||
    run.state === "queued" ||
    run.state === "working" ||
    run.state === "waiting" ||
    run.state === "checking"
  )
    return undefined;
  const { started_at: start, ended_at: end } = run;
  if (start != null && end != null && Number.isFinite(start) && Number.isFinite(end) && end >= start)
    return end - start;
}
