import { MessageSquarePlus } from "lucide-react";
import { Button, Menu, cx } from "@/kit";
import { t } from "@/i18n";
import { steeringHi } from "./queue-hi";
import { busy } from "./progress";
import type { ActiveRun, Agent, Conversation, Message, QueuedMessage } from "@/contracts";
import { agentName, skeleton } from "@/features/agents/names";

type Team = ReadonlyMap<string, Pick<Agent, "name" | "state" | "lead">>;
export type Reply = { run: ActiveRun; name?: string };

// Match the group's longest @name, ignoring addresses and quoted lines.
// Never narrow a broadcast or a list of recipients to whoever is still working.
function mentioned(text: string, ids: string[], team: Team) {
  let named: string | undefined;
  const names = ids.map((id) => ({ id, name: team.get(id)!.name.toLowerCase() }));
  for (const line of text.toLowerCase().split(/[\r\n\u2028\u2029]/)) {
    if (/^\s*>(?![=\p{N}])/u.test(line)) continue;
    for (const at of line.matchAll(/(?<![\p{Alphabetic}\p{N}])@/gu)) {
      const rest = line.slice(at.index + 1);
      const matches = (name: string) =>
        rest.startsWith(name) && !/^[\p{Alphabetic}\p{N}]/u.test(rest.slice(name.length));
      if (matches("everyone") || matches("all")) return null;
      const found = names.filter((a) => matches(a.name)).sort((a, b) => b.name.length - a.name.length);
      const next = found[0];
      if (!next || next.name === found[1]?.name || (named && named !== next.id)) return null;
      named = next.id;
    }
  }
  return named;
}

export function queueReplies(
  chat: Pick<Conversation, "id" | "kind" | "agent_ids" | "active">,
  message: Pick<QueuedMessage, "conversation_id" | "text" | "reply_to">,
  team: Team,
  messages: Pick<Message, "id" | "conversation_id" | "sender">[],
): Reply[] {
  if (message.conversation_id !== chat.id || chat.kind === "work") return [];
  const working = chat.active.filter((r) => r.state === "working" && r.turn > 0);
  if (!working.length) return [];
  const ids = chat.agent_ids;
  if (chat.kind !== "group") {
    const [run] = working;
    return run && working.length === 1 && ids.length === 1 && run.agent_id === ids[0] ? [{ run }] : [];
  }

  if (!ids.every((id) => team.has(id))) return [];
  let recipient = mentioned(message.text, ids, team);
  if (recipient === null) return [];
  if (!recipient && message.reply_to) {
    const original = messages.find((m) => m.id === message.reply_to && m.conversation_id === chat.id);
    if (original?.sender.kind !== "agent") return [];
    recipient = original.sender.agent_id;
  }

  // The queue hides explicit address lists. With no visible addressee and
  // competing replies, require a named choice. The engine still checks the
  // actual recipient, author, words, run and turn before moving the message.
  const replies: Reply[] = [];
  for (const run of working) {
    const agent = team.get(run.agent_id);
    if (!ids.includes(run.agent_id) || agent?.state !== "active") continue;
    if (recipient && run.agent_id !== recipient) continue;
    const name = agentName(agent);
    if (replies.some((other) => other.name && skeleton(other.name) === skeleton(name))) return [];
    replies.push({ run, name });
  }
  if (!recipient && replies.length === 1 && replies[0]?.run.agent_id !== ids[0]) return [];
  return replies;
}

// Queue reasons can outlive the engine that wrote them. Never display an
// unfamiliar value from an imported queue as instructions or provider text.
export function steeringReason(reason: string) {
  return Object.hasOwn(steeringHi, reason) ? t(reason) : undefined;
}

// model_route starts a fresh session only for chats that follow the agent.
// A suspended run keeps its session. Program changes are delivery holds
// reported separately by the engine for the affected recipients.
export function pendingSession(chat: Conversation, rows: QueuedMessage[], agent?: Agent) {
  return (
    !!agent?.next_ai &&
    agent.workspace_id === chat.workspace_id &&
    agent.state === "active" &&
    !agent.required_ai &&
    (chat.kind === "direct" || chat.kind === "side") &&
    chat.state === "open" &&
    !chat.channel_id &&
    !chat.choice &&
    !chat.ai_backups &&
    chat.agent_ids.length === 1 &&
    chat.agent_ids[0] === agent.id &&
    chat.active.some((run) => run.agent_id === agent.id && busy(run)) &&
    !chat.active.some((r) => r.agent_id === agent.id && (r.state === "waiting" || r.state === "blocked")) &&
    rows.some((m) => m.conversation_id === chat.id && m.state === "waiting")
  );
}

// The reason on a row describes admission. A pause or an earlier edit
// can block delivery later. Provider waits belong to runs, never to an
// inferred recipient of a queued message.
export function waitingReason(chat: Conversation, rows: QueuedMessage[], i: number, mine: boolean) {
  const row = rows[i];
  if (!row || row.state !== "waiting" || row.reason === "handoff_limit") return;
  if (row.reason === "channel_capacity") return t("Waiting for other work in this channel to finish.");
  if (mine && row.reason === "steer_next") return t("In line for a separate reply.");
  if (chat.state === "paused" || chat.channel_state === "paused")
    return t("Waiting for this chat to resume.");
  if (rows.slice(0, i).some((m) => m.state === "held"))
    return t("An earlier message is being edited. This one stays in line.");
  if (row.reason === "program_restart")
    return t(
      "Once current work finishes, the AI will restart with the selected copy and reply automatically.",
    );
  if (row.reason === "program_review")
    return t("The owner needs to check the selected program in AI settings.");
  if (mine) {
    const why = steeringReason(row.reason);
    if (why) return why;
    if (row.reason === "You asked for it to wait.") return t("You asked for it to wait.");
  }
  // Several channel assignments can proceed independently. Another
  // member working in the same channel is not itself a capacity hold.
  if (chat.kind !== "group" && !chat.channel_id && chat.active.some(busy))
    return t("Waiting for work in this chat to finish.");
  return t("In line for a separate reply.");
}

export function AddToReply({
  message,
  replies,
  join,
  joining,
  pending,
  indent,
}: {
  message: QueuedMessage;
  replies: Reply[];
  join: (m: QueuedMessage, run: ActiveRun) => void;
  joining: boolean;
  pending: boolean;
  indent: boolean;
}) {
  if (
    !replies.length ||
    !message.text.trim() ||
    message.skills.length ||
    message.requested_tool ||
    message.files.length
  )
    return null;
  const only = replies.length === 1 ? replies[0] : undefined;
  const label = ({ name }: Reply) =>
    name ? t("Add to current reply from {name}", { name }) : t("Add to current reply");
  // Close an open choice if either the words or a reviewed turn changes.
  return (
    <div
      key={JSON.stringify([message.text, replies.map(({ run, name }) => [run.id, run.turn, name])])}
      className={cx(
        "flex w-full flex-wrap items-center justify-between gap-x-2 text-xs text-mute",
        indent ? "pl-5" : "pl-2",
      )}
    >
      {!only && <span>{t("Only the intended agent can take this message.")}</span>}
      {only ? (
        <Button
          kind="ghost"
          size="sm"
          icon={MessageSquarePlus}
          className="text-accent-strong"
          busy={joining}
          disabled={pending}
          onClick={() => join(message, only.run)}
        >
          {label(only)}
        </Button>
      ) : (
        <Menu
          trigger={
            <Button kind="ghost" size="sm" icon={MessageSquarePlus} disabled={pending} busy={joining}>
              {t("Choose a reply")}
            </Button>
          }
          items={replies.map((reply) => ({
            label: label(reply),
            disabled: pending,
            onSelect: () => join(message, reply.run),
          }))}
        />
      )}
    </div>
  );
}
