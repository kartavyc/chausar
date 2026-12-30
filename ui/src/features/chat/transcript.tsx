/** The conversation, newest at the bottom. Only what is on screen is in the page. */
import type { ChatHandoff } from "@/contracts";
import { ReplyMessage, ReplySide } from "./reply-side";
import { useVirtualizer, defaultRangeExtractor, type Range } from "@tanstack/react-virtual";
import { ArrowDown } from "lucide-react";
import {
  type ReactNode,
  use,
  useCallback,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { asError, type Conversation, type Message, useOp, useWorkspace, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Markdown, Waiting, Spinner, dayLabel, daysBetween, toastError } from "@/kit";
import { useReducedMotion } from "@/kit/startup-motion";
import { messageAuthor } from "./message-author";
import { useWho } from "@/features/agents/use-agents";
import { useMay } from "@/shell/role";
import { type useTranscript, writtenAgain } from "./live";
import { estimate, useKeepPlace, usePlaceInChat, useReadThrough } from "./reading";
import { useLessonHints } from "./correction";
import { useSendItem } from "./send-item";
import { CatchUpBar, useCatchUp } from "./catch-up";
import { liveReply, readRunTarget } from "./run-selection";
import { usePlace } from "@/shell/router";
import { replyLabels } from "./record";
import { MessageRow } from "./message";
import { useMessageSideActions } from "./message-side";
import { usePrivateFollowUp } from "./private-room-chat";
import type { ChatFind } from "./find-here";
import { revealFindText, useFindHighlights } from "./find-highlights";
import { useForwardMessage } from "./forward-message";
import { useChatBackdrop } from "./backdrop";
import { recordSection } from "./record-markdown";
import { AgentMailPlacement } from "./agent-mail";
import { useMcpReconnectCards } from "./mcp-reconnect";
import { PendingQuestions, pendingQuestions, usePendingApprovals } from "./pending-questions";

const sameSender = (a: Message, b: Message) =>
  a.sender.kind === b.sender.kind &&
  (a.parts[0]?.type === "team_post") === (b.parts[0]?.type === "team_post") &&
  (a.sender.kind !== "person" || b.sender.kind !== "person" || a.sender.device_id === b.sender.device_id) &&
  (a.sender.kind !== "agent" || b.sender.kind !== "agent" || a.sender.agent_id === b.sender.agent_id);

type Jump = { signal?: AbortSignal; find?: boolean; question?: string; approval?: string };
export type TranscriptHandle = { goTo: (id: string, options?: Jump) => Promise<void>; toEnd: () => void };

export function TranscriptView({
  data,
  handoffs,
  conversation,
  beside,
  jump,
  find,
  canChat,
  readOnly = false,
  canAnswerFirstTask,
  onReply,
  teamReply,
  onFollow,
  foot,
  ref,
}: {
  data: ReturnType<typeof useTranscript>;
  handoffs?: ChatHandoff[];
  conversation: Conversation;
  beside: boolean;
  jump: boolean;
  canChat: boolean;
  readOnly?: boolean;
  canAnswerFirstTask?: boolean;
  find?: ChatFind;
  onReply?: (m: Message) => void;
  teamReply?: boolean;
  onFollow?: (prompt: string) => void;
  /** After the last message: what is being worked on right now. */
  foot?: ReactNode;
  ref?: React.Ref<TranscriptHandle>;
}) {
  const { messages, store, loadOlder, older, latest, reach } = data;
  const panel = usePlace().query.get("panel");
  const selected = panel?.startsWith("run:") ? readRunTarget(panel.slice(4)) : undefined;
  const lessons = useLessonHints(conversation);
  const { share, dialog } = useSendItem();
  const forward = useForwardMessage(conversation);
  const backdrop = useChatBackdrop(conversation);
  const messageSides = useMessageSideActions(conversation, canChat);
  const followUp = usePrivateFollowUp(conversation);
  const { byId, actor, mine, self } = useWho({ showDevice: false });
  const reactionReader =
    canChat &&
    self &&
    conversation.state === "open" &&
    (!conversation.channel_state || conversation.channel_state === "open")
      ? data.reader
      : undefined;
  const shareable =
    (conversation.kind === "group" || conversation.kind === "direct") &&
    conversation.state !== "archived" &&
    conversation.origin !== "history_import" &&
    conversation.agent_ids.every((id) => {
      const agent = byId.get(id);
      return agent?.state === "active" && !agent.hidden;
    });
  const reduced = useReducedMotion();
  const box = useRef<HTMLDivElement>(null);
  const [found, setFound] = useState<string | null>(null);
  const flash = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(flash.current), []);
  const activeMatch = find?.active;
  const findQuery = find?.query;
  useFindHighlights(box, findQuery ?? "", find?.ids, activeMatch);
  const index = useMemo(() => new Map(messages.map((m, i) => [m.id, i])), [messages]);
  const workspace = useWorkspace().id;
  const online = useStatus().state === "online";
  const canSeeProviders = useMay("providers.list") && online && conversation.workspace_id === workspace;
  const providers = useOp("providers.list", {}, { enabled: canSeeProviders });
  const visibleProviders = canSeeProviders && !providers.error ? providers.data : undefined;
  const labels = useMemo(() => replyLabels(visibleProviders ?? []), [visibleProviders]);
  const canRead = useMay("messages.get");
  const showQuestions =
    useMay("messages.answer") &&
    canRead &&
    !!reactionReader &&
    !readOnly &&
    conversation.origin !== "history_import" &&
    workspace === conversation.workspace_id;
  const questions = useMemo(
    () => (showQuestions ? pendingQuestions(messages, (id) => store.partsOf(id), conversation) : []),
    [messages, showQuestions, store, conversation],
  );
  const approvals = usePendingApprovals(conversation, data, showQuestions);
  const again = useMemo(() => writtenAgain(messages), [messages]);
  const reconnect = useMcpReconnectCards(messages, conversation.workspace_id, !readOnly);
  const position = usePlaceInChat(store, beside, jump);
  const end = useRef<HTMLDivElement>(null);
  const space = use(ReplySide);
  const kept = space?.active?.message;
  const pinned = kept ? index.get(kept) : undefined;
  const v = useVirtualizer<HTMLDivElement, Element, string | number>({
    count: messages.length,
    getScrollElement: () => box.current,
    estimateSize: () => estimate,
    initialMeasurementsCache: position?.sizes ?? [],
    initialOffset: position?.offset ?? 0,
    getItemKey: useCallback((i: number) => messages[i]?.id ?? i, [messages]),
    // Keep each open form mounted when scrolling away so its draft and submission survive.
    rangeExtractor: useCallback(
      (range: Range) => {
        const rows = new Set(defaultRangeExtractor(range));
        if (pinned !== undefined) rows.add(pinned);
        for (const item of [...questions, ...approvals]) rows.add(item.row);
        return [...rows].sort((a, b) => a - b);
      },
      [pinned, questions, approvals],
    ),
    overscan: 6,
    paddingEnd: 8,
    anchorTo: "end",
    // Keep the prepend anchor, but suspend following both appends and row growth during Find.
    followOnAppend: !activeMatch,
    scrollEndThreshold: activeMatch ? -1 : 80,
  });
  const [away, setAway] = useState(Boolean(position));
  useKeepPlace(store, beside, box, v, messages.length > 0, Boolean(position));
  const newest = messages.at(-1);
  const { hold, batch, dismiss, seek, interrupt, failed } = useCatchUp(
    conversation,
    data,
    box,
    v,
    Boolean(position),
    jump,
  );
  const mayAdvance =
    !hold && !!data.reader && newest && newest.state !== "writing" && latest.data?.[0]?.id === newest.id;
  const { markUnread, resume } = useReadThrough(
    conversation.id,
    !readOnly && conversation.unread && mayAdvance ? newest.id : undefined,
    end,
    box,
  );

  const goTo = useCallback(
    async (id: string, { signal: cancel, find, question, approval }: Jump = {}) => {
      if (cancel?.aborted) return;
      const signal = seek();
      cancel?.addEventListener("abort", dismiss, { once: true, signal });
      const missing = () => {
        if (!find) toastError({ message: t("Could not reach that message.") });
        dismiss();
      };
      const loaded = await reach(id, signal).catch((error) => {
        if (!signal.aborted) {
          toastError(asError(error));
          dismiss();
        }
        return false;
      });
      if (signal.aborted) return;
      if (!loaded) return missing();
      const scroll = (attempt = 0) => {
        if (signal.aborted) return;
        const i = store.getList().findIndex((m) => m.id === id);
        if (i < 0) return missing();
        const retry = () => {
          if (attempt < 8) requestAnimationFrame(() => scroll(attempt + 1));
          else missing();
        };
        // The store can have the older page before the virtual list has committed it.
        if (v.options.getItemKey(i) !== id) return retry();
        v.scrollToIndex(i, {
          align: "center",
          onSettled: () => {
            if (signal.aborted) return;
            // Live updates can move the index while the virtualizer measures the row.
            if (find) {
              if (revealFindText(box.current, id)) dismiss();
              else retry();
              return;
            }
            const message = box.current?.querySelector(`#${CSS.escape(id)}`);
            const row = message?.getBoundingClientRect();
            const view = box.current?.getBoundingClientRect();
            if (!row || !view || row.bottom <= view.top || row.top >= view.bottom) return retry();
            dismiss();
            if (question || approval) {
              const card = message?.querySelector<HTMLElement>(
                approval
                  ? `[data-chat-approval="${CSS.escape(approval)}"]`
                  : `[data-chat-question="${CSS.escape(question!)}"]`,
              );
              card?.scrollIntoView({ block: "nearest" });
              card?.focus({ preventScroll: true });
            }
            setFound(id);
            clearTimeout(flash.current);
            flash.current = setTimeout(() => setFound(null), 1600);
          },
        });
      };
      requestAnimationFrame(() => scroll());
    },
    [reach, store, v, dismiss, seek],
  );
  const ready = messages.length > 0;
  // A restored tab can reach the bottom as its rows are measured, without another
  // scroll event. Track the end of the transcript independently of cached offsets.
  useEffect(() => {
    const log = box.current;
    const last = end.current;
    if (!ready || !log || !last) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const entry = entries.at(-1);
        if (entry) setAway(!entry.isIntersecting);
      },
      { root: log, rootMargin: "0px 0px 80px 0px" },
    );
    observer.observe(last);
    return () => observer.disconnect();
  }, [ready]);
  useEffect(() => {
    if (!activeMatch || !ready) return;
    const seek = new AbortController();
    void goTo(activeMatch, { signal: seek.signal, find: true });
    return () => seek.abort();
  }, [activeMatch, findQuery, ready, goTo]);

  const latestMessage = useCallback(() => {
    dismiss();
    v.scrollToEnd();
    resume();
  }, [dismiss, resume, v]);
  useImperativeHandle(ref, () => ({ goTo, toEnd: latestMessage }), [goTo, latestMessage]);

  const items = v.getVirtualItems();
  // A kept first row does not mean the reader is near the top.
  const nearTop = (v.calculateRange()?.startIndex ?? 99) < 12;
  useEffect(() => {
    // A seek owns paging until the target settles or the reader takes over.
    // A competing prepend can show the wrong page while the seek is still pending.
    if (hold || !nearTop || !messages.length || store.complete || older.busy || older.error) return;
    // On first paint the virtual rows still start at zero while the log moves to its opening
    // position. Fetch an older page only if the reader actually stayed near the top.
    const frame = requestAnimationFrame(() => {
      if ((v.calculateRange()?.startIndex ?? 99) < 12 && box.current) void loadOlder();
    });
    return () => cancelAnimationFrame(frame);
  }, [hold, nearTop, messages.length, store, older, loadOlder, v]);

  if (!messages.length) {
    if (latest.error)
      return <ErrorNote className="m-6" error={latest.error} onRetry={() => void latest.refetch()} />;
    if (!latest.data) return <Waiting className="mx-auto w-full max-w-[47rem] px-6 py-8" />;
  }
  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      {backdrop.picture}
      {failed}
      {batch && <CatchUpBar batch={batch} index={index} v={v} dismiss={dismiss} />}
      <PendingQuestions
        questions={questions}
        approvals={approvals}
        handoffs={handoffs}
        open={(item) =>
          void goTo(item.message, "approval" in item ? { approval: item.id } : { question: item.id })
        }
      />
      <div
        ref={box}
        onWheelCapture={interrupt}
        onTouchStartCapture={interrupt}
        onPointerDownCapture={interrupt}
        onKeyDownCapture={interrupt}
        tabIndex={0}
        role="log"
        aria-label={t("Conversation")}
        aria-live="off"
        className="relative min-h-0 flex-1 overflow-y-auto overflow-x-hidden outline-none [overflow-anchor:none]"
        onScroll={({ currentTarget: log }) => {
          if (batch && log.scrollHeight - log.clientHeight - log.scrollTop <= 1) dismiss();
        }}
      >
        {older.busy && (
          <p className="absolute inset-x-0 top-2 z-10 flex justify-center text-mute">
            <Spinner label={t("Loading earlier messages")} />
          </p>
        )}
        {older.error && (
          <ErrorNote className="mx-6 my-3" error={older.error} onRetry={() => void loadOlder()} />
        )}
        <AgentMailPlacement className="relative w-full" style={{ height: v.getTotalSize() }}>
          {items.map((item) => {
            const m = messages[item.index];
            if (!m) return null;
            const inspecting =
              !!selected &&
              selected.message === m.id &&
              selected.run === m.run_id &&
              m.sender.kind === "agent" &&
              m.conversation_id === conversation.id &&
              m.workspace_id === conversation.workspace_id;
            const before = messages[item.index - 1];
            const newDay = !before || daysBetween(before.created_at, m.created_at) !== 0;
            const first =
              newDay || !before || !sameSender(before, m) || m.created_at - before.created_at > 15 * 60_000;
            const record = readOnly ? recordSection(m, (sender) => actor(sender), "") : undefined;
            return (
              <div
                key={item.key}
                data-index={item.index}
                ref={v.measureElement}
                data-inspecting={inspecting || undefined}
                className="absolute inset-x-0 top-0 data-inspecting:[&_article]:shadow-[inset_2px_0_var(--accent)]"
                style={{ transform: `translateY(${item.start}px)` }}
              >
                {newDay && (
                  <p className="pt-6 text-center text-xs font-medium text-mute">{dayLabel(m.created_at)}</p>
                )}
                {readOnly ? (
                  record && (
                    <div className="mx-auto max-w-[47rem] px-6 py-3">
                      <Markdown
                        text={record.heading + record.body + record.passages.map((p) => p.comment).join("")}
                      />
                    </div>
                  )
                ) : (
                  <ReplyMessage key={space?.reader} value={m.id}>
                    <MessageRow
                      message={m}
                      providerLabels={labels}
                      {...{ liveRun: liveReply(conversation, m) }}
                      group={conversation.kind === "group"}
                      onForward={forward.open}
                      onBackdrop={backdrop.set}
                      onClearBackdrop={backdrop.clear}
                      onShare={
                        share && shareable
                          ? (preview) =>
                              share({
                                target: {
                                  kind: "message",
                                  message_id: m.id,
                                  conversation_id: conversation.id,
                                  updated_at: m.updated_at,
                                },
                                title: conversation.title || t("Conversation"),
                                preview,
                              })
                          : undefined
                      }
                      lesson={lessons.get(m.id)}
                      mine={mine(m.sender)}
                      self={self}
                      store={store}
                      agent={m.sender.kind === "agent" ? byId.get(m.sender.agent_id) : undefined}
                      from={messageAuthor(m, actor)}
                      first={first}
                      canChat={canChat}
                      reactionReader={reactionReader}
                      reconnect={reconnect?.get(m.id)}
                      canAnswerFirstTask={canAnswerFirstTask}
                      sideChats={messageSides.byMessage.get(m.id)}
                      onNewMessageSide={messageSides.open}
                      onPrivateFollowUp={followUp.open(m)}
                      again={again.has(m.id)}
                      quoted={m.reply_to ? messages[index.get(m.reply_to) ?? -1] : undefined}
                      onReply={onReply}
                      teamReply={teamReply}
                      onMarkUnread={markUnread}
                      onFollow={onFollow}
                      onGoTo={(id) => void goTo(id)}
                      found={found === m.id}
                      findMatch={
                        find?.ids.has(m.id) ? (activeMatch === m.id ? "active" : "match") : undefined
                      }
                    />
                  </ReplyMessage>
                )}
              </div>
            );
          })}
        </AgentMailPlacement>
        <div ref={end} className="h-px" aria-hidden />
        {foot}
      </div>
      {dialog}
      {messageSides.dialog}
      {followUp.dialog}
      {forward.dialog}
      {away && !failed && (
        <Button
          size="sm"
          icon={ArrowDown}
          className="anim-rise my-1 self-center"
          onClick={() => {
            dismiss();
            box.current?.focus({ preventScroll: true });
            v.scrollToEnd({
              behavior: reduced ? "auto" : "smooth",
            });
            resume();
          }}
        >
          {t("Latest")}
        </Button>
      )}
    </div>
  );
}
