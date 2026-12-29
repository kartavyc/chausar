import { allChatsPath } from "@/features/chat/history-layout";
import { previews } from "@/kit/privacy";
import { conversationPreview } from "@/features/chat/summary";
import { FilePenLine, MessageSquare, Users } from "lucide-react";
import type { Conversation } from "@/contracts";
import { t } from "@/i18n";
import { Count, Time, useStore } from "@/kit";
import { Link } from "@/shell/router";
import { useHasDraft, useDraftKey } from "@/features/chat/drafts";

/** Each row subscribes only to its own account's draft. Resuming never sends it. */
function Resume({ chat, waiting }: { chat: Conversation; waiting: boolean }) {
  const excerpts = useStore(previews, (p) => p.excerpts);
  const editing = useHasDraft(useDraftKey(chat.id));
  const Icon = editing ? FilePenLine : chat.kind === "group" ? Users : MessageSquare;
  return (
    <Link
      to={"/chat/" + encodeURIComponent(chat.id)}
      className="group -mx-2 flex min-w-0 flex-1 items-center gap-2.5 rounded-md px-2 py-2 hover:bg-inner"
    >
      <Icon size={17} aria-hidden className={editing ? "shrink-0 text-accent-text" : "shrink-0 text-mute"} />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate font-medium">{chat.title || t("Conversation")}</span>
        {waiting ? (
          <span className="truncate text-sm font-medium text-wait-strong">
            {t("Needs you")}
            {editing && <> · {t("Draft")}</>}
          </span>
        ) : editing ? (
          <span className="truncate text-sm text-fg2">
            <span className="font-medium text-accent-text">{t("Draft")}</span>
          </span>
        ) : (
          excerpts &&
          chat.preview &&
          chat.preview !== chat.title && (
            <span className="truncate text-sm text-mute">{conversationPreview(chat.preview)}</span>
          )
        )}
      </span>
      {chat.unread > 0 && <Count n={chat.unread} />}
      <Time at={chat.last_at} className="shrink-0 text-sm text-mute" />
    </Link>
  );
}

export function ContinueWork({ chats, waiting }: { chats: Conversation[]; waiting?: Set<string> }) {
  const chat = chats[0];
  if (!chat) return null;
  return (
    <section
      aria-label={t("Recent chats")}
      className="mb-4 flex min-w-0 items-center gap-4 border-y border-line py-1"
    >
      <h3 className="sr-only">{t("Recent chats")}</h3>
      <Resume key={chat.id} chat={chat} waiting={!!waiting?.has(chat.id)} />
      <Link
        to={allChatsPath()}
        className="shrink-0 rounded py-2 text-sm font-medium text-fg2 hover:text-fg hover:underline"
      >
        {t("All chats")}
      </Link>
    </section>
  );
}
