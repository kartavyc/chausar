import { previews } from "@/kit/privacy";
import { conversationPreview } from "@/features/chat/summary";
import { FilePenLine, MessageSquare, Users } from "lucide-react";
import type { Conversation } from "@/contracts";
import { t } from "@/i18n";
import { Count, Time, useStore } from "@/kit";
import { Link } from "@/shell/router";
import { useHasDraft, useDraftKey } from "@/features/chat/drafts";

/** Each row subscribes only to its own account's draft. Resuming never sends it. */
function Resume({ chat, earning, waiting }: { chat: Conversation; earning: boolean; waiting: boolean }) {
  const excerpts = useStore(previews, (p) => p.excerpts);
  const editing = useHasDraft(useDraftKey(chat.id));
  const Icon = editing ? FilePenLine : chat.kind === "group" ? Users : MessageSquare;
  return (
    <Link
      to={"/chat/" + encodeURIComponent(chat.id)}
      className="group flex items-center gap-3 rounded-md px-2 py-2.5 hover:bg-inner"
    >
      <Icon size={17} aria-hidden className={editing ? "shrink-0 text-accent-text" : "shrink-0 text-mute"} />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate font-medium">
          {earning ? t("Your earning plan") : chat.title || t("Conversation")}
        </span>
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
          !earning &&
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

export function ContinueWork({
  chats,
  earning,
  waiting,
}: {
  chats: Conversation[];
  earning?: string | null;
  waiting?: Set<string>;
}) {
  if (!chats.length) return null;
  return (
    <section aria-label={t("Recent chats")} className="min-w-0">
      <div className="mb-2 flex items-center justify-between">
        <h3 className="text-base font-semibold">{t("Recent chats")}</h3>
        <Link to="/chat" className="text-sm font-medium text-accent-text hover:underline">
          {t("All chats")}
        </Link>
      </div>
      <div className="-mx-2 divide-y divide-line">
        {chats.map((chat) => (
          <Resume key={chat.id} chat={chat} earning={chat.id === earning} waiting={!!waiting?.has(chat.id)} />
        ))}
      </div>
    </section>
  );
}
