import { TeamAnswer } from "@/features/inbox/team-help";
import type { LessonHint, McpServer } from "@/contracts";
import { SuggestedSkill, Teach } from "./correction";
import { ChatMeeting } from "./meetings";
import { ChatConnections } from "./connect";
import { McpReconnectCard } from "./mcp-reconnect";
import { useEditTool } from "./edit-tool";
import {
  BookOpenCheck,
  ChevronRight,
  Copy,
  FileInput,
  MessageSquareReply,
  MoreHorizontal,
  ImagePlus,
} from "lucide-react";
import { type ReactNode, lazy, memo, Suspense, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { type Agent, type Message, type Part, useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Avatar,
  ContextMenu,
  Dialog,
  IconButton,
  Menu,
  Status,
  Textarea,
  Time,
  Tip,
  Waiting,
  cx,
} from "@/kit";
import { Logo } from "@/kit/logo";
import { ReplyTint } from "@/features/agents/reply-tint";
import { agentName, cleanName } from "@/features/agents/names";
import { Face, identityColour, useAgents, usePeople } from "@/features/agents/use-agents";
import { type Transcript, useParts } from "./live";
import { questionScope } from "./question-draft";
import { Parts, textOf } from "./parts";
import { laterReply } from "./tool-progress";
import { isSideResult } from "./side-result";
import { PosterOrigin } from "./visual-reply";
import type { PosterLink } from "./business-data";
import { MessageSources } from "./sources";
import { useMay, useOwner } from "@/shell/role";
import { teamReplyable } from "./team-post-draft";
import { replySource } from "./record";
import { recordReplyBlocks } from "./record-markdown";
import { parseReplyForm } from "./reply-blocks";
import type { useChatBackdrop } from "./backdrop";
import type { useForwardMessage } from "./forward-message";
import { copyMessage, useMessageMenu, useMessageMenuGesture } from "./message-menu";
import { MessageSideLinks, type SavedMessageSide } from "./message-side";
import { useChatPreference } from "./chat-preferences";
import { QuoteMessageAction, SentQuote } from "./message-quotes";
import { messageQuotes, quoteKey } from "./message-quote-range";
import { useMemberChatTint } from "./member-colours";

import { replyWords } from "@/features/content/reply-words";

const MakePost = lazy(() => import("@/features/content/from-reply"));

export type MessageProps = {
  providerLabels: ReadonlyMap<string, string>;
  canChat: boolean;
  reactionReader?: string;
  reconnect?: McpServer[];
  canAnswerFirstTask?: boolean;
  lesson?: LessonHint;
  mine: boolean;
  group: boolean;
  self?: string | null;
  message: Message;
  store: Transcript;
  agent?: Agent;
  /** The name of whoever else said it, when it was not an agent. */
  from?: string;
  /** Starts a run of messages by the same sender: show who it is. */
  first: boolean;
  /** It was cut off, and a later message has the whole answer. */
  again?: boolean;
  /** False when this writer no longer has a working turn in the conversation. */
  liveRun?: boolean;
  quoted?: Message;
  onShare?: (preview: string) => void;
  onForward?: ReturnType<typeof useForwardMessage>["open"];
  onBackdrop?: ReturnType<typeof useChatBackdrop>["set"];
  onClearBackdrop?: () => void;
  onReply?: (m: Message) => void;
  teamReply?: boolean;
  onMarkUnread?: (id: string) => void;
  onFollow?: (prompt: string) => void;
  sideChats?: SavedMessageSide[];
  onNewMessageSide?: (message: Message) => void;
  onPrivateFollowUp?: (opener: HTMLElement | null) => void;
  onGoTo: (id: string) => void;
  found?: boolean;
  findMatch?: "active" | "match";
};

export const MessageRow = memo(function MessageRow(p: MessageProps) {
  const { message: m, store, agent, from, first, again, quoted, found } = p;
  const parts = useParts(store, m.id);
  const compact = useChatPreference("actions").value === "compact";
  const showSteps = useChatPreference("showSteps").value === "expanded";
  const [editing, setEditing] = useState(false);
  const [teaching, setTeaching] = useState(false);
  const [post, makePost] = useState<false | true | PosterLink>(false);
  const owner = useOwner();
  const designs = useHasAll([
    "messages.get",
    "content.design_preview",
    "content.design_from_template",
    "content.project_get",
  ]);
  const allowPost = useMemo(() => owner && designs && Boolean(replyWords(m)), [owner, designs, m]);
  const composePost = allowPost ? () => makePost(true) : undefined;
  const menuButton = useRef<HTMLButtonElement>(null);
  const teamPost = parts.some((p) => p.type === "team_post");
  const readerUpdate = parts.some((p) => p.type === "automated_update");
  const mayAsk = useMay("messages.send");
  const mayRead = useMay("messages.get");
  const replies =
    !!p.onReply &&
    !parts.some(isSideResult) &&
    (p.teamReply ? teamReplyable(m) : mayAsk && !teamPost && !readerUpdate);
  const { items, dialog } = useMessageMenu(p, menuButton, replies, () => setEditing(true), composePost);
  const { allowOpen, ...gesture } = useMessageMenuGesture();
  const mine = p.mine;
  const imported = parts.some((part) => part.type === "imported_turn");
  const memberTint = useMemberChatTint(m.sender, m.workspace_id);
  const name = imported ? t("Imported conversation") : agent ? agentName(agent) : (from ?? "Chausar");
  let tint = imported ? undefined : memberTint;
  if (
    !imported &&
    m.sender.kind === "agent" &&
    agent?.id === m.sender.agent_id &&
    agent.workspace_id === m.workspace_id
  )
    tint = agent.chat_color ?? undefined;
  const human = m.sender.kind === "owner" || m.sender.kind === "person";
  const lesson =
    owner && !imported && m.sender.kind === "agent" && m.state === "complete" && !agent?.hidden
      ? p.lesson
      : undefined;
  const menuItems =
    compact && lesson
      ? [{ label: t("Teach a correction"), icon: BookOpenCheck, onSelect: () => setTeaching(true) }, ...items]
      : items;
  const writing = m.state === "writing";
  const next = useSyncExternalStore(store.subscribe, () => laterReply(m, store.getList()));
  const source = replySource(m, p.providerLabels);
  // What it did before it was cut off stays in sight. Only the words that were said again are folded.
  const last = parts.at(-1);
  const firstTry =
    again &&
    last?.type === "text" &&
    next?.state === "complete" &&
    textOf(next.parts).includes(last.text.trim())
      ? last
      : undefined;
  if (parts.some(({ type }) => String(type) === "context_reset")) {
    return (
      <p
        id={m.id}
        className="mx-auto my-5 flex w-full max-w-[47rem] items-center gap-3 px-6 text-xs text-fg2"
      >
        <span aria-hidden className="h-px flex-1 bg-line" />
        {t("New chat started here")}
        <span aria-hidden className="h-px flex-1 bg-line" />
      </p>
    );
  }
  const body =
    editing && mine && p.canChat ? (
      <EditMessage message={m} onClose={() => setEditing(false)} />
    ) : (
      <PosterOrigin
        value={
          m.sender.kind === "agent" && m.state === "complete" && !imported
            ? {
                message: m,
                review: owner && designs ? makePost : undefined,
                replyTo: replies && !p.teamReply && mayRead ? m.id : undefined,
              }
            : undefined
        }
      >
        {messageQuotes(parts).map((quote, index) => (
          <SentQuote
            key={`${quoteKey(quote)}:${index}`}
            quote={quote}
            chat={m.conversation_id}
            goTo={p.onGoTo}
          />
        ))}
        <Parts
          messageId={m.id}
          systemChat={m.sender.kind === "chausar" && !imported ? m.conversation_id : undefined}
          requestingChat={m.sender.kind === "agent" && !imported ? m.conversation_id : undefined}
          reactionScope={
            p.reactionReader && m.sender.kind === "agent" && m.run_id && !imported
              ? questionScope(p.reactionReader, m)
              : undefined
          }
          firstTaskAgent={
            p.canAnswerFirstTask && agent?.state === "active" && !agent.hidden ? agent.id : undefined
          }
          showSteps={showSteps && m.sender.kind === "agent" && !imported}
          activityMessage={m.sender.kind === "agent" && !imported ? m : undefined}
          liveRun={!next && p.liveRun !== false}
          earlierReply={!!next}
          finding={p.findMatch === "active"}
          reconnect={p.reconnect}
          authored={mine && human && m.state === "complete" ? m : undefined}
          visual={m.sender.kind === "agent" && m.state === "complete" && !imported}
          parts={firstTry ? parts.slice(0, -1) : parts}
        />
        {p.reconnect?.map((server) => (
          <McpReconnectCard key={server.id} server={server} />
        ))}
      </PosterOrigin>
    );
  return (
    <ContextMenu keepMounted items={writing || editing ? [] : menuItems} allowOpen={allowOpen}>
      <article
        {...gesture}
        id={m.id}
        data-find-match={p.findMatch}
        aria-label={mine ? t("You said") : t("{name} said", { name })}
        className={cx(
          "group/message relative mx-auto w-full max-w-[47rem] px-6 narrow:px-4",
          // The touch menu offers Select text so a hold can open it from the message body.
          !writing && !editing && "touch:select-none",
          first ? "pt-5" : "pt-1.5",
          found && "anim-found",
          p.findMatch === "active" && "rounded-md ring-2 ring-inset ring-accent",
        )}
      >
        {mine ? (
          <div className="flex flex-col items-end">
            {quoted && <Quoted m={quoted} onGoTo={p.onGoTo} />}
            <ReplyTint
              color={!editing ? tint : undefined}
              className={editing ? "w-full" : "min-w-0 max-w-[85%] text-read narrow:max-w-[94%]"}
              fallback="rounded-xl rounded-br-sm bg-accent-soft px-4 py-2.5 narrow:px-3"
            >
              {teamPost && <p className="mb-0.5 text-xs font-medium text-fg2">{t("Team post")}</p>}
              {body}
              {lesson && lesson.proposed.length > 0 && <SuggestedSkill ids={lesson.proposed} />}
            </ReplyTint>
            {!editing && !imported && !teamPost && (
              <>
                <ChatConnections sent text={textOf(parts)} />
                {owner && m.sender.kind === "owner" && m.state === "complete" && (
                  <ChatMeeting text={textOf(parts)} />
                )}
              </>
            )}
          </div>
        ) : (
          <div className="flex gap-3">
            <span className="w-7 shrink-0 pt-0.5">
              {first &&
                (imported ? (
                  <span className="grid size-7 place-items-center rounded-lg bg-hover text-fg2">
                    <FileInput size={16} aria-hidden />
                  </span>
                ) : human ? (
                  <Avatar name={from || "?"} color={identityColour(from || "?")} size={28} />
                ) : m.sender.kind === "chausar" ? (
                  <Logo size={28} />
                ) : (
                  <Face agent={agent} />
                ))}
            </span>
            <div className="min-w-0 flex-1">
              {first && (
                <p className="mb-1.5 flex min-h-6 flex-wrap items-center gap-x-2 gap-y-1">
                  <bdi className="font-semibold wrap-anywhere">{name}</bdi>
                  <Time at={m.created_at} className="text-xs text-mute" />
                  {human && p.group ? (
                    <span className="text-xs text-fg2">
                      {teamPost ? t("Team post") : t("Asked an agent")}
                    </span>
                  ) : m.sender.kind === "person" ? (
                    <span className="text-xs text-mute">{t("Teammate")}</span>
                  ) : null}
                </p>
              )}
              {quoted && <Quoted m={quoted} onGoTo={p.onGoTo} />}
              <ReplyTint color={tint}>{body}</ReplyTint>
              {lesson && lesson.proposed.length > 0 && <SuggestedSkill ids={lesson.proposed} />}
              {!editing && !imported && <MessageSources message={m} />}
              {m.state === "stopped" && <Status tone="quiet">{t("Stopped here")}</Status>}
              {firstTry && <FirstTry text={firstTry} finding={p.findMatch === "active"} />}
              {m.state === "failed" && !firstTry && !parts.some((x) => x.type === "error") && (
                <Status tone="quiet">{t("Cut off here")}</Status>
              )}
            </div>
          </div>
        )}
        {teamPost && <TeamAnswer message={m} />}
        {!!p.sideChats?.length && <MessageSideLinks sides={p.sideChats} mine={mine} />}
        {m.reactions.length > 0 && <Reactions message={m} mine={mine} self={p.self} canChat={p.canChat} />}
        {!writing && !editing && (
          <Bar mine={mine} edited={m.edited_at} id={m.id} source={source}>
            {!compact && (
              <>
                <CopyMessage text={textOf(parts)} />
                {composePost && (
                  <IconButton size="sm" icon={ImagePlus} label={t("Use in a post")} onClick={composePost} />
                )}
              </>
            )}
            {replies && (!compact || p.teamReply) && (
              <IconButton
                size="sm"
                icon={MessageSquareReply}
                label={t("Reply to this")}
                onClick={() => p.onReply?.(m)}
              />
            )}
            {!teamPost && !readerUpdate && <QuoteMessageAction message={m} />}
            {lesson && (
              <Teach
                hint={lesson}
                conversation={m.conversation_id}
                access={agent?.skills}
                open={teaching}
                setOpen={setTeaching}
                compact={compact}
                returnTo={menuButton}
              />
            )}
            <Menu
              trigger={
                <IconButton
                  ref={menuButton}
                  size="sm"
                  icon={MoreHorizontal}
                  label={t("More for this message")}
                  plainTip
                />
              }
              items={menuItems}
            />
          </Bar>
        )}
        {dialog}
        {post && (post === true ? allowPost : owner && designs) && (
          <Suspense fallback={<Waiting />}>
            <MakePost message={m} poster={post === true ? undefined : post} onClose={() => makePost(false)} />
          </Suspense>
        )}
      </article>
    </ContextMenu>
  );
});

function FirstTry({ text, finding }: { text: Part; finding: boolean }) {
  const [expanded, setOpen] = useState(false);
  const open = expanded || finding;
  return (
    <>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!expanded)}
        disabled={finding}
        className="-ml-1.5 flex items-center gap-2 rounded-md px-1.5 py-1 text-mute hover:bg-hover hover:text-fg"
      >
        <ChevronRight size={15} className={cx("transition-transform", open && "rotate-90")} aria-hidden />
        {t("Cut off, then written again")}
      </button>
      {open && <Parts parts={[text]} />}
    </>
  );
}

function Bar({
  mine,
  edited,
  id,
  source,
  children,
}: {
  mine: boolean;
  edited?: number | null;
  id: string;
  source: string;
  children: ReactNode;
}) {
  return (
    <div
      className={cx(
        "mt-1 flex min-h-7 flex-wrap items-center gap-0.5 text-xs text-mute",
        mine ? "justify-end" : "-ml-1.5 pl-10",
      )}
    >
      {edited && <Edits id={id} />}
      <div className="flex min-w-0 max-w-full flex-wrap items-center gap-x-0.5 opacity-0 group-focus-within/message:opacity-100 group-hover/message:opacity-100 motion-safe:transition-opacity touch:opacity-100">
        {children}
        {source && (
          <bdi title={source} className="max-w-full truncate px-1.5 text-xs text-fg2">
            {source}
          </bdi>
        )}
      </div>
    </div>
  );
}
/** "Edited", which opens what it said before each change. */
function Edits({ id }: { id: string }) {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const before = useOp("messages.history", { id }, { enabled: open });
  return (
    <>
      <button
        ref={opener}
        type="button"
        className="rounded-sm px-1.5 underline-offset-2 hover:underline"
        onClick={() => setOpen(true)}
      >
        {t("Edited")}
      </button>
      <Dialog open={open} onOpenChange={setOpen} title={t("Before it was edited")} returnTo={opener}>
        {!before.data ? (
          <Waiting />
        ) : (
          <ol className="flex flex-col gap-3">
            {before.data.map((e) => (
              <li key={e.at}>
                <p className="text-sm text-mute">
                  <Time at={e.at} />
                </p>
                <p className="whitespace-pre-wrap wrap-anywhere">{e.text}</p>
              </li>
            ))}
          </ol>
        )}
      </Dialog>
    </>
  );
}

function CopyMessage({ text }: { text: string }) {
  return text.trim() ? (
    <IconButton size="sm" icon={Copy} label={t("Copy")} onClick={() => void copyMessage(text)} />
  ) : null;
}
function Quoted({ m, onGoTo }: { m: Message; onGoTo: (id: string) => void }) {
  // The jump still opens the original message. Only a complete, validated
  // form on its own has a title in place of a JSON preview.
  const part = m.parts.length === 1 ? m.parts[0] : undefined;
  const blocks =
    m.sender.kind === "agent" && m.state === "complete" && part?.type === "text"
      ? recordReplyBlocks(part.text)
      : [];
  const block = blocks.length === 1 ? blocks[0] : undefined;
  const form = typeof block === "object" && block.kind === "form" ? parseReplyForm(block.source) : undefined;
  return (
    <button
      type="button"
      onClick={() => onGoTo(m.id)}
      className="mb-1 block max-w-[85%] truncate border-l-2 border-line-strong pl-2.5 text-left text-sm text-mute hover:text-fg"
    >
      {form ? t("Form · {label}", { label: form.title }) : textOf(m.parts) || t("An earlier message")}
    </button>
  );
}

function Reactions({
  message: m,
  mine,
  self,
  canChat,
}: {
  message: Message;
  mine: boolean;
  self?: string | null;
  canChat: boolean;
}) {
  const react = useAction("messages.react");
  const mayReact = useMay("messages.react");
  const may = canChat && mayReact;
  const { byId } = useAgents();
  const { list } = usePeople();
  const name = (id: string) => {
    if (id === self) return t("You");
    if (id === "owner") return t("Workspace owner");
    const agent = byId.get(id);
    if (agent) return agentName(agent.hidden ? undefined : agent, { always: true });
    return cleanName(list?.find((person) => person.device_id === id)?.name) || t("Teammate");
  };
  return (
    <div className={cx("mt-1.5 flex flex-wrap gap-1.5", mine ? "justify-end" : "pl-10")}>
      {m.reactions.map((r) => {
        const own = !!self && r.by.includes(self);
        const names = r.by.map(name).join(", ");
        const hint = may ? names + " · " + (own ? t("Take back") : t("Add yours")) : names;
        return (
          <Tip key={r.emoji} text={hint}>
            <button
              type="button"
              aria-pressed={own}
              aria-label={`${r.emoji} ${r.by.length} · ${names}`}
              disabled={!may || react.isPending}
              onClick={() => react.mutate({ id: m.id, emoji: r.emoji, remove: own })}
              className={cx(
                "nums flex h-6 max-w-full items-center gap-1 rounded-md border px-1.5 text-sm",
                own ? "border-accent/40 bg-accent-soft" : "border-line hover:bg-hover",
              )}
            >
              {r.emoji} {r.by.length > 1 && r.by.length}
              <span className="max-w-44 truncate text-xs text-fg2">{names}</span>
            </button>
          </Tip>
        );
      })}
    </div>
  );
}

function EditMessage({ message: m, onClose }: { message: Message; onClose: () => void }) {
  const edit = useAction("messages.edit", { onSuccess: onClose });
  const tool = useEditTool(m);
  const [text, setText] = useState(() => textOf(m.parts));
  const save = (rerun: boolean) =>
    !edit.isPending && (!rerun || tool.ready) && text.trim()
      ? edit.mutate({ id: m.id, text: text.trim(), rerun })
      : undefined;
  return (
    <div className="flex flex-col gap-2 py-1">
      {tool.notice}
      <Textarea
        autoFocus
        aria-label={t("Edit message")}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") onClose();
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            save(true);
          }
        }}
      />
      <div className="flex flex-wrap justify-end gap-2">
        <Button size="sm" kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
        <Button size="sm" kind="plain" busy={edit.isPending} onClick={() => save(false)}>
          {t("Save")}
        </Button>
        <Button
          size="sm"
          kind="primary"
          disabled={!tool.ready}
          busy={edit.isPending}
          onClick={() => save(true)}
        >
          {t("Save and answer again")}
        </Button>
      </div>
    </div>
  );
}
