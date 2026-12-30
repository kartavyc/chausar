/** The messages kept pinned in one conversation. */
import { useInfiniteQuery } from "@tanstack/react-query";
import { Pin } from "lucide-react";
import { useRef, useState } from "react";
import { type Conversation, asError, opQuery, useEngine, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Time, Waiting } from "@/kit";
import { messageAuthor } from "./message-author";
import { useWho } from "@/features/agents/use-agents";
import { Link, usePlace } from "@/shell/router";
import { useMay } from "@/shell/role";
import { ChatToolButton } from "./tool-button";
import { textOf } from "./parts";

const to = (c: Conversation, message: string) => `/chat/${c.id}?message=${encodeURIComponent(message)}`;

export function PinnedHere({
  conversation: c,
  revisit,
}: {
  conversation: Conversation;
  revisit: () => void;
}) {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const canRead = useMay("messages.list");
  if (!canRead) return null;
  return (
    <>
      <ChatToolButton ref={opener} icon={Pin} label={t("Pinned messages")} onClick={() => setOpen(true)} />
      <Dialog open={open} onOpenChange={setOpen} title={t("Pinned messages")} returnTo={opener}>
        {open && <Pins conversation={c} close={() => setOpen(false)} revisit={revisit} />}
      </Dialog>
    </>
  );
}

function Pins({
  conversation: c,
  close,
  revisit,
}: {
  conversation: Conversation;
  close: () => void;
  revisit: () => void;
}) {
  const who = useWho({ showDevice: false });
  const engine = useEngine();
  const ws = useWorkspace().id;
  const { path, query } = usePlace();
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
      <p className="pb-2 text-sm text-mute">{t("You can pin up to 20 messages in this conversation.")}</p>
      {pins.isPending ? (
        <Waiting />
      ) : pins.isError && !pins.isFetchNextPageError ? null : !entries.length ? (
        <p className="py-2 text-mute">{t("Nothing pinned here. Pin a message from its menu.")}</p>
      ) : (
        <ul className="flex flex-col gap-px">
          {entries.map((m) => (
            <li key={m.id}>
              <Link
                to={to(c, m.id)}
                onClick={(event) => {
                  if (
                    event.defaultPrevented ||
                    event.metaKey ||
                    event.ctrlKey ||
                    event.shiftKey ||
                    event.button
                  )
                    return;
                  close();
                  if (path === `/chat/${c.id}` && query.get("message") === m.id) {
                    event.preventDefault();
                    revisit();
                  }
                }}
                className="block rounded-md px-2 py-1.5 hover:bg-hover focus-visible:outline-2 focus-visible:outline-focus"
              >
                <span className="flex gap-2 text-sm text-mute">
                  <span className="min-w-0 truncate">{messageAuthor(m, who.actor)}</span>
                  <Time at={m.created_at} className="ml-auto shrink-0" />
                </span>
                <span dir="auto" className="line-clamp-3 wrap-anywhere">
                  {textOf(m.parts) || t("A file or a picture")}
                </span>
              </Link>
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
