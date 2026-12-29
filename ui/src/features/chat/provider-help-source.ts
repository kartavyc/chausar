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
  if (current.state !== "running" && old.status !== "launched") return true;
  if (signal.state !== "running" && next.status !== "launched") return false;
  if (next.status === "pending" && old.status !== "pending") return true;
  return typeof old.calls === "number" && typeof next.calls === "number" && old.calls > next.calls;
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

export function providerHelpPart(message: Message, source: ProviderReply, workspace: string) {
  if (
    message.id !== source.message ||
    message.workspace_id !== workspace ||
    message.conversation_id !== source.chat ||
    message.sender.kind !== "agent"
  )
    return undefined;
  const step = message.parts[source.index];
  if (step?.type !== "tool" || !isProviderHelper(step)) return;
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
