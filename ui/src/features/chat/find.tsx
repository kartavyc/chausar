/** Finding things inside one conversation: words that were said, and the messages kept pinned. */
import { useCommands } from "@/shell/commands";
import { Pin, Search } from "lucide-react";
import { useRef, useState } from "react";
import type { Conversation } from "@/engine";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Dialog, IconButton, SearchField, Time, Waiting } from "@/kit";
import { useWho } from "@/features/agents/use-agents";
import { Link } from "@/shell/router";
import { Marked } from "./conversation-list";
import { textOf } from "./parts";

const to = (c: Conversation, message: string) => `/chat/${c.id}?message=${message}`;

export function FindHere({ conversation: c }: { conversation: Conversation }) {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const [text, setText] = useState("");
  const findKey = useCommands().find((c) => c.id === "chat.find")?.shortcut;
  const who = useWho();
  const hits = useOp(
    "messages.search",
    { query: text.trim(), conversation_id: c.id, limit: 30 },
    { enabled: open && text.trim().length > 0, keep: true },
  );
  return (
    <>
      <IconButton
        ref={opener}
        data-find-chat=""
        shortcut={findKey}
        icon={Search}
        label={t("Find in this conversation")}
        onClick={() => setOpen(true)}
      />
      <Dialog open={open} onOpenChange={setOpen} title={t("Find in this conversation")} returnTo={opener}>
        <SearchField
          value={text}
          onChange={setText}
          aria-label={t("Words to find")}
          placeholder={t("Words to find")}
          autoFocus
        />
        <div className="mt-3 max-h-[60vh] overflow-y-auto">
          {!text.trim() ? null : hits.isPending && !hits.data ? (
            <Waiting />
          ) : !hits.data?.length ? (
            <p className="px-2 py-3 text-mute">{t("Nothing here says that.")}</p>
          ) : (
            <ul className="flex flex-col gap-px">
              {hits.data.map((h) => (
                <li key={h.message_id} className="relative rounded-md px-2 py-1.5 hover:bg-hover">
                  <Link
                    to={to(c, h.message_id)}
                    onClick={() => setOpen(false)}
                    className="flex gap-2 text-sm text-mute after:absolute after:inset-0"
                  >
                    <span className="min-w-0 truncate">{who.actor(h.sender)}</span>
                    <Time at={h.at} className="ml-auto shrink-0" />
                  </Link>
                  <p className="line-clamp-2">
                    <Marked text={h.snippet} />
                  </p>
                </li>
              ))}
            </ul>
          )}
        </div>
      </Dialog>
    </>
  );
}

export function PinnedHere({ conversation: c }: { conversation: Conversation }) {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const who = useWho();
  const pinned = useOp(
    "messages.list",
    { conversation_id: c.id, pinned: true, limit: 100 },
    { enabled: open, topics: ["messages"] },
  );
  return (
    <>
      <IconButton ref={opener} icon={Pin} label={t("Pinned messages")} onClick={() => setOpen(true)} />
      <Dialog open={open} onOpenChange={setOpen} title={t("Pinned messages")} returnTo={opener}>
        <div className="max-h-[60vh] overflow-y-auto">
          {!pinned.data ? (
            <Waiting />
          ) : !pinned.data.length ? (
            <p className="py-2 text-mute">{t("Nothing pinned here. Pin a message from its menu.")}</p>
          ) : (
            <ul className="flex flex-col gap-px">
              {pinned.data.map((m) => (
                <li key={m.id} className="relative rounded-md px-2 py-1.5 hover:bg-hover">
                  <Link
                    to={to(c, m.id)}
                    onClick={() => setOpen(false)}
                    className="flex gap-2 text-sm text-mute after:absolute after:inset-0"
                  >
                    <span className="min-w-0 truncate">{who.actor(m.sender)}</span>
                    <Time at={m.created_at} className="ml-auto shrink-0" />
                  </Link>
                  <p className="line-clamp-3 wrap-anywhere">{textOf(m.parts) || t("A file or a picture")}</p>
                </li>
              ))}
            </ul>
          )}
        </div>
      </Dialog>
    </>
  );
}
