import type { Conversation, Message, Part, ToolPart } from "@/engine";
import { listedThreads } from "./thread-list";

type Data = Record<string, unknown>;
export const reportData = (v: unknown): Data =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Data) : {};

export function isProviderHelper(step: ToolPart) {
  // Older Claude replies used the generic tool renderer with private prompts.
  const input = reportData(step.input);
  return (
    step.name === "provider_helper" ||
    (step.name === "helper" && "prompt" in input && ("subagent_type" in input || "description" in input))
  );
}

// The parent can still be writing when a reconnect brings a newer helper
// result. A launch receipt is provisional and can be followed by work.
export function staleHelperSignal(current: Part | undefined, signal: Part) {
  if (signal.type !== "tool" || !isProviderHelper(signal) || !current) return false;
  if (current.type !== "tool" || current.call !== signal.call || !isProviderHelper(current)) return true;
  const old = reportData(current.input);
  const next = reportData(signal.input);
  // On reload the engine marks unfinished steps in a closed reply as
  // interrupted. Only an explicit provider result closes those observations.
  const provisional = (step: ToolPart, status: unknown) =>
    step.state === "running" ||
    status === "launched" ||
    (step.state === "interrupted" && (status === "running" || status === "pending"));
  if (!provisional(current, old.status)) return true;
  if (!provisional(signal, next.status)) return false;
  if (current.state === "interrupted" && signal.state === "running") return true;
  if (next.status === "pending" && old.status !== "pending") return true;
  if (typeof old.calls === "number" && typeof next.calls === "number" && old.calls > next.calls) return true;
  // A provider may count a call before naming the action. A delayed count-only
  // update must not erase the names that arrived while the count stayed put.
  return (
    old.calls === next.calls &&
    Array.isArray(old.actions) &&
    old.actions.length > (Array.isArray(next.actions) ? next.actions.length : 0)
  );
}

// One observation per call within a reply. Keep distinct calls with the same
// role and even identical actions. Missing identifiers cannot prove a replay.
export function providerReports(parts: readonly Part[], live?: ReadonlyMap<number, ToolPart>) {
  const rows = new Map<string | number, { index: number; step: ToolPart }>();
  const add = (part: Part, index: number) => {
    if (part.type !== "tool" || !isProviderHelper(part)) return;
    const key = part.call || index;
    const previous = rows.get(key);
    if (!staleHelperSignal(previous?.step, part)) rows.set(key, { index, step: part });
  };
  parts.forEach((part, index) => {
    const update = live?.get(index);
    add(update && !staleHelperSignal(part, update) ? update : part, index);
  });
  // The stored reply may not have reached the newly announced helpers yet.
  // Signals can arrive out of order, so use part positions for numbering.
  if (live) {
    for (const [index, step] of [...live].sort(([a], [b]) => a - b)) {
      if (index >= parts.length) add(step, index);
    }
  }
  return [...rows.values()];
}

// Choose the latest observations before a closed reply turns unfinished
// steps into interruptions. Keep the displayed objects for the panel links.
export function groupProviderParts(parts: Part[], displayed: Part[]) {
  const reports = providerReports(parts);
  if (!reports.length) return displayed;
  let placed = false;
  return displayed.flatMap((part): Part[] => {
    if (part.type !== "tool" || !isProviderHelper(part)) return [part];
    if (placed) return [];
    placed = true;
    return reports.map(({ index }) => displayed[index]!);
  });
}

// The address uses local chat and message IDs and the durable part position.
// Provider identifiers and input stay out of it.
export type ProviderReply = { chat: string; message: string; index: number };

export function providerHelpSource(id: string) {
  const match = /^([\w-]+):([\w-]+):([\w-]+):(0|[1-9]\d*)$/.exec(id);
  if (!match) return undefined;
  const index = Number(match[4]);
  if (Number.isSafeInteger(index)) return { room: match[1]!, chat: match[2]!, message: match[3]!, index };
}

export function providerHelpPart(
  message: Message,
  source: ProviderReply,
  workspace: string,
  reports = providerReports(message.parts),
) {
  if (
    message.id !== source.message ||
    message.workspace_id !== workspace ||
    message.conversation_id !== source.chat ||
    message.sender.kind !== "agent"
  )
    return undefined;
  const anchor = message.parts[source.index];
  if (anchor?.type !== "tool" || !isProviderHelper(anchor)) return;
  const step = reports.find(
    ({ index, step }) => index === source.index || (anchor.call && step.call === anchor.call),
  )?.step;
  if (!step) return;
  return message.state !== "writing" && step.state === "running"
    ? { ...step, state: "interrupted" as const }
    : step;
}

export function isProviderReplyThread(room: Conversation, thread: Conversation) {
  if (room.workspace_id !== thread.workspace_id || room.id === thread.id) return false;
  if (thread.kind === "side") {
    const parent = room.kind === "side" ? room.parent_id : room.id;
    return !!parent && thread.parent_id === parent && thread.state !== "archived";
  }
  return listedThreads([thread], room).length > 0;
}
