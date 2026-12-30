/** One conversation: what was said, what is happening, what waits in line, and where to write. */
import { Discussions } from "./discussions";
import { TeamPostComposer, type TeamPostHandle, useTeamPost } from "./team-post";
import { useDraftWriter } from "./draft-writer";
import { InitialChat } from "./initial";
import { Activity, CircleAlert } from "lucide-react";
import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useDesktopDrop } from "./desktop-drop";
import { acceptsFileDrop } from "@/features/files/dropped";
import { type Conversation, type Message, useAction, useCall, useCurrentServer, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Tip, cost, count, cx, toast, useShortcut } from "@/kit";
import { useAgents, usePeople } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { LookOnly } from "@/shell/look-only";
import { useConversationAccess, useMay } from "@/shell/role";
import { useAsleep } from "@/shell/asleep";
import { useRecentAgentFocus } from "@/shell/desktop-recent-agents";
import { ChatModel } from "./chat-model";
import { sendDraft } from "./send";
import { useChannelRouting } from "./channel-routing";
import { Composer, type ComposerHandle } from "./composer";
import { useRunStep, useTranscript } from "./live";
import { Queue } from "./queue";
import { MessageReader, ReadingBar, useReader } from "./reader";
import { TranscriptView, type TranscriptHandle } from "./transcript";
import { openPanel } from "@/shell/panel";
import { EditRoutine } from "@/features/routines/edit";
import { ChatHelpers } from "./helpers";
import { SideChats } from "./side-chats";
import { isMemberChat } from "./member-memory";
import { isMessageSide, MessageSideSource } from "./message-side";
import { FollowUpSource } from "./private-room-chat";
import { ChatJobs } from "./jobs";
import { WorkingLine } from "./working-line";
import { Audience, SingleRecipient } from "./audience";
import { SkillTarget } from "./use-here";
import { AddQuote } from "./apps";
import { FormAnswers } from "./form-answer";
import { draftStore } from "./drafts";
import { type ChatFind, FindHere } from "./find-here";
import { ThreadCartButton, ThreadCartScope } from "./thread-cart";
import { useBrowserHandoffs } from "./browser-handoff";
import { DecisionChat } from "./decision-chat";
import { MemberChatColours } from "./member-colours";

export function ConversationView({
  conversation: c,
  goTo,
  pinVisit,
  find,
  beside,
  docked,
}: {
  conversation: Conversation;
  /** A message to show, from search or a pin. */
  goTo?: string | null;
  pinVisit?: number;
  find?: ChatFind;
  /** In the side panel, where the main conversation keeps its keys. */
  beside?: boolean;
  docked?: boolean;
}) {
  const data = useTranscript(c.id);
  const speech = useReader(c.id);
  const { byId } = useAgents();
  const steps = useRunStep(c.id);
  const call = useCall();
  const server = useCurrentServer();
  const person = useOp("people.me", {});
  const { mine } = usePeople();
  const stop = useAction("runs.stop", { quiet: true });
  const access = useConversationAccess(c);
  const mayWrite = useMay("messages.send");
  const chats = access("chat");
  const writable = mayWrite && chats;
  const privateSide = isMessageSide(c) || isMemberChat(c);
  const writer = useDraftWriter(c.id, writable && c.state !== "archived");
  const writes = writer.owns;
  const mayStop = useMay("runs.stop");
  const asleep = useAsleep();
  const handoffs = useBrowserHandoffs({
    chat: c.id,
    writes,
    beside,
    enabled: !docked && !asleep && c.state === "open" && c.channel_state !== "archived",
  });
  const mode = useTeamPost(c, writer.area, asleep);
  const ask = writes && !mode.active;
  const canQuote = ask && !privateSide && c.state !== "archived";
  const [follow, setFollow] = useState<{ prompt: string; conversation_id: string; agent_id?: string } | null>(
    null,
  );
  const pendingReply = useRef<string | null>(null);
  const view = useRef<TranscriptHandle>(null);
  const composer = useRef<ComposerHandle>(null);
  useRecentAgentFocus(c, composer, ask && !beside && !docked);
  const teamComposer = useRef<TeamPostHandle>(null);
  const routing = useChannelRouting(c, () => view.current?.toEnd());
  const here = c.agent_ids.flatMap((id) => byId.get(id) ?? []);
  const only = here.length === 1 ? here[0] : undefined;
  const canStop = mayStop && chats && c.active.length > 0;
  const working = !asleep && c.state === "open" && c.active.some((r) => r.state === "working");
  // A slow request only ties up the work it names. A newer reply can still be stopped.
  const pending = stop.isPending ? stop.variables.expected_run_ids : null;
  const stopping = pending?.length === c.active.length && c.active.every((run) => pending.includes(run.id));
  const stopAll = () => {
    if (canStop && !stopping)
      stop.mutate({ conversation_id: c.id, expected_run_ids: c.active.map((run) => run.id) });
  };
  useShortcut("mod+.", stopAll, canStop && !beside);

  const last = data.messages.length > 0;
  // A pending reader has a temporary transcript. A jump started there would
  // request the same page again when the real reader's store is mounted.
  const jumpReady = !!data.reader && (last || data.latest.data?.length === 0);
  const reader = data.reader;
  useEffect(() => {
    if (!goTo || !jumpReady) return;
    const jump = new AbortController();
    void view.current?.goTo(goTo, { signal: jump.signal });
    return () => jump.abort();
  }, [goTo, jumpReady, pinVisit, reader]);
  const { take } = writer;
  useEffect(() => {
    if (writes && !mode.source.get().team && pendingReply.current)
      composer.current?.replyTo(pendingReply.current);
    if (writes || writer.state !== "waiting") pendingReply.current = null;
  }, [writes, writer.state, mode.source]);
  const onReply = useCallback(
    (m: Message) => {
      if (mode.source.get().team !== mode.active) return;
      if (mode.active) {
        teamComposer.current?.replyTo(m);
        return;
      }
      if (writes) composer.current?.replyTo(m.id);
      else {
        pendingReply.current = m.id;
        take();
      }
    },
    [mode.source, mode.active, writes, take],
  );
  const dropTarget = () => {
    if (mode.source.get().team !== mode.active) return null;
    return mode.active ? teamComposer.current : composer.current;
  };
  const drop = useDrop((files) => dropTarget()?.add(files));
  const zone = useDesktopDrop(dropTarget);
  const dropHere = !privateSide && writes && (ask || (mode.active && mode.ready));
  const recent = c.state === "open" && !asleep && !c.active.length && (
    <RecentWork
      chat={c}
      receipt={!!beside || !!docked}
      draft={ask ? () => composer.current?.continuation() : undefined}
    />
  );

  const pane = (
    <div
      ref={speech.pane}
      data-decision-chat={c.id}
      data-drop-zone={dropHere ? zone : undefined}
      className="relative flex h-full min-h-0 flex-col"
      {...(dropHere ? drop.on : {})}
    >
      {!beside && !docked && !isMemberChat(c) && c.kind !== "work" && <SideChats chat={c} />}
      {isMessageSide(c) && <MessageSideSource chat={c} />}
      {isMemberChat(c) && <FollowUpSource chat={c} />}
      <Discussions chat={c} />
      <ThreadCartButton />
      {find?.open && <FindHere find={find} />}
      {!beside &&
        !asleep &&
        !isMemberChat(c) &&
        c.state !== "archived" &&
        (c.kind === "group" || c.kind === "direct") && (
          <ChatJobs
            key={"jobs:" + c.id}
            chat={c}
            quote={ask && c.state === "open" ? (text) => composer.current?.quote(text) : undefined}
          />
        )}
      {isMemberChat(c) && !last && data.latest.data && !goTo ? (
        <p className="m-auto max-w-sm px-6 text-center text-sm text-fg2">
          {t(
            "This private chat accepts text only. Add memories below for this agent to use in your replies.",
          )}
        </p>
      ) : last || !data.latest.data || goTo ? (
        <MessageReader value={speech.owned}>
          <SkillTarget
            value={
              writes &&
              c.state === "open" &&
              !asleep &&
              only &&
              c.agent_ids.length === 1 &&
              c.kind !== "group"
                ? { agent: only, area: writer.area, focus: () => composer.current?.focus() }
                : null
            }
          >
            <AddQuote
              value={canQuote ? (words, target) => composer.current?.quote(words, target) ?? false : null}
            >
              <FormAnswers
                value={canQuote ? { draft: draftStore(mode.key), messages: data.messages, mine } : null}
              >
                <TranscriptView
                  key={data.reader}
                  conversation={c}
                  beside={Boolean(beside)}
                  jump={Boolean(goTo)}
                  find={find}
                  data={data}
                  handoffs={handoffs.items}
                  canChat={chats}
                  canAnswerFirstTask={
                    writable &&
                    !asleep &&
                    c.state === "open" &&
                    c.kind === "direct" &&
                    c.about?.type === "first_task"
                  }
                  onReply={!writable || (mode.active && (!writes || !mode.ready)) ? undefined : onReply}
                  teamReply={mode.active}
                  ref={view}
                  onFollow={
                    c.state === "open" && ask && !asleep && !privateSide
                      ? (prompt) =>
                          setFollow({
                            prompt,
                            conversation_id: c.id,
                            agent_id: c.agent_ids[0],
                          })
                      : undefined
                  }
                />
              </FormAnswers>
            </AddQuote>
          </SkillTarget>
        </MessageReader>
      ) : (
        <InitialChat
          conversation={c}
          composer={composer}
          area={writer.area}
          docked={docked}
          writable={ask && !asleep}
          beside={beside}
        />
      )}
      {!beside && <ChatHelpers key={"helpers:" + c.id} conversation={c} />}
      <WorkingLine conversation={c} asleep={asleep} steps={steps} messages={data.messages} />
      <div className="mx-auto w-full max-w-[47rem] px-6 pb-4 narrow:px-3 narrow:pb-[calc(0.75rem+env(safe-area-inset-bottom))]">
        {c.kind === "work" && !beside && !docked && !asleep && c.state === "open" && (
          <Suspense fallback={null}>
            <ChatReport key={c.id} chat={c} />
          </Suspense>
        )}
        <ReadingBar key={speech.owned.scope} source={speech} messages={data.messages} />
        {handoffs.cards}
        <Queue
          key={c.id}
          chat={c}
          messages={data.messages}
          enabled={writes && !stopping && !asleep && c.state === "open"}
        />
        <Standing conversation={c} />
        {stop.error && stop.variables.conversation_id === c.id && (
          <ErrorNote
            error={stop.error}
            action={
              <Button size="sm" onClick={() => stop.reset()}>
                {t("Dismiss")}
              </Button>
            }
          />
        )}
        {(!writes || c.state === "archived") && (
          <div className="@container flex min-w-0 flex-wrap items-center gap-x-1 pb-1">
            {isMemberChat(c) ? t("Private chat") : <Audience />}
            <ChatModel conversation={c} team={here} readOnly />
            {recent}
          </div>
        )}
        {c.state !== "archived" && !writable && <LookOnly />}
        {c.state !== "archived" && writable && !writes && (
          <div className="flex flex-wrap items-center gap-2 rounded-xl border border-line bg-surface p-3">
            <p role="status" className="min-w-[12rem] flex-1 text-sm text-fg2">
              {writer.state === "unavailable"
                ? t("Reopen the chat to edit your draft.")
                : writer.state === "busy"
                  ? t(
                      "Finish the send, recording or other action in the other window first. Local attachments stay there.",
                    )
                  : t("Your draft is open in another window.")}
            </p>
            {canStop && (
              <Button size="sm" busy={stopping} onClick={stopAll}>
                {t("Stop")}
              </Button>
            )}
            {writer.state !== "unavailable" && (
              <Button size="sm" onClick={writer.take}>
                {t("Continue writing here")}
              </Button>
            )}
          </div>
        )}
        {writer.separate && writes && (
          <p className="pb-1 text-xs text-fg2">{t("Drafts stay separate in this window.")}</p>
        )}
        {c.state !== "archived" && writes && mode.choice}
        {c.state !== "archived" && writes && mode.active && (
          <TeamPostComposer
            key={mode.key}
            ref={teamComposer}
            mode={mode}
            chat={c}
            onSent={() => view.current?.toEnd()}
            onStop={canStop ? stopAll : undefined}
            stopping={stopping}
          />
        )}
        {c.state !== "archived" && ask && (
          <Composer
            onModeBusy={mode.choice ? mode.setBusy : undefined}
            ref={composer}
            draftKey={writer.area}
            conversationId={c.id}
            recent={recent}
            messages={!beside && !asleep && !goTo ? data.messages : undefined}
            conversation={c}
            placeholder={
              only
                ? t("Message {name}", { name: agentName(only) })
                : privateSide
                  ? t("Message")
                  : here[0]
                    ? t("Message {name} or @mention another agent", { name: agentName(here[0]) })
                    : t("Message everyone here")
            }
            team={here}
            working={working}
            steers={!privateSide && (only?.steer ?? true)}
            onStop={canStop ? stopAll : undefined}
            stopping={stopping}
            autoFocus
            onRoute={asleep || stopping || privateSide ? undefined : routing.start}
            onSend={async (d, attempt) => {
              const sent = await sendDraft(call, c, d, {
                ...attempt,
                server,
                person: person.error ? undefined : person.data,
              });
              if (sent?.delivery === "steered" && sent.reason)
                toast(t("This reply could not take the message. It was saved for the next turn."));
              view.current?.toEnd();
            }}
          />
        )}
      </div>
      {routing.dialog}
      {follow?.conversation_id === c.id && (
        <EditRoutine
          followUp={follow}
          onClose={() => setFollow(null)}
          onSaved={(id) => {
            setFollow(null);
            openPanel("routine", id);
          }}
        />
      )}
      {drop.over && (
        <div className="anim-fade pointer-events-none absolute inset-2 z-20 grid place-items-center rounded-lg border-2 border-dashed border-accent bg-bg/90 text-lg font-medium">
          {t("Drop to attach")}
        </div>
      )}
    </div>
  );
  return (
    <ThreadCartScope
      key={JSON.stringify([data.reader, c.id])}
      conversation={c.id}
      canChat={chats}
      showSource={(id) => void view.current?.goTo(id)}
    >
      <DecisionChat value={c}>
        <MemberChatColours>
          <SingleRecipient value={c.kind !== "group" && c.agent_ids.length === 1}>{pane}</SingleRecipient>
        </MemberChatColours>
      </DecisionChat>
    </ThreadCartScope>
  );
}

const ChatReport = lazy(() => import("@/features/dashboards/report-chat"));

/** The latest attempt can have ended without a visible reply, including at a usage limit. */
function RecentWork({ chat, receipt, draft }: { chat: Conversation; receipt: boolean; draft?: () => void }) {
  const id = chat.id;
  const may = useMay("runs.list");
  const work = useOp(
    "runs.list",
    { conversation_id: id, limit: 1 },
    { enabled: may, topics: ["messages", "runs"] },
  );
  const inspect = useMay("runs.get");
  const latest = may && !work.error ? work.data?.[0] : undefined;
  const run =
    latest?.workspace_id === chat.workspace_id && latest.conversation_id === id ? latest : undefined;
  const { byId } = useAgents();
  const check = inspect && run?.state === "done" && !!byId.get(run.agent_id)?.finish_check;
  const result = useOp(
    "runs.get",
    { id: run?.id ?? "" },
    {
      enabled: check,
      topics: ["agents", "messages", "runs"],
    },
  );
  if (!inspect || !run || !["stopped", "failed", "over_budget", "done"].includes(run.state)) return null;
  if (
    check &&
    !result.error &&
    result.data?.id === run.id &&
    result.data.conversation_id === id &&
    result.data.workspace_id === chat.workspace_id &&
    result.data.finish_review
  ) {
    return (
      <Button
        kind="ghost"
        size="sm"
        icon={CircleAlert}
        className="max-w-full px-1.5! text-xs! text-wait-strong!"
        onClick={() => openPanel("run", run.id)}
      >
        {t("Review the reply")}
      </Button>
    );
  }
  if (!receipt && run.state === "done") return null;
  const used = (run.used.input_tokens ?? 0) + (run.used.output_tokens ?? 0);
  const label =
    run.state === "failed"
      ? t("Reply interrupted")
      : run.state === "over_budget"
        ? t("Work reached its limit")
        : run.state === "stopped"
          ? t("Work stopped")
          : t("Last reply");
  const usage = [
    used && tn(used, "{n} token", "{n} tokens", { n: count(used) }),
    run.used.cost_micros && cost(run.used.cost_micros),
  ]
    .filter(Boolean)
    .join(" · ");
  const detail = [label, agentName(byId.get(run.agent_id)), usage].filter(Boolean).join(" · ");
  // A finished reply only needs a receipt. Problems always keep their explanation and action.
  if (run.state === "done") {
    return (
      <Tip text={detail}>
        <Button
          kind="ghost"
          size="sm"
          icon={Activity}
          aria-label={detail}
          className="max-w-full px-1.5! text-xs! font-normal!"
          onClick={() => openPanel("run", run.id)}
        >
          <span className="hidden truncate @min-[40rem]:inline">{label}</span>
          {!!run.used.cost_micros && <span>{cost(run.used.cost_micros)}</span>}
        </Button>
      </Tip>
    );
  }
  return (
    <div className="flex basis-full flex-wrap items-center gap-2 pb-1 text-sm text-fg2">
      <button
        type="button"
        className="min-w-0 wrap-anywhere rounded-md py-1 text-left hover:underline"
        onClick={() => openPanel("run", run.id)}
      >
        {detail}
      </button>
      {run.state === "stopped" && draft && (
        <Button size="sm" onClick={draft}>
          {t("Draft a continuation")}
        </Button>
      )}
      {(run.state === "failed" || run.state === "over_budget") && (
        <Button size="sm" onClick={() => openPanel("run", run.id)}>
          {run.state === "over_budget" ? t("Review limits") : t("Review interrupted work")}
        </Button>
      )}
    </div>
  );
}

/** Paused or put away: say so, and how to carry on. */
function Standing({ conversation: c }: { conversation: Conversation }) {
  const resume = useAction("conversations.resume");
  const restore = useAction("conversations.restore");
  const mayResume = useMay("conversations.resume");
  const mayRestore = useMay("conversations.restore");
  const queue = useOp(
    "messages.queue",
    { conversation_id: c.id },
    {
      enabled: c.state === "archived" && c.queued > 0,
      topics: ["queued_messages", "conversations", "runs"],
    },
  );
  if (c.state === "open") return null;
  const away = c.state === "archived";
  return (
    <div className={cx("flex items-center gap-3 px-1 text-fg2", away ? "py-2" : "pb-2")}>
      <p className="min-w-0 flex-1">
        {c.channel_state === "archived"
          ? t("Open the main chat again first.")
          : away
            ? t("This conversation is archived.")
            : isMessageSide(c) || isMemberChat(c)
              ? t("This chat is paused. Resume it before sending.")
              : t("Paused. What you write waits in line.")}
        {away && queue.data?.some((m) => m.state === "waiting") && (
          <> {t("Opening it again will release queued messages.")}</>
        )}
      </p>
      {c.channel_state !== "archived" && (away ? mayRestore : mayResume) && (
        <Button
          size="sm"
          busy={resume.isPending || restore.isPending}
          onClick={() => (away ? restore : resume).mutate({ id: c.id })}
        >
          {away ? t("Open it again") : t("Resume")}
        </Button>
      )}
    </div>
  );
}

export function useDrop(add: (f: Iterable<File>) => void) {
  const [over, setOver] = useState(false);
  const depth = useRef(0);
  const hasFiles = (e: React.DragEvent) => e.dataTransfer.types.includes("Files");
  const latest = useRef(add);
  useLayoutEffect(() => {
    latest.current = add;
  });
  const on = useMemo(
    () => ({
      onDragEnter: (e: React.DragEvent) => {
        if (!hasFiles(e)) return;
        depth.current++;
        setOver(true);
      },
      onDragLeave: (e: React.DragEvent) => {
        if (!hasFiles(e)) return;
        if (--depth.current <= 0) setOver(false);
      },
      onDragOver: (e: React.DragEvent) => hasFiles(e) && e.preventDefault(),
      onDrop: (e: React.DragEvent) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        depth.current = 0;
        setOver(false);
        if (acceptsFileDrop(e)) latest.current(e.dataTransfer.files);
      },
    }),
    [],
  );
  return { over, on };
}
