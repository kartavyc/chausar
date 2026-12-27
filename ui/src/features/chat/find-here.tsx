import { ChevronDown, ChevronUp, Search, X } from "lucide-react";
import { useId, useMemo, useRef, useState } from "react";
import { type Conversation, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, IconButton, SearchField } from "@/kit";
import { useCommands } from "@/shell/commands";
import { useMay } from "@/shell/role";

const LIMIT = 200;

export function useFindHere(conversation?: Conversation) {
  const may = useMay("messages.search");
  const has = useHas("messages.search");
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [chosen, choose] = useState<string>();
  const opener = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const bar = useId();
  const available = !!conversation && may && has;
  const query = available && open ? text.trim() : "";
  const hits = useOp(
    "messages.search",
    { query, conversation_id: conversation?.id ?? "", limit: LIMIT },
    { enabled: !!query, topics: ["privacy", "conversations"] },
  );
  const matches = useMemo(
    () => (query && !hits.error ? hits.data?.toSorted((a, b) => b.at - a.at) : undefined),
    [query, hits.data, hits.error],
  );
  const ids = useMemo(() => new Set(matches?.map((h) => h.message_id)), [matches]);
  const index = Math.max(0, matches?.findIndex((h) => h.message_id === chosen) ?? 0);
  const active = matches?.[index]?.message_id;
  return {
    available,
    open: available && open,
    bar,
    input,
    opener,
    text,
    query,
    hits,
    index,
    ids,
    active,
    show: () => {
      setOpen(true);
      input.current?.focus();
    },
    close: () => {
      setOpen(false);
      setText("");
      choose(undefined);
      opener.current?.focus();
    },
    type: (value: string) => {
      setText(value);
      choose(undefined);
    },
    step: (by: number) => {
      if (matches?.length) choose(matches[(index + by + matches.length) % matches.length]?.message_id);
    },
  };
}

export type ChatFind = ReturnType<typeof useFindHere>;

export function FindHereButton({ find }: { find: ChatFind }) {
  const shortcut = useCommands().find((c) => c.id === "chat.find")?.shortcut;
  if (!find.available) return null;
  return (
    <IconButton
      ref={find.opener}
      data-find-chat=""
      shortcut={shortcut}
      icon={Search}
      label={t("Find in this conversation")}
      aria-expanded={find.open}
      aria-controls={find.open ? find.bar : undefined}
      onClick={find.show}
    />
  );
}

export function FindHere({ find }: { find: ChatFind }) {
  const { ids, index, query, hits } = find;
  return (
    <div
      id={find.bar}
      role="search"
      aria-label={t("Find in this conversation")}
      className="flex flex-wrap items-center justify-end gap-1 border-b border-line bg-surface px-3 py-1.5"
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          find.close();
        } else if (e.target === find.input.current && ["Enter", "ArrowDown", "ArrowUp"].includes(e.key)) {
          e.preventDefault();
          find.step(e.key === "ArrowUp" || (e.key === "Enter" && e.shiftKey) ? -1 : 1);
        }
      }}
    >
      <SearchField
        ref={find.input}
        data-chat-find-input=""
        value={find.text}
        onChange={find.type}
        onKeyDown={undefined}
        placeholder={t("Words to find")}
        className="min-w-24 max-w-60 flex-1"
        autoFocus
      />
      <span role="status" className="px-1 text-xs text-fg2">
        {query &&
          (hits.isPending
            ? t("Searching")
            : hits.error
              ? null
              : ids.size
                ? t("{n} of {total} matches", {
                    n: index + 1,
                    total: ids.size === LIMIT ? `${LIMIT}+` : ids.size,
                  })
                : t("Nothing here says that."))}
      </span>
      <IconButton
        size="sm"
        icon={ChevronUp}
        label={t("Previous match")}
        disabled={ids.size < 2}
        onClick={() => find.step(-1)}
      />
      <IconButton
        size="sm"
        icon={ChevronDown}
        label={t("Next match")}
        disabled={ids.size < 2}
        onClick={() => find.step(1)}
      />
      <IconButton size="sm" icon={X} label={t("Close find")} onClick={find.close} />
      {query && hits.error && (
        <ErrorNote className="w-full" error={hits.error} onRetry={() => void hits.refetch()} />
      )}
    </div>
  );
}
