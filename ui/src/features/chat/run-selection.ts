import type { Conversation, Message, Run } from "@/contracts";
import { cleanText } from "@/features/agents/names";

// A run can write several answers. Keep the selected message in the tab key
// so switching tabs or reloading cannot silently switch to a different answer.
export function runTarget(message: Message) {
  if (!message.run_id) return;
  return message.sender.kind === "agent" && message.state === "complete"
    ? message.run_id + ":" + message.id
    : message.run_id;
}

export function readRunTarget(target: string) {
  const [run, message, extra] = target.split(":");
  if (!run || message === "" || extra !== undefined) return;
  return { run, message };
}

export function liveReply(chat: Conversation, message: Message) {
  if (message.state !== "writing") return undefined;
  return (
    message.conversation_id === chat.id &&
    message.workspace_id === chat.workspace_id &&
    chat.active.some(
      (r) =>
        r.id === message.run_id &&
        message.sender.kind === "agent" &&
        r.agent_id === message.sender.agent_id &&
        (r.state === "working" || r.state === "checking"),
    )
  );
}

export function matchesReply(run: Run, message: Message) {
  return (
    message.run_id === run.id &&
    message.workspace_id === run.workspace_id &&
    message.conversation_id === run.conversation_id &&
    message.state === "complete" &&
    message.sender.kind === "agent" &&
    message.sender.agent_id === run.agent_id
  );
}

// A helper can leave an earlier message with an attachment. Its presence
// alone is not evidence of delivery when the run records different text.
export function deliveredReply(run: Run, page: readonly Message[]) {
  if (run.state !== "done") return;
  const result = run.result?.trim();
  return page.find((m) => {
    if (!matchesReply(run, m)) return false;
    const words = m.parts.flatMap((p) => (p.type === "text" ? [p.text.trim()] : []));
    return result
      ? words.includes(result) || words.join("\n").trim() === result
      : words.some(Boolean) ||
          m.parts.some((p) => p.type === "file" || p.type === "view" || p.type === "card");
  });
}

// runs.list is sorted by start, while the transcript is ordered by delivery.
export function lastReply(chat: Conversation, messages: readonly Message[]) {
  return messages.findLast(
    (m) =>
      m.workspace_id === chat.workspace_id &&
      m.conversation_id === chat.id &&
      m.sender.kind === "agent" &&
      !!m.run_id &&
      m.state === "complete" &&
      m.parts.some(
        (p) =>
          (p.type === "text" && p.text.trim()) || p.type === "file" || p.type === "view" || p.type === "card",
      ),
  );
}

export function recordedModel(run: Run, reply?: Message) {
  const evidence = reply && matchesReply(run, reply) ? reply.provenance : undefined;
  return {
    model: cleanText(evidence?.model),
    provider: cleanText(evidence?.provider),
    requested: cleanText(run.choice.model),
    requestedProvider: cleanText(run.choice.provider_id),
  };
}
