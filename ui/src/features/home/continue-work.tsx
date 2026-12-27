import { previews } from "@/kit/privacy";
import { conversationPreview } from "@/features/chat/summary";
import { FilePenLine, MessageSquare, Users } from "lucide-react";
import type { Conversation } from "@/contracts";
import { useRecentChats } from "./recent-chats";
import { t } from "@/i18n";
import { Count, when, useStore } from "@/kit";
import { Link } from "@/shell/router";
import { useHasDraft, useDraftKey } from "@/features/chat/drafts";

/** Each row subscribes only to its own account's draft. Resuming never sends it. */
function Resume({ chat, earning }: { chat: Conversation; earning: boolean }) {
  const excerpts = useStore(previews, (p) => p.excerpts);
  const editing = useHasDraft(useDraftKey(chat.id));
  const Icon = editing ? FilePenLine : chat.kind === "group" ? Users : MessageSquare;
  return (
    <Link
      to={"/chat/" + chat.id}
      className="group flex items-center gap-3 rounded-lg px-2 py-3 hover:bg-inner"
    >
      <Icon size={17} aria-hidden className={editing ? "shrink-0 text-accent-text" : "shrink-0 text-mute"} />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate font-medium">
          {earning ? t("Your earning plan") : chat.title || t("Conversation")}
        </span>
        {editing ? (
          <span className="truncate text-sm text-fg2">
            <span className="font-medium text-accent-text">{t("Draft")}</span>
          </span>
        ) : (
          excerpts &&
          !earning &&
          chat.preview &&
          chat.preview !== chat.title && (
            <span className="truncate text-sm text-mute">{conversationPreview(chat.preview)}</span>
          )
        )}
      </span>
      {chat.unread > 0 && <Count n={chat.unread} />}
      <span className="shrink-0 text-sm text-mute">{when(chat.last_at)}</span>
    </Link>
  );
}

export function ContinueWork({ earning }: { earning?: string | null }) {
  const recent = useRecentChats();
  const chats = recent.data
    ?.filter((c) => c.state !== "archived" && (c.title || c.preview || c.active.length))
    .sort((a, b) => b.last_at - a.last_at || b.id.localeCompare(a.id))
    .slice(0, 3);
  if (!chats?.length) return null;
  return (
    <section className="order-2 min-w-0 @min-[52rem]:mb-8">
      <div className="mb-2 flex items-center justify-between">
        <h3 className="text-base font-semibold">{t("Recent chats")}</h3>
        <Link to="/chat" className="text-sm font-medium text-accent-text hover:underline">
          {t("All chats")}
        </Link>
      </div>
      <div className="-mx-2 divide-y divide-line">
        {chats.map((chat) => (
          <Resume key={chat.id} chat={chat} earning={chat.id === earning} />
        ))}
      </div>
    </section>
  );
}
