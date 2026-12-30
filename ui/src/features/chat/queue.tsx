/** Messages waiting their turn. Each can be changed, moved, sent now or taken back. */
import {
  ArrowDown,
  ArrowUp,
  GripVertical,
  MoreHorizontal,
  Pencil,
  SendHorizontal,
  SquarePen,
  X,
} from "lucide-react";
import { type DragEvent, useId, useState } from "react";
import {
  type ActiveRun,
  type Conversation,
  type Message,
  type QueuedMessage,
  useAction,
  useCurrentServer,
  useEvents,
  useHas,
  useOp,
  usePatch,
  useWorkspace,
} from "@/engine";
import { type QueueDrafts, useQueueDrafts } from "./queue-drafts";
import { providerHoldRuns, QueueProviderHold } from "./queue-provider-hold";
import {
  AddToReply,
  pendingSession,
  queueReplies,
  steeringReason,
  waitingReason,
  type Reply,
} from "./queue-reply";
import { QueueTool } from "./queue-tool";
import { SavedTool } from "./use-tool-choice";
import { DraftQuoteList } from "./message-quotes";
import { messageQuotes } from "./message-quote-range";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, IconButton, Menu, Textarea, cx, toast } from "@/kit";
import { go } from "@/shell/router";
import { openPanel } from "@/shell/panel";
import { useCan, useConversationAccess } from "@/shell/role";
import { useWho } from "@/features/agents/use-agents";

const canRoute = (m: QueuedMessage) =>
  m.state === "waiting" && m.reason !== "program_restart" && m.reason !== "program_review";

type QueueProps = { chat: Conversation; messages: Message[]; enabled: boolean };
type HandoffMessage = QueuedMessage & { handoff_to?: string[] | null };

export function Queue({ chat, messages, enabled }: QueueProps) {
  const scope = JSON.stringify([useCurrentServer().id, useWorkspace().id, useWho().self, chat.id]);
  return <QueueView key={scope} scope={scope} chat={chat} messages={messages} enabled={enabled} />;
}

function QueueView({ scope, chat, messages, enabled }: QueueProps & { scope: string }) {
  const drafts = useQueueDrafts(scope);
  const conversation = chat.id;
  const writable = useConversationAccess(chat)("chat");
  const here = writable && enabled && chat.kind !== "work" && chat.channel_state !== "archived";
  const destination =
    here && chat.kind !== "group" && chat.agent_ids.length === 1 ? chat.agent_ids[0] : undefined;
  const fresh = useAction("messages.queue_new_chat", { quiet: true });
  const side = useAction("messages.queue_side_chat", { quiet: true });
  const canSide = useHas("messages.queue_side_chat") && chat.kind === "direct" && !chat.parent_id;
  const steer = useAction("messages.queue_steer", { quiet: true });
  const transfer = (m: QueuedMessage, agent: string, beside: boolean) => {
    steer.reset();
    const action = beside ? side : fresh;
    (beside ? fresh : side).reset();
    action.mutate(
      { id: m.id, expected_text: m.text, expected_agent_id: agent },
      {
        onSuccess: (child) => (beside ? openPanel("conversation", child.id) : go(`/chat/${child.id}`)),
      },
    );
  };
  const join = (m: QueuedMessage, reply: ActiveRun) => {
    fresh.reset();
    side.reset();
    steer.mutate({ id: m.id, expected_text: m.text, expected_run_id: reply.id, expected_turn: reply.turn });
  };
  const error = steer.error ?? fresh.error ?? side.error;
  const q = useOp(
    "messages.queue",
    { conversation_id: conversation },
    { topics: ["queued_messages", "conversations", "runs", "providers", "agents"] },
  );
  const patch = usePatch();
  const reorder = useAction("messages.queue_reorder");
  const [drag, setDrag] = useState<{ id: string; over: number } | null>(null);
  const list = q.error ? [] : (q.data ?? []);
  // Local dispatch cannot say whether the provider accepted the correction.
  // Wait for the transaction that publishes it, including for fresh messages.
  useEvents((event) => {
    if (event.topic !== "queued_messages" || event.entity_id !== conversation) return;
    if (event.kind === "steer_accepted") toast(t("The AI accepted the correction."));
    if (event.kind === "steer_next") toast(t("The message was saved for the next turn."));
  });
  const who = useWho();
  const owner = who.self === "owner";
  const mine = (m: QueuedMessage) => (m.sender ? who.mine(m.sender) : owner);
  const removed =
    q.data && !q.error
      ? [...drafts.open].filter(([id, d]) => d.text !== d.seen.text && !list.some((m) => m.id === id))
      : [];
  const providerHolds = providerHoldRuns(chat);
  if (!list.length && !q.error && !error && !removed.length && !providerHolds.length) return null;
  const sessionChange = owner && here && pendingSession(chat, list, who.byId.get(chat.agent_ids[0] ?? ""));
  const movable = list.length > 1 && (owner || list.every((m) => m.sender && who.mine(m.sender)));
  const stopped = list.some(
    (m) => m.state === "after_stop" && m.reason !== "handoff_limit" && m.reason !== "steer_pending",
  );
  const move = (id: string, to: number) => {
    const ids = list.map((m) => m.id).filter((x) => x !== id);
    ids.splice(to, 0, id);
    const undo = patch("messages.queue", { conversation_id: conversation }, (l) =>
      ids.flatMap((x) => l.find((m) => m.id === x) ?? []),
    );
    reorder.mutate({ conversation_id: conversation, ids }, { onError: undo });
  };
  return (
    <section aria-label={t("Waiting in line")} className="mb-2">
      {q.error && <ErrorNote error={q.error} onRetry={() => void q.refetch()} />}
      {providerHolds.length > 0 && (
        <div className="max-h-[18dvh] overflow-y-auto">
          {providerHolds.map((active) => (
            <QueueProviderHold key={active.id} active={active} chat={chat} />
          ))}
        </div>
      )}
      {error && (
        <ErrorNote
          error={{ message: steeringReason(error.message) ?? error.message, recovery: error.recovery }}
          action={
            <Button
              size="sm"
              onClick={() => {
                steer.reset();
                fresh.reset();
                side.reset();
              }}
            >
              {t("Dismiss")}
            </Button>
          }
        />
      )}
      {removed.map(([id, d]) => (
        <div key={id} className="flex flex-col gap-2 rounded-lg border border-line p-2">
          <p role="status" className="text-sm text-wait-strong">
            {t("This message left the queue. Copy your unsaved words before closing.")}
          </p>
          <Textarea rows={2} readOnly aria-label={t("Unsaved words")} value={d.text} />
          <CopyEdit text={d.text} />
          <Button size="sm" onClick={() => drafts.finish(id)}>
            {t("Dismiss")}
          </Button>
        </div>
      ))}
      {list.length > 0 && (
        <>
          <p className="mb-1 px-1 text-sm text-mute">
            {tn(list.length, "1 message waiting", "{n} messages waiting")}
            {stopped && <> · {t("Held messages stay here until you send them again.")}</>}
          </p>
          {sessionChange && (
            <p role="status" className="mb-1 px-1 text-sm text-fg2 wrap-anywhere">
              {t("The agent will finish current work before starting a new AI session with your changes.")}
            </p>
          )}
          {chat.next_ai && (
            <p role="status" className="mb-1 px-1 text-xs text-fg2">
              {sessionChange
                ? t("This chat’s own AI change waits until work ends and the queue clears.")
                : t(
                    "These messages keep the current AI. The change takes effect when work ends and the queue clears.",
                  )}
            </p>
          )}
          <ul className="max-h-[30dvh] overflow-y-auto rounded-lg border border-line bg-surface">
            {list.map((m: HandoffMessage, i) => (
              <Waiting
                key={m.id}
                m={m}
                mine={mine(m)}
                readOnly={!writable}
                reason={waitingReason(chat, list, i, mine(m))}
                owner={owner}
                continueHandoff={owner && chat.state === "open" && chat.channel_state !== "archived"}
                handoffTo={m.handoff_to
                  ?.map((id) => who.byId.get(id)?.name)
                  .filter(Boolean)
                  .join(", ")}
                from={m.sender ? who.actor(m.sender) : undefined}
                drafts={drafts}
                replies={here && canRoute(m) ? queueReplies(chat, m, who.byId, messages) : []}
                onlyActive={chat.active.length === 1}
                join={join}
                transfer={
                  destination && canRoute(m) && !m.reply_to
                    ? () => transfer(m, destination, false)
                    : undefined
                }
                transferSide={
                  canSide && destination && canRoute(m) && !m.reply_to && !m.requested_tool
                    ? () => transfer(m, destination, true)
                    : undefined
                }
                routing={fresh.isPending || side.isPending || steer.isPending}
                joining={steer.isPending && steer.variables.id === m.id}
                i={i}
                n={list.length}
                movable={movable}
                move={move}
                over={drag?.over === i && drag.id !== m.id}
                drag={{
                  draggable: true,
                  onDragStart: (e: DragEvent) => {
                    e.dataTransfer.effectAllowed = "move";
                    e.dataTransfer.setData("text/plain", m.text);
                    setDrag({ id: m.id, over: i });
                  },
                  onDragOver: (e: DragEvent) => {
                    if (!drag) return;
                    e.preventDefault();
                    if (drag.over !== i) setDrag({ ...drag, over: i });
                  },
                  onDrop: (e: DragEvent) => {
                    e.preventDefault();
                    if (drag && drag.id !== m.id) move(drag.id, i);
                    setDrag(null);
                  },
                  onDragEnd: () => setDrag(null),
                }}
              />
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function CopyEdit({ text }: { text: string }) {
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      toast(t("Copied"));
    } catch {
      toast(t("Select your words and copy them with your keyboard."));
    }
  };
  return (
    <Button size="sm" disabled={!text} onClick={() => void copy()}>
      {t("Copy my edit")}
    </Button>
  );
}

function Waiting({
  m,
  from,
  mine,
  reason,
  readOnly,
  owner,
  continueHandoff,
  handoffTo,
  drafts,
  replies,
  onlyActive,
  join,
  transfer,
  transferSide,
  routing,
  joining,
  i,
  n,
  movable,
  move,
  over,
  drag,
}: {
  m: QueuedMessage;
  from?: string;
  mine: boolean;
  reason?: string;
  readOnly: boolean;
  owner: boolean;
  continueHandoff: boolean;
  handoffTo?: string;
  drafts: QueueDrafts;
  replies: Reply[];
  onlyActive: boolean;
  join: (m: QueuedMessage, reply: ActiveRun) => void;
  transfer?: () => void;
  transferSide?: () => void;
  routing: boolean;
  joining: boolean;
  i: number;
  n: number;
  movable: boolean;
  move: (id: string, to: number) => void;
  over: boolean;
  drag: object;
}) {
  const hold = useAction("messages.queue_hold");
  const release = useAction("messages.queue_release");
  const sendAgain = useAction("messages.queue_continue");
  const cancel = useAction("messages.queue_cancel");
  const now = useAction("messages.queue_now");
  const edit = useAction("messages.queue_edit");
  const patch = usePatch();
  // A viewer sees what waits, and nothing to change it with.
  const allowed = useCan();
  const can = (op: string) => !readOnly && allowed(op);
  const draft = drafts.open.get(m.id);
  const seen = { text: m.text, state: m.state };
  const held = m.state === "held";
  const holdNotice = useId();
  const stopped = m.state === "after_stop";
  const quotes = messageQuotes(m.files);
  const unavailableQuote = m.reason === "quote_unavailable";
  const handoff = m.reason === "handoff_limit";
  const interrupt = onlyActive && replies.length === 1 ? replies[0]?.run : undefined;
  const canReorder = movable && can("messages.queue_reorder");
  const canTransfer =
    !quotes.length && mine && transfer && can("messages.queue_new_chat") && can("conversations.create");
  const canTransferSide =
    !quotes.length && mine && transferSide && can("messages.queue_side_chat") && can("conversations.create");
  const pending =
    routing ||
    sendAgain.isPending ||
    hold.isPending ||
    release.isPending ||
    edit.isPending ||
    now.isPending ||
    cancel.isPending;
  const start = () => {
    if (!held && !stopped) {
      hold.mutate(
        { id: m.id, seen },
        { onSuccess: () => drafts.begin(m.id, { text: m.text, state: "held" }) },
      );
      return;
    }
    drafts.begin(m.id, seen);
  };
  const finish = () => drafts.finish(m.id);
  const changed = draft && (draft.seen.text !== m.text || draft.seen.state !== m.state);
  const discard = () => {
    if (pending || !draft) return;
    if (changed || stopped) finish();
    else release.mutate({ id: m.id, seen: draft.seen }, { onSuccess: finish });
  };
  if (m.reason === "steer_pending" && !draft)
    return (
      <li className="border-b border-line p-2 last:border-0">
        {!mine && from && <span className="block truncate text-xs font-semibold">{from}</span>}
        <span className="block truncate" title={m.text}>
          {m.text}
        </span>
        <span role="status" className="block text-xs text-mute">
          {t("Sent to the AI. Waiting for confirmation.")}
        </span>
      </li>
    );
  if (draft && mine && can("messages.queue_edit"))
    return (
      <li className="flex flex-col gap-2 border-b border-line p-2 last:border-0">
        <Textarea
          autoFocus
          rows={1}
          aria-label={t("Change this message")}
          value={draft.text}
          readOnly={pending}
          onChange={(e) => drafts.change(m.id, { ...draft, text: e.target.value })}
          onKeyDown={(e) => e.key === "Escape" && !changed && discard()}
        />
        {changed ? (
          <div role="status" className="text-sm">
            <p className="text-wait-strong">
              {t("This message changed elsewhere. Your edit has not replaced it.")}
            </p>
            <p className="mt-1 whitespace-pre-wrap [overflow-wrap:anywhere]">{m.text}</p>
          </div>
        ) : (
          <p className="mt-1 text-xs text-mute">
            {stopped
              ? t("Saving only updates this message. Choose Send again when you want it to run.")
              : t("Saving puts your edit back in line. Cancel keeps the original in line.")}
          </p>
        )}
        <div className="flex flex-wrap justify-end gap-2">
          {changed && <CopyEdit text={draft.text} />}
          <Button size="sm" kind="ghost" onClick={discard} disabled={pending}>
            {changed ? t("Discard my edit") : t("Cancel")}
          </Button>
          {!changed && (
            <Button
              size="sm"
              kind="primary"
              busy={edit.isPending}
              disabled={pending}
              why={!draft.text.trim() && t("Write something, or remove it.")}
              onClick={() =>
                edit.mutate(
                  { id: m.id, text: draft.text.trim(), seen: draft.seen },
                  {
                    onSuccess: (queue) => {
                      // Make Send again use the saved text even before the queue refresh arrives.
                      const saved = queue.find((row) => row.id === m.id);
                      if (stopped && saved) {
                        patch("messages.queue", { conversation_id: m.conversation_id }, (rows) =>
                          rows.map((row) =>
                            row.id === m.id && row.text === draft.seen.text && row.state === draft.seen.state
                              ? saved
                              : row,
                          ),
                        );
                      }
                      finish();
                    },
                  },
                )
              }
            >
              {t("Save")}
            </Button>
          )}
        </div>
      </li>
    );
  return (
    <li
      className={cx(
        "group/q flex flex-wrap items-center gap-x-1 border-b border-line py-1 px-1 last:border-0",
        over && "bg-accent-soft",
      )}
      {...(canReorder && !pending ? drag : {})}
    >
      {canReorder && <GripVertical size={14} className="shrink-0 text-mute" aria-hidden />}
      <span
        className={cx(
          "min-w-0 flex-1",
          (stopped || held || m.requested_tool || reason) && "narrow:basis-full narrow:pb-1",
          n === 1 && "pl-2",
        )}
        title={m.text}
      >
        {!mine && from && <span className="block truncate text-xs font-semibold">{from}</span>}
        {handoff && (
          <span className="block whitespace-normal text-xs text-wait-strong">
            {stopped
              ? t("Automatic handoff paused at the request limit.")
              : t("Handoff waiting for a free slot.")}
            {handoffTo && <> {t("To {agents}", { agents: handoffTo })}</>}
          </span>
        )}
        {stopped && (m.reason === "steer_unconfirmed" || m.reason === "steer_missed") ? (
          <span role="status" className="block whitespace-normal text-xs text-wait-strong">
            {m.reason === "steer_missed"
              ? t("This reply ended before the AI read the message.")
              : t("The AI did not confirm this correction. Check the reply before sending again.")}
          </span>
        ) : (
          stopped &&
          !handoff && (
            <span className="block whitespace-normal text-xs text-wait-strong">
              {m.reason === "tool_unavailable"
                ? t("The requested tool or account changed. Check it before retrying.")
                : m.reason === "skill_unavailable"
                  ? t("The requested skill or access changed. Check it before retrying.")
                  : m.reason === "recipient_unavailable"
                    ? t("Recipient unavailable. Restore the agent in this chat before sending again.")
                    : unavailableQuote
                      ? t("The original passages are unavailable. Add text or take this message back.")
                      : t("Held after Stop")}
            </span>
          )
        )}
        {held && <span className="block truncate text-xs text-wait-strong">{t("Waiting for edits")}</span>}
        {m.requested_tool && (
          <span className="block text-xs text-mute">
            {t("Requested tool")} · <SavedTool request={m.requested_tool} />
          </span>
        )}
        {!handoff && (
          <span className="block truncate narrow:line-clamp-2 narrow:whitespace-normal narrow:wrap-anywhere">
            {m.text || (quotes.length ? t("Quoted passages ({n})", { n: quotes.length }) : t("Files"))}
          </span>
        )}
      </span>
      {owner && mine && stopped && m.requested_tool && can("messages.queue_tool") && (
        <QueueTool message={m} requested={m.requested_tool} disabled={pending} />
      )}

      {(mine || (handoff && continueHandoff)) && stopped && can("messages.queue_continue") && (
        <Button
          size="sm"
          disabled={pending || (unavailableQuote && !m.text)}
          busy={sendAgain.isPending}
          onClick={() =>
            sendAgain.mutate(
              {
                id: m.id,
                expected_text: m.text,
                expected: m.requested_tool,
              },
              { onSuccess: finish },
            )
          }
        >
          {handoff ? t("Continue handoff") : t("Send again")}
        </Button>
      )}
      {mine && interrupt && !stopped && !held && can("runs.stop") && can("messages.queue_now") && (
        <Button
          key={JSON.stringify([m.text, interrupt.id, interrupt.turn])}
          disabled={pending}
          size="sm"
          icon={SendHorizontal}
          aria-label={t("Stop the current work and send this now")}
          title={t("Stop the current work and send this now")}
          onClick={() =>
            now.mutate({
              id: m.id,
              expected_text: m.text,
              expected_run_id: interrupt.id,
              expected_turn: interrupt.turn,
            })
          }
        >
          {t("Stop and send")}
        </Button>
      )}
      {mine &&
        can("messages.queue_edit") &&
        can("messages.queue_hold") &&
        can("messages.queue_release") &&
        (held ? (
          <Button size="sm" disabled={pending} onClick={start}>
            {t("Continue editing")}
          </Button>
        ) : (
          <IconButton size="sm" disabled={pending} icon={Pencil} label={t("Change")} onClick={start} />
        ))}
      {(canReorder || canTransfer || canTransferSide) && (
        <Menu
          trigger={
            <IconButton size="sm" disabled={pending} icon={MoreHorizontal} label={t("Move")} plainTip />
          }
          items={[
            canReorder && {
              label: t("Move up"),
              icon: ArrowUp,
              disabled: i === 0,
              onSelect: () => move(m.id, i - 1),
            },
            canReorder && {
              label: t("Move down"),
              icon: ArrowDown,
              disabled: i === n - 1,
              onSelect: () => move(m.id, i + 1),
            },
            canReorder && (canTransfer || canTransferSide) && "separator",
            canTransferSide && {
              label: t("Move to side chat"),
              hint: t("Send to the same agent without this chat’s history."),
              icon: SquarePen,
              onSelect: transferSide,
            },
            canTransfer && {
              label: t("Move to new chat"),
              hint: t("Send to the same agent without this chat’s history."),
              icon: SquarePen,
              onSelect: transfer,
            },
          ]}
        />
      )}
      {(mine || owner) && can("messages.queue_cancel") && (
        <>
          <IconButton
            size="sm"
            icon={X}
            disabled={pending || held}
            aria-describedby={held ? holdNotice : undefined}
            label={mine ? t("Take it back") : t("Remove from queue")}
            onClick={() => cancel.mutate({ id: m.id, seen }, { onSuccess: finish })}
          />
          {held && (
            <span id={holdNotice} role="status" className="w-full px-2 text-xs text-wait-strong">
              {t("You can’t remove this message while it’s being edited here or on another device.")}
            </span>
          )}
        </>
      )}
      {reason && <span className="w-full px-2 text-xs wrap-anywhere text-fg2">{reason}</span>}
      {mine && can("messages.queue_steer") && m.state === "waiting" && (
        <AddToReply
          message={m}
          replies={replies}
          join={join}
          joining={joining}
          pending={pending}
          indent={canReorder}
        />
      )}
      {!!quotes.length && (
        <div className="w-full pb-2">
          <DraftQuoteList quotes={quotes} chat={m.conversation_id} />
        </div>
      )}
    </li>
  );
}
