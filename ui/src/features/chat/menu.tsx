import {
  Archive,
  ArchiveRestore,
  BookOpenCheck,
  CalendarClock,
  CirclePause,
  CirclePlay,
  Clock,
  Download,
  FoldVertical,
  FolderOpen,
  Database,
  ImageOff,
  PanelsTopLeft,
  GitBranch,
  ListPlus,
  LockKeyhole,
  MessageSquareDashed,
  MessageSquarePlus,
  MoreHorizontal,
  Pencil,
  Eraser,
  Pin,
  PinOff,
  Settings2,
  SquareTerminal,
  Trash2,
} from "lucide-react";
import { type FormEvent, useState } from "react";
import { type Conversation, useAction, useHas, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, IconButton, Input, Menu, type MenuItem, confirm, toast } from "@/kit";
import { agentRoot, directAgent, useAgentTerminal } from "@/features/files/agent-scope";
import { memberNoticeAgent, useMemberNoticeAccess } from "@/features/agents/member-notice-access";
import { useNarrow } from "@/shell/layout";
import { openPanel } from "@/shell/panel";
import { useWho } from "@/features/agents/use-agents";
import { useChatDownload } from "./record-download";
import { PrivateRoomChat, canOpenPrivateFromRoom, useMayOpenPrivate } from "./private-room-chat";
import { NewSideChat } from "./side-chats";
import { useSideQuestion } from "./side-question";
import { go, usePath } from "@/shell/router";
import { useCan, useConversationAccess, useOwner } from "@/shell/role";
import { useAsleep } from "@/shell/asleep";
import { useAgentWindow } from "./dock-target";
import { ResultsPicker } from "./results-picker";
import { LearningReview, useMayReview } from "./review-learning";
import { FollowUps } from "./follow-ups";
import { WaitForRoutine } from "./wait-routine";
import { NewTask } from "@/features/work/new-task";
import { useBackdropPreference } from "./backdrop";
import { MemoryService } from "./memory-service";
import { canClearChannel, channelClearPreview, ClearChannel, type ChannelClearReview } from "./clear-channel";
import { DeleteChat } from "./delete-chat";
import { ClearConversation } from "./clear-conversation";
import { isMemberChat, memberThreadOps } from "./member-memory";
import { MemberThreads } from "./member-threads";
import { useConversationLink } from "./copy-chat-link";

/** Everything that can be done to a conversation. */
export function ConversationMenu({
  conversation: c,
  showUsage,
  header,
}: {
  conversation: Conversation;
  showUsage?: () => void;
  header?: { items: MenuItem[]; full?: number; showResults: boolean };
}) {
  const narrow = useNarrow();
  const [renaming, setRenaming] = useState(false);
  const [resultsFor, setResultsFor] = useState<string>();
  const [reviewFor, setReviewFor] = useState<string>();
  const review = useMayReview(c);
  const [privateFor, choosePrivate] = useState<string>();
  const openPrivate = useAction("conversations.open_member_chat");
  const memoryService = useHas("memory.service_review");
  const clearHistory = useHas("conversations.clear");
  const resetContext = "conversations.reset_context";
  const hasReset = useHas(resetContext);
  const reset = useAction(resetContext);
  const channelReview = useHas(channelClearPreview);
  const [clearFor, setClearFor] = useState<{ id: string; workspace: string; review: ChannelClearReview }>();
  const [clearing, setClearing] = useState<string>();
  const [memoryFor, setMemoryFor] = useState<string>();
  const [newTaskFor, setNewTaskFor] = useState<string>();
  const jobs = useHas("tasks.chat_jobs");
  const [follows, setFollows] = useState(false);
  const [waitFor, setWaitFor] = useState<string>();
  const routineWait = useHas("conversations.wait_for_routine");
  const { byId, self } = useWho();
  const openAgent = useAgentWindow();
  const agent = c.agent_ids.length === 1 && c.agent_ids[0] ? byId.get(c.agent_ids[0]) : undefined;
  const { id: ws } = useWorkspace();
  const current = usePath("/chat/:id")?.id;
  const hasTerminal = useAgentTerminal();
  const owner = useOwner();
  const memberNoticeAccess = useMemberNoticeAccess();
  const { id } = c;
  const { clear: clearBackdrop } = useBackdropPreference(c);
  const update = useAction("conversations.update");
  const pause = useAction("conversations.pause");
  const resume = useAction("conversations.resume");
  const archive = useAction("conversations.archive", { onSuccess: () => toast(t("Archived")) });
  const restore = useAction("conversations.restore");
  const branch = useAction("conversations.branch", { onSuccess: (n) => go(`/chat/${n.id}`) });
  const team = c.agent_ids.flatMap((id) => byId.get(id) ?? []);
  const side = useSideQuestion(c, team);
  const [sideFor, startSide] = useState<string>();
  const create = useHas("conversations.create");
  const asleep = useAsleep();
  const mayShareMemory =
    memoryService && self === "owner" && c.kind === "direct" && !c.parent_id && !c.channel_id && !c.about;
  const available = team.filter(
    (a) => a.workspace_id === c.workspace_id && !a.hidden && a.state === "active",
  );
  const [deleting, setDeleting] = useState<{ id: string; workspace: string }>();
  const removalReview = useHas("conversations.remove_preview");
  const removal = useHas("conversations.remove");
  // Only what this device may do is offered: a viewer looks, and deleting for good is the owner's.
  const can = useCan();
  const mayDelete =
    owner && removalReview && removal && can("conversations.remove_preview") && can("conversations.remove");
  const mayClearChannel =
    clearHistory &&
    channelReview &&
    can("conversations.clear") &&
    can(channelClearPreview) &&
    canClearChannel(c);
  const previewClear = useAction(channelClearPreview);
  const access = useConversationAccess(c);
  const chats = access("chat");
  const manages = access("manage");
  const edits = chats && can("conversations.update");
  const mayDownload = !isMemberChat(c) && edits && can("messages.list") && can("conversations.get");
  const download = useChatDownload(c, mayDownload);
  const copyLink = useConversationLink(c);
  const mayOpenPrivate = useMayOpenPrivate(c);
  const [threadsFor, showThreads] = useState<string>();
  const threadSupport = useHasAll(memberThreadOps);
  const threadScope =
    mayOpenPrivate &&
    threadSupport &&
    memberThreadOps.every(can) &&
    available.length > 0 &&
    ((c.kind === "direct" && !c.channel_id) || (current === id && canOpenPrivateFromRoom(c)))
      ? JSON.stringify([ws, self, id, available.map((a) => a.id)])
      : undefined;
  if (threadsFor && threadsFor !== threadScope) showThreads(undefined);
  const roomScope =
    mayOpenPrivate && current === id && canOpenPrivateFromRoom(c) && available.length > 0
      ? JSON.stringify([ws, self, id, available.map((a) => a.id)])
      : undefined;
  if (privateFor && privateFor !== roomScope) choosePrivate(undefined);
  const mayStartSide =
    !asleep &&
    chats &&
    create &&
    can("conversations.create") &&
    can("conversations.get") &&
    can("messages.send") &&
    c.state === "open" &&
    (c.kind === "direct" || c.kind === "group") &&
    available.length > 0;
  const mayStart =
    jobs &&
    c.state === "open" &&
    (c.kind === "direct" || c.kind === "group") &&
    can("tasks.create") &&
    can("tasks.get") &&
    can("tasks.chat_jobs");
  const mayWait =
    routineWait &&
    c.kind !== "work" &&
    c.state !== "archived" &&
    can("conversations.wait_for_routine") &&
    can("routines.list");
  const results = can("messages.list") && {
    label: t("Files and results"),
    icon: FolderOpen,
    onSelect: () => setResultsFor(id),
  };
  const usage = showUsage &&
    can("conversations.context") && {
      label: t("Chat history and AI usage"),
      icon: FoldVertical,
      hint: header?.full != null ? t("{n}% full", { n: header.full }) : undefined,
      onSelect: showUsage,
    };
  const items: MenuItem[] = [
    ...(header?.items ?? []),
    header && !header.showResults && results,
    header && usage,
    header && "separator",
    ...copyLink,
    edits && { label: t("Rename"), icon: Pencil, onSelect: () => setRenaming(true) },
    edits && {
      label: c.pinned ? t("Unpin") : t("Pin"),
      icon: c.pinned ? PinOff : Pin,
      onSelect: () => update.mutate({ id, pinned: !c.pinned }),
    },
    !!openAgent &&
      c.kind === "direct" &&
      c.state === "open" &&
      !!agent &&
      !agent.hidden &&
      agent.state === "active" && {
        label: t("Open in agent window"),
        icon: PanelsTopLeft,
        onSelect: () => openAgent(agent.id, id),
      },
    !header && results,
    !!agent &&
      ((owner && can("agents.get")) || (memberNoticeAgent(agent) && memberNoticeAccess(agent.id))) && {
        label: t("Agent settings"),
        icon: Settings2,
        onSelect: () => openPanel("agent-settings", agent.id),
      },
    current === id &&
      hasTerminal &&
      !!agent &&
      directAgent(c, id, ws) === agent.id &&
      !!agentRoot(agent, agent.id, ws) && {
        label: t("Agent terminal"),
        icon: SquareTerminal,
        onSelect: () => openPanel("agent-terminal", agent.id),
      },
    mayDownload && {
      label: download.busy ? t("Cancel download") : t("Download conversation"),
      hint: download.busy ? t("Preparing conversation") : t("Messages and file names as Markdown"),
      icon: Download,
      onSelect: download.busy ? download.cancel : () => void download.start(),
    },
    "separator",
    mayOpenPrivate &&
      !isMemberChat(c) &&
      c.kind === "direct" &&
      !c.channel_id &&
      !!agent &&
      available.includes(agent) && {
        label: t("Open private chat"),
        hint: t("Keep your own memories with this agent"),
        icon: Database,
        disabled: openPrivate.isPending,
        onSelect: () => openPrivate.mutate({ id: agent.id }, { onSuccess: (chat) => go(`/chat/${chat.id}`) }),
      },
    roomScope !== undefined && {
      label: t("Open private chat"),
      hint: t("Choose an agent"),
      icon: LockKeyhole,
      onSelect: () => choosePrivate(roomScope),
    },
    threadScope !== undefined && {
      label: t("My private chats"),
      icon: LockKeyhole,
      onSelect: () => showThreads(threadScope),
    },
    mayStart &&
      !isMemberChat(c) && {
        label: t("New task"),
        icon: ListPlus,
        hint: t("Choose an agent to work in a separate chat"),
        onSelect: () => setNewTaskFor(id),
      },
    can("routines.save") &&
      can("routines.list") &&
      can("routines.get") && {
        label: t("Follow-ups in this chat"),
        icon: CalendarClock,
        onSelect: () => setFollows(true),
      },
    mayWait && {
      label: t("Wait for a routine"),
      icon: Clock,
      hint: t("See how it goes here. Its schedule stays as it is."),
      onSelect: () => setWaitFor(id),
    },
    hasReset &&
      !isMemberChat(c) &&
      can(resetContext) &&
      chats &&
      c.kind === "direct" &&
      !c.channel_id &&
      !c.routine_run_id && {
        label: t("New chat"),
        icon: MessageSquarePlus,
        onSelect: () =>
          void confirm({
            title: t("Start fresh in this chat?"),
            about: t("Earlier messages stay visible. The agent starts with fresh context."),
            action: t("New chat"),
          }).then((yes) => yes && reset.mutate({ id })),
      },
    side.enabled &&
      !isMemberChat(c) && {
        label: t("Ask something on the side"),
        icon: MessageSquareDashed,
        onSelect: () => side.open(),
      },
    mayStartSide &&
      !isMemberChat(c) && {
        label: t("New side chat"),
        icon: MessageSquarePlus,
        onSelect: () => startSide(id),
      },
    chats &&
      !isMemberChat(c) &&
      can("conversations.branch") && {
        label: t("Continue separately from here"),
        icon: GitBranch,
        onSelect: () => branch.mutate({ id }),
      },
    review &&
      !!agent && {
        label: t("Review for learning"),
        icon: BookOpenCheck,
        onSelect: () => setReviewFor(id),
      },
    mayShareMemory && {
      label: t("Memory service"),
      icon: Database,
      onSelect: () => setMemoryFor(id),
    },
    !header && usage,
    clearBackdrop && { label: t("Clear chat backdrop"), icon: ImageOff, onSelect: clearBackdrop },
    "separator",
    c.state === "paused"
      ? manages &&
        can("conversations.resume") && {
          label: t("Resume"),
          icon: CirclePlay,
          onSelect: () => resume.mutate({ id }),
        }
      : c.state === "open" &&
        manages &&
        can("conversations.pause") && {
          label: t("Pause"),
          icon: CirclePause,
          onSelect: () => pause.mutate({ id }),
        },
    c.state === "archived"
      ? manages &&
        c.channel_state !== "archived" &&
        can("conversations.restore") && {
          label: t("Open it again"),
          icon: ArchiveRestore,
          onSelect: () => restore.mutate({ id }),
        }
      : manages &&
        can("conversations.archive") && {
          label: c.active.length ? t("Archive and stop current replies") : t("Archive"),
          icon: Archive,
          onSelect: () => archive.mutate({ id }),
        },
    mayDelete && {
      label: t("Delete"),
      icon: Trash2,
      danger: true,
      onSelect: () => setDeleting({ id, workspace: ws }),
    },
    clearHistory &&
      mayShareMemory && {
        label: t("Clear conversation"),
        icon: Eraser,
        danger: true,
        onSelect: () => setClearing(id),
      },
    mayClearChannel && {
      label: t("Clear channel history"),
      icon: Eraser,
      danger: true,
      disabled: previewClear.isPending,
      onSelect: () =>
        previewClear.mutate(
          { id },
          {
            onSuccess: (review) => setClearFor({ id, workspace: ws, review }),
          },
        ),
    },
  ];
  const choices = items.filter((i) => i && i !== "separator");
  if (!choices.length) return null;
  // Keep both read-only views reachable at small widths, without a second
  // menu repeating the same choices.
  const readOnly =
    !header &&
    (!narrow || choices.length <= 1) &&
    choices.every((choice) => choice === results || choice === usage || copyLink.includes(choice));
  return (
    <>
      {readOnly &&
        copyLink.map((item) =>
          item && item !== "separator" && "label" in item && item.icon ? (
            <IconButton key={item.label} icon={item.icon} label={item.label} onClick={item.onSelect} />
          ) : null,
        )}
      {readOnly && narrow && usage && (
        <IconButton icon={usage.icon} label={usage.label} onClick={usage.onSelect} />
      )}
      {(header ? header.showResults : showUsage !== undefined || readOnly) && results && (
        <IconButton
          className={header || readOnly ? undefined : "narrow:hidden @max-[36rem]/chat:hidden"}
          icon={results.icon}
          label={results.label}
          onClick={results.onSelect}
        />
      )}
      {resultsFor === id && can("messages.list") && (
        <ResultsPicker key={id} chat={c} close={() => setResultsFor(undefined)} />
      )}
      {review && reviewFor === id && agent && (
        <LearningReview
          key={`learning-review:${id}`}
          id={id}
          agent={agent}
          close={() => setReviewFor(undefined)}
        />
      )}
      {mayShareMemory && memoryFor === id && (
        <MemoryService key={`memory-service:${id}`} id={id} close={() => setMemoryFor(undefined)} />
      )}
      {mayDelete && deleting?.id === id && deleting.workspace === ws && (
        <DeleteChat
          key={`delete-chat:${id}`}
          chat={c}
          cancel={() => setDeleting(undefined)}
          done={() => {
            setDeleting(undefined);
            if (current === id) go("/chat", { replace: true });
          }}
        />
      )}
      {clearHistory && mayShareMemory && clearing === id && (
        <ClearConversation
          key={`clear-conversation:${id}`}
          id={id}
          reviewer={review ? agent : undefined}
          close={() => setClearing(undefined)}
        />
      )}
      {mayClearChannel && clearFor?.id === id && clearFor.workspace === ws && (
        <ClearChannel
          key={`clear-channel:${id}`}
          id={id}
          initial={clearFor.review}
          close={() => setClearFor(undefined)}
        />
      )}
      {mayStart && newTaskFor === id && (
        <NewTask key={`new-task:${id}`} conversation={c} onClose={() => setNewTaskFor(undefined)} />
      )}
      {follows && <FollowUps c={c} close={() => setFollows(false)} />}
      {mayWait && waitFor === id && <WaitForRoutine chat={id} close={() => setWaitFor(undefined)} />}
      {!readOnly && (
        <Menu
          trigger={
            <IconButton
              data-conversation-menu={id}
              icon={MoreHorizontal}
              label={t("More for this conversation")}
              plainTip
            />
          }
          items={items}
        />
      )}
      {threadScope && threadsFor === threadScope && (
        <MemberThreads
          key={threadScope}
          chat={c}
          agents={available}
          beside={current !== id || c.kind === "group"}
          close={() => showThreads(undefined)}
        />
      )}
      {roomScope && privateFor === roomScope && (
        <PrivateRoomChat chat={c} agents={available} close={() => choosePrivate(undefined)} />
      )}
      {mayStartSide && sideFor === id && (
        <NewSideChat
          key={`new-side-chat:${id}`}
          chat={c}
          agents={available}
          close={() => startSide(undefined)}
        />
      )}
      {renaming && <Rename key={id} c={c} onClose={() => setRenaming(false)} />}
    </>
  );
}

function Rename({ c, onClose }: { c: Conversation; onClose: () => void }) {
  const [title, setTitle] = useState(c.title);
  const save = useAction("conversations.update", { onSuccess: onClose });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (title.trim()) save.mutate({ id: c.id, title: title.trim() });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Rename conversation")}
      width="sm"
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="rename" busy={save.isPending}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id="rename" onSubmit={submit}>
        <Field label={t("Name")} error={save.error?.message}>
          <Input autoFocus value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
      </form>
    </Dialog>
  );
}
