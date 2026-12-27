import type { LessonHint } from "@/contracts";
import { SuggestedSkill, Teach } from "./correction";
import { ChatMeeting } from "./meetings";
import { ChatConnections } from "./connect";
import { useEditTool } from "./edit-tool";
import {
  CalendarClock,
  ChevronRight,
  Copy,
  FileInput,
  Forward,
  GitBranch,
  Image,
  ImageOff,
  Info,
  MessageSquareReply,
  MoreHorizontal,
  Pencil,
  Pin,
  PinOff,
  ImagePlus,
  SendHorizontal,
  SmilePlus,
  Trash2,
  Volume2,
  VolumeX,
} from "lucide-react";
import { type ReactNode, use, lazy, memo, Suspense, useMemo, useRef, useState } from "react";
import { type Agent, type Message, type Part, useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Avatar,
  ContextMenu,
  Dialog,
  IconButton,
  Menu,
  type MenuItem,
  Status,
  Textarea,
  Time,
  Tip,
  Waiting,
  confirm,
  cx,
  toast,
} from "@/kit";
import { Logo } from "@/kit/logo";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { ReplyTint } from "@/features/agents/reply-tint";
import { agentName, cleanName } from "@/features/agents/names";
import { Face, identityColour, useAgents, usePeople } from "@/features/agents/use-agents";
import { type Transcript, useParts } from "./live";
import { Parts, textOf } from "./parts";
import { isSideResult } from "./side-result";
import { PosterOrigin } from "./visual-reply";
import type { PosterLink } from "./business-data";
import { MessageSources } from "./sources";
import { canSpeak, useSpeaking } from "./voice";
import { MessageReader } from "./reader";
import { readingSpeed } from "./voice-input";
import { useVoiceChoice } from "./voice-choices";
import { useCan, useMay, useOwner } from "@/shell/role";
import { replySource } from "./record";
import { type useChatBackdrop, backdropImages } from "./backdrop";
import { type useForwardMessage, canForward } from "./forward-message";

import { replyWords } from "@/features/content/reply-words";

const MakePost = lazy(() => import("@/features/content/from-reply"));

const QUICK = ["👍", "❤️", "🎉", "👀", "🙏"];

export type MessageProps = {
  canChat: boolean;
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
  quoted?: Message;
  onShare?: (preview: string) => void;
  onForward?: ReturnType<typeof useForwardMessage>["open"];
  onBackdrop?: ReturnType<typeof useChatBackdrop>["set"];
  onClearBackdrop?: () => void;
  onReply?: (m: Message) => void;
  onFollow?: (prompt: string) => void;
  onGoTo: (id: string) => void;
  found?: boolean;
  findMatch?: "active" | "match";
};

export const MessageRow = memo(function MessageRow(p: MessageProps) {
  const { message: m, store, agent, from, first, again, quoted, found } = p;
  const parts = useParts(store, m.id);
  const [editing, setEditing] = useState(false);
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
  const items = useMessageMenu(p, menuButton, () => setEditing(true), composePost);
  const teamPost = parts.some((p) => p.type === "team_post");
  const readerUpdate = parts.some((p) => p.type === "automated_update");
  const replies =
    useMay("messages.send") && !teamPost && !readerUpdate && !parts.some(isSideResult) && !!p.onReply;
  const mine = p.mine;
  const imported = parts.some((part) => part.type === "imported_turn");
  const name = imported ? t("Imported conversation") : agent ? agentName(agent) : (from ?? "Chausar");
  const tint =
    !imported &&
    m.sender.kind === "agent" &&
    agent?.id === m.sender.agent_id &&
    agent.workspace_id === m.workspace_id
      ? agent.chat_color
      : null;
  const human = m.sender.kind === "owner" || m.sender.kind === "person";
  const lesson =
    owner && !imported && m.sender.kind === "agent" && m.state === "complete" && !agent?.hidden
      ? p.lesson
      : undefined;
  const writing = m.state === "writing";
  const source = replySource(m);
  // What it did before it was cut off stays in sight. Only the words that were said again are folded.
  const last = parts.at(-1);
  const firstTry = again && last?.type === "text" ? last : undefined;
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
            ? { message: m, review: owner && designs ? makePost : undefined }
            : undefined
        }
      >
        <Parts
          messageId={m.id}
          requestingChat={m.sender.kind === "agent" && !imported ? m.conversation_id : undefined}
          authored={mine && human && m.state === "complete" ? m : undefined}
          visual={m.sender.kind === "agent" && m.state === "complete" && !imported}
          parts={firstTry ? parts.slice(0, -1) : parts}
        />
      </PosterOrigin>
    );
  return (
    <ContextMenu items={items}>
      <article
        id={m.id}
        data-find-match={p.findMatch}
        aria-label={mine ? t("You said") : t("{name} said", { name })}
        className={cx(
          "group/msg relative mx-auto w-full max-w-[47rem] px-6 narrow:px-4",
          first ? "pt-5" : "pt-1.5",
          found && "anim-found",
          p.findMatch === "active" && "rounded-md ring-2 ring-inset ring-accent",
        )}
      >
        {mine ? (
          <div className="flex flex-col items-end">
            {quoted && <Quoted m={quoted} onGoTo={p.onGoTo} />}
            <div
              className={cx(
                "rounded-2xl rounded-br-md bg-accent-soft px-4 py-2.5",
                editing ? "w-full" : "max-w-[85%] text-read",
              )}
            >
              {teamPost && <p className="mb-0.5 text-xs font-medium text-fg2">{t("Team post")}</p>}
              {body}
              {lesson && lesson.proposed.length > 0 && <SuggestedSkill ids={lesson.proposed} />}
            </div>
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
              {(first || source) && (
                <p className="mb-1 flex flex-wrap items-center gap-x-2 gap-y-1">
                  {first && <span className="font-semibold">{name}</span>}
                  {first && <Time at={m.created_at} className="text-xs text-mute" />}
                  {first && human && p.group ? (
                    <span className="text-xs text-fg2">
                      {teamPost ? t("Team post") : t("Asked an agent")}
                    </span>
                  ) : first && m.sender.kind === "person" ? (
                    <span className="text-xs text-mute">{t("Teammate")}</span>
                  ) : null}
                  {source && (
                    <span
                      className="max-w-full truncate rounded-md border border-line bg-surface px-1.5 py-px text-xs text-mute"
                      title={source}
                    >
                      {source}
                    </span>
                  )}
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
        {m.reactions.length > 0 && <Reactions message={m} mine={mine} self={p.self} canChat={p.canChat} />}
        {!writing && !editing && (
          <Bar mine={mine} edited={m.edited_at} id={m.id}>
            <CopyMessage text={textOf(parts)} />
            {lesson && <Teach hint={lesson} conversation={m.conversation_id} access={agent?.skills} />}
            {composePost && (
              <IconButton size="sm" icon={ImagePlus} label={t("Use in a post")} onClick={composePost} />
            )}
            {replies && (
              <IconButton
                size="sm"
                icon={MessageSquareReply}
                label={t("Reply to this")}
                onClick={() => p.onReply?.(m)}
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
              items={items}
            />
          </Bar>
        )}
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

/** Sits in the gap under the message, so nothing moves when it appears. */
function Bar({
  mine,
  edited,
  id,
  children,
}: {
  mine: boolean;
  edited?: number | null;
  id: string;
  children: ReactNode;
}) {
  return (
    <div
      className={cx(
        "flex h-7 items-center gap-0.5 text-xs text-mute",
        mine ? "justify-end" : "-ml-1.5 pl-10",
      )}
    >
      {edited && <Edits id={id} />}
      <div className="flex items-center opacity-0 focus-within:opacity-100 group-hover/msg:opacity-100 has-data-[state=open]:opacity-100 touch:opacity-100">
        {children}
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
  return (
    <IconButton
      size="sm"
      icon={Copy}
      label={t("Copy")}
      onClick={() => void navigator.clipboard.writeText(text).then(() => toast(t("Copied")))}
    />
  );
}
function Quoted({ m, onGoTo }: { m: Message; onGoTo: (id: string) => void }) {
  return (
    <button
      type="button"
      onClick={() => onGoTo(m.id)}
      className="mb-1 block max-w-[85%] truncate border-l-2 border-line-strong pl-2.5 text-left text-sm text-mute hover:text-fg"
    >
      {textOf(m.parts) || t("An earlier message")}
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

function useMessageMenu(
  {
    message: m,
    store,
    onFollow,
    onShare,
    onForward,
    onBackdrop,
    onClearBackdrop,
    agent,
    mine,
    canChat,
  }: MessageProps,
  menuButton: React.RefObject<HTMLButtonElement | null>,
  onEdit: () => void,
  onPost?: () => void,
): MenuItem[] {
  const react = useAction("messages.react");
  const pin = useAction("messages.pin");
  const remove = useAction("messages.remove");
  const branch = useAction("conversations.branch", { onSuccess: (c) => go(`/chat/${c.id}`) });
  // Only what this device may do: a viewer looks, and deleting for good is the owner's.
  const can = useCan();
  const reader = use(MessageReader);
  const reading = useSpeaking() === m.id && reader?.state.get().id === m.id;
  const voices = useVoiceChoice();
  const text = () => textOf(store.partsOf(m.id));
  const images = onBackdrop ? backdropImages(m) : [];
  return [
    canChat &&
      can("messages.react") && {
        label: t("React"),
        icon: SmilePlus,
        items: QUICK.map((emoji) => ({
          label: emoji,
          onSelect: () => react.mutate({ id: m.id, emoji }),
        })),
      },
    canChat &&
      can("messages.pin") && {
        label: m.pinned ? t("Unpin") : t("Pin"),
        icon: m.pinned ? PinOff : Pin,
        onSelect: () => pin.mutate({ id: m.id, pinned: !m.pinned }),
      },
    canSpeak &&
      reader && {
        label: reading ? t("Stop reading") : t("Read aloud"),
        icon: reading ? VolumeX : Volume2,
        onSelect: () =>
          reading
            ? reader.stop()
            : reader.start(
                m.id,
                text(),
                readingSpeed(),
                m.sender.kind === "agent" ? voices.local(m.sender.agent_id) : undefined,
              ),
      },
    canChat &&
      onShare &&
      m.state === "complete" &&
      m.sender.kind !== "chausar" &&
      (m.sender.kind !== "agent" || (agent?.state === "active" && !agent.hidden)) &&
      !m.parts.some((p) => p.type === "imported_turn" || p.type === "automated_update") && {
        label: t("Send to teammate"),
        icon: SendHorizontal,
        onSelect: () => onShare(text().slice(0, 240)),
      },
    canChat &&
      onForward &&
      canForward(m) && {
        label: t("Forward to channel"),
        icon: Forward,
        onSelect: () => onForward(m, menuButton.current),
      },
    onBackdrop &&
      images.length > 0 && {
        label: t("Use as chat backdrop"),
        icon: Image,
        ...(images.length === 1
          ? { onSelect: () => void onBackdrop(m, images[0]!) }
          : {
              items: images.map((image) => ({
                label: image.name,
                onSelect: () => void onBackdrop(m, image),
              })),
            }),
      },
    onClearBackdrop && { label: t("Clear chat backdrop"), icon: ImageOff, onSelect: onClearBackdrop },
    onPost && { label: t("Use in a post"), icon: ImagePlus, onSelect: onPost },
    mine &&
      canChat &&
      can("messages.edit") &&
      !m.parts.some((p) => p.type === "team_post") && { label: t("Edit"), icon: Pencil, onSelect: onEdit },
    "separator",
    mine &&
      m.state === "complete" &&
      onFollow !== undefined &&
      m.parts.every((part) => part.type === "text") &&
      Boolean(text().trim()) &&
      can("routines.save") && {
        label: t("Schedule a follow-up"),
        icon: CalendarClock,
        onSelect: () => onFollow(text()),
      },
    canChat &&
      can("conversations.branch") && {
        label: t("Continue separately from here"),
        icon: GitBranch,
        onSelect: () => branch.mutate({ id: m.conversation_id, message_id: m.id }),
      },
    Boolean(m.run_id) && {
      label: t("How this was made"),
      icon: Info,
      onSelect: () => openPanel("run", m.run_id ?? ""),
    },
    "separator",
    can("messages.remove") && {
      label: t("Delete"),
      icon: Trash2,
      danger: true,
      onSelect: () =>
        void confirm({
          title: t("Delete this message?"),
          about: t("It goes for good. What was done because of it stays done."),
          action: t("Delete"),
          danger: true,
        }).then((yes) => yes && remove.mutate({ id: m.id })),
    },
  ];
}
