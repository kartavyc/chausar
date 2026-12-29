import { use, useRef, useState, type MouseEvent, type PointerEvent, type RefObject } from "react";
import {
  CalendarClock,
  Copy,
  Forward,
  GitBranch,
  Image,
  ImageOff,
  ImagePlus,
  Info,
  LockKeyhole,
  Mail,
  MessageSquareReply,
  Pencil,
  Pin,
  PinOff,
  SendHorizontal,
  SmilePlus,
  TextCursor,
  Trash2,
  Volume2,
  VolumeX,
} from "lucide-react";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Textarea, preserveMovedFocus, toast, type MenuItem } from "@/kit";
import { runTarget } from "./run-selection";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { useCan, useOwner } from "@/shell/role";
import { backdropImages } from "./backdrop";
import { canForward } from "./forward-message";
import type { MessageProps } from "./message";
import { textOf } from "./parts";
import { MessageReader } from "./reader";
import { canSpeak, useSpeaking } from "./voice";
import { useVoiceChoice } from "./voice-choices";
import { readingSpeed } from "./voice-input";

const QUICK = ["👍", "❤️", "🎉", "👀", "🙏"];

export async function copyMessage(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast(t("Copied"));
  } catch {
    toast(t("Could not copy the message."));
  }
}

function wantsNativeMenu(target: EventTarget | null) {
  return (
    Boolean(window.getSelection()?.toString()) ||
    (target instanceof Element &&
      !!target.closest("a[href], input, textarea, select, [contenteditable=true]"))
  );
}

export function useMessageMenuGesture() {
  const touch = useRef<{ eligible: boolean; opened: boolean } | null>(null);
  return {
    onPointerDownCapture(event: PointerEvent<HTMLElement>) {
      touch.current =
        event.pointerType === "touch" || event.pointerType === "pen"
          ? { eligible: event.isPrimary && !wantsNativeMenu(event.target), opened: false }
          : null;
    },
    onContextMenuCapture(event: MouseEvent<HTMLElement>) {
      if (wantsNativeMenu(event.target)) event.stopPropagation();
    },
    allowOpen() {
      if (wantsNativeMenu(null)) return false;
      const press = touch.current;
      if (!press) return true;
      if (!press.eligible) return false;
      press.opened = true;
      return true;
    },
    onMouseDownCapture(event: MouseEvent<HTMLElement>) {
      // A touch release can synthesize a mouse press before the click. Letting it focus
      // the original attachment dismisses the menu that just took focus.
      if (touch.current?.opened && event.button === 0) event.preventDefault();
    },
    onClickCapture(event: MouseEvent<HTMLElement>) {
      // The release of a hold must not also open a picture or run a button under the finger.
      if (touch.current?.opened && event.detail > 0) {
        touch.current = null;
        event.preventDefault();
        event.stopPropagation();
      }
    },
  };
}

export function useMessageMenu(
  {
    message: m,
    store,
    onFollow,
    onShare,
    onForward,
    onBackdrop,
    onClearBackdrop,
    onReply,
    onMarkUnread,
    onNewMessageSide,
    onPrivateFollowUp,
    agent,
    mine,
    canChat,
  }: MessageProps,
  menuButton: RefObject<HTMLButtonElement | null>,
  replies: boolean,
  onEdit: () => void,
  onPost?: () => void,
) {
  const [selecting, setSelecting] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const cancelDelete = useRef<HTMLButtonElement>(null);
  const selection = useRef<HTMLTextAreaElement>(null);
  const react = useAction("messages.react");
  const pin = useAction("messages.pin", {
    onSuccess: (saved) => toast(saved.pinned ? t("Message pinned.") : t("Message unpinned.")),
  });
  const remove = useAction("messages.remove", {
    onSuccess: () => {
      store.erase(m.id);
      setDeleting(false);
    },
  });
  const hasRemove = useHas("messages.remove");
  const branch = useAction("conversations.branch", { onSuccess: (c) => go(`/chat/${c.id}`) });
  const can = useCan();
  const runReader = useHas("runs.get");
  const owner = useOwner();
  const reader = use(MessageReader);
  const reading = useSpeaking() === m.id && reader?.state.get().id === m.id;
  const voices = useVoiceChoice();
  const text = () => textOf(store.partsOf(m.id));
  const images = onBackdrop ? backdropImages(m) : [];
  const hasText = Boolean(text().trim());
  const mayDelete =
    hasRemove &&
    can("messages.remove") &&
    (owner || (canChat && mine && m.sender.kind === "person")) &&
    m.state !== "writing" &&
    !m.parts.some((part) => part.type === "context_reset");
  if (deleting && !mayDelete) setDeleting(false);
  const items: MenuItem[] = [
    canChat &&
      can("messages.react") && {
        label: t("React"),
        icon: SmilePlus,
        items: QUICK.map((emoji) => ({
          label: emoji,
          onSelect: () => react.mutate({ id: m.id, emoji }),
        })),
      },
    replies && onReply && { label: t("Reply"), icon: MessageSquareReply, onSelect: () => onReply(m) },
    hasText && { label: t("Copy message"), icon: Copy, onSelect: () => void copyMessage(text()) },
    hasText && { label: t("Select text"), icon: TextCursor, onSelect: () => setSelecting(text()) },
    !mine &&
      m.state === "complete" &&
      onMarkUnread && {
        label: t("Mark as unread"),
        icon: Mail,
        onSelect: () => onMarkUnread(m.id),
      },
    canChat &&
      can("messages.pin") && {
        label: m.pinned ? t("Unpin") : t("Pin"),
        icon: m.pinned ? PinOff : Pin,
        disabled: pin.isPending,
        onSelect: () => pin.mutate({ id: m.id, pinned: !m.pinned }),
      },
    canSpeak &&
      hasText &&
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
    onNewMessageSide &&
      m.state === "complete" &&
      m.sender.kind !== "chausar" &&
      !m.parts.some((p) => p.type === "automated_update") && {
        label: t("Start a private side chat"),
        icon: GitBranch,
        onSelect: () => onNewMessageSide(m),
      },
    onPrivateFollowUp && {
      label: t("Follow up privately"),
      icon: LockKeyhole,
      onSelect: () => onPrivateFollowUp(menuButton.current),
    },
    !!m.run_id &&
      runReader &&
      can("runs.get") && {
        label: t("How this was made"),
        icon: Info,
        onSelect: () => openPanel("run", runTarget(m)!),
      },
    "separator",
    mayDelete && {
      label: t("Delete"),
      icon: Trash2,
      danger: true,
      disabled: remove.isPending,
      onSelect: () => setDeleting(true),
    },
  ];
  const dialog = (
    <>
      {selecting !== null && (
        <Dialog
          open
          onOpenChange={(open) => !open && setSelecting(null)}
          title={t("Select text")}
          returnTo={menuButton}
          onCloseAutoFocus={preserveMovedFocus}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            selection.current?.focus();
          }}
          actions={<Button onClick={() => setSelecting(null)}>{t("Cancel")}</Button>}
        >
          <Textarea
            ref={selection}
            aria-label={t("Message text")}
            className="w-full"
            value={selecting}
            readOnly
          />
        </Dialog>
      )}
      {deleting && mayDelete && (
        <Dialog
          open
          onOpenChange={(open) => !open && !remove.isPending && setDeleting(false)}
          title={t("Delete this message?")}
          about={t("The message and any private side chats started from it will be deleted.")}
          returnTo={menuButton}
          onCloseAutoFocus={preserveMovedFocus}
          width="sm"
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            cancelDelete.current?.focus();
          }}
          actions={
            <>
              <Button ref={cancelDelete} disabled={remove.isPending} onClick={() => setDeleting(false)}>
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                className="bg-fail! text-bg! hover:brightness-95"
                busy={remove.isPending}
                onClick={() => !remove.isPending && remove.mutate({ id: m.id })}
              >
                {t("Delete")}
              </Button>
            </>
          }
        />
      )}
    </>
  );
  return { items, dialog };
}
