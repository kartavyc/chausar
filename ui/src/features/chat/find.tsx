/** Finding things inside one conversation: words that were said, and the messages kept pinned. */
import { useCommands } from "@/shell/commands";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Pin, Search } from "lucide-react";
import { useRef, useState } from "react";
import { type Conversation, asError, opQuery, useEngine, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, SearchField, Time, Waiting } from "@/kit";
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
  return (
    <>
      <IconButton ref={opener} icon={Pin} label={t("Pinned messages")} onClick={() => setOpen(true)} />
      <Dialog open={open} onOpenChange={setOpen} title={t("Pinned messages")} returnTo={opener}>
        {open && <Pins conversation={c} close={() => setOpen(false)} />}
      </Dialog>
    </>
  );
}

function Pins({ conversation: c, close }: { conversation: Conversation; close: () => void }) {
  const who = useWho();
  const engine = useEngine();
  const ws = useWorkspace().id;
  const size = 100;
  const list = (before: string | null) =>
    opQuery(engine, ws, "messages.list", { conversation_id: c.id, pinned: true, limit: size + 1, before }, [
      "messages",
      "privacy",
    ]);
  const pins = useInfiniteQuery({
    queryKey: ["pinned-messages", ws, c.id],
    meta: list(null).meta,
    initialPageParam: null as string | null,
    queryFn: async ({ pageParam, signal }) => {
      const rows = await list(pageParam).queryFn({ signal });
      return { entries: rows.slice(0, size), before: rows.length > size ? rows[size - 1]?.id : undefined };
    },
    getNextPageParam: (page) => page.before,
    gcTime: 0,
    enabled: c.workspace_id === ws,
  });
  const entries = pins.data?.pages.flatMap((page) => page.entries) ?? [];
  return (
    <div className="max-h-[60vh] overflow-y-auto">
      {pins.isPending ? (
        <Waiting />
      ) : pins.isError && !pins.isFetchNextPageError ? null : !entries.length ? (
        <p className="py-2 text-mute">{t("Nothing pinned here. Pin a message from its menu.")}</p>
      ) : (
        <ul className="flex flex-col gap-px">
          {entries.map((m) => (
            <li key={m.id} className="relative rounded-md px-2 py-1.5 hover:bg-hover">
              <Link
                to={to(c, m.id)}
                onClick={close}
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
      {pins.error ? (
        <ErrorNote
          error={asError(pins.error)}
          onRetry={() => void (pins.isFetchNextPageError ? pins.fetchNextPage() : pins.refetch())}
        />
      ) : pins.hasNextPage ? (
        <Button
          size="sm"
          busy={pins.isFetchingNextPage}
          disabled={pins.isFetching}
          onClick={() => void pins.fetchNextPage()}
        >
          {t("Show older pins")}
        </Button>
      ) : null}
    </div>
  );
}
