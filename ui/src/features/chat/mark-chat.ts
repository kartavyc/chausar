import { useQueryClient } from "@tanstack/react-query";
import { Mail, MailOpen } from "lucide-react";
import { useRef, useState } from "react";
import type { Conversation, Sender } from "@/contracts";
import { useCall, useHasAll, useWorkspace, asError } from "@/engine";
import { readCountsChanged } from "@/engine/read-counts";
import { usePeople } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { toast, toastError } from "@/kit";
import { useCan } from "@/shell/role";

// Explicitly mark one chat for this reader. Never advance beyond the last
// completed message checked here, even if a new reply arrives mid-request.
export function useChatMark() {
  const workspace = useWorkspace().id;
  const client = useQueryClient();
  const call = useCall();
  const can = useCan();
  const allowed =
    useHasAll(["conversations.read", "messages.list", "conversations.get"]) &&
    can("conversations.read") &&
    can("messages.list") &&
    can("conversations.get");
  const { me, mine, list, error } = usePeople();
  const incoming = (chat: Conversation, from?: Sender | null) => {
    if (from?.kind === "agent" || from?.kind === "chausar") return true;
    if (chat.kind !== "group" || !me || !from || mine(from)) return false;
    if (from.kind === "owner" || me.role === "owner") return true;
    return !error && !!list && !list.some((p) => p.device_id === from.device_id && "linked" in p && p.linked);
  };
  const working = useRef(false);
  const [busy, set] = useState(false);
  async function mark(chat: Conversation) {
    if (working.current || !allowed || chat.workspace_id !== workspace) return;
    working.current = true;
    set(true);
    try {
      const id = chat.id;
      const unread = chat.unread === 0;
      const [latest, current] = await Promise.all([
        call("messages.list", { conversation_id: id, limit: 1 }),
        call("conversations.get", { id }),
      ]);
      const last = latest[0];
      if (
        !last ||
        current.workspace_id !== workspace ||
        current.id !== id ||
        current.unread !== chat.unread ||
        current.last_at !== chat.last_at ||
        last.conversation_id !== id ||
        last.workspace_id !== workspace ||
        last.created_at > chat.last_at ||
        last.state === "writing" ||
        (unread && !incoming(current, last.sender))
      ) {
        toast(t("The latest reply changed. Check the chat again."));
        return;
      }
      await call("conversations.read", { id, message_id: last.id, unread, advance_only: !unread });
    } catch (e) {
      toastError(asError(e));
    } finally {
      readCountsChanged(client, workspace);
      working.current = false;
      set(false);
    }
  }
  return (chat: Conversation) => {
    if (!allowed || chat.workspace_id !== workspace || (!chat.unread && !incoming(chat, chat.preview_sender)))
      return;
    return {
      label: chat.unread ? t("Mark as read") : t("Mark as unread"),
      icon: chat.unread ? MailOpen : Mail,
      disabled: busy,
      onSelect: () => void mark(chat),
    };
  };
}
