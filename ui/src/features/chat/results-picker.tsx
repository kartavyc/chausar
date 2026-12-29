import { useInfiniteQuery } from "@tanstack/react-query";
import { ChartNoAxesColumn, FileClock, FolderOpen, MessageSquareText, Table2 } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import {
  type Conversation,
  asError,
  opQuery,
  useEngine,
  useHasAll,
  useWorkspace,
  useOp,
  useStatus,
} from "@/engine";
import { useWho } from "@/features/agents/use-agents";
import { t, tn } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, SearchField, Select, Time, Waiting, bytes, cx } from "@/kit";
import { View, ViewBody } from "@/kit/view";
import { agentAccess, useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { canOpen, openPanel } from "@/shell/panel";
import { AttachmentPreview } from "./apps";
import { FileGlyph } from "./parts";
import { nativeChart } from "./chart-data";
import { changeKind, chatItems, matchesChange, type ChangeFilter, type Result } from "./results";
import { ChangeFilters, changeDescription } from "./result-changes";
import { ResultComparison } from "./result-comparison";
import { textVersions } from "./result-versions";
import { SpecialPlot } from "./special-plot";

const batch = 40;
const shown = 60;
type Filter = "all" | Result["kind"];
const name = (item: Result) =>
  item.kind === "file" ? item.file.name : item.kind === "change" ? item.path : item.name;
function revision(item: Extract<Result, { kind: "file" }>) {
  const n = item.file.version;
  if (!bound(n) || n == null) return t("Version unknown");
  if (item.action === "save")
    return item.attached ? t("Saved and attached · Version {n}", { n }) : t("Saved version {n}", { n });
  if (item.action === "move") return t("Moved · Version {n}", { n });
  if (item.action === "copy") return t("Copied · Version {n}", { n });
  if (item.action === "restore") return t("Restored · Version {n}", { n });
  return t("Sent version {n}", { n });
}

const bound = (v?: number | null) => v != null && Number.isSafeInteger(v) && v > 0;

/** Read only while open. Page backwards from the last message, never by an
 * offset that moves under us as new replies arrive. Recheck on chat events. */
function useResults(c: Conversation) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const cursor = (before: string | null) =>
    opQuery(engine, ws, "messages.list", { conversation_id: c.id, limit: batch + 1, before }, [
      "conversations",
      "privacy",
      "devices",
      "workspaces",
      "agents",
    ]);
  const query = useInfiniteQuery({
    queryKey: ["chat-results", ws, c.id],
    meta: cursor(null).meta,
    initialPageParam: null as string | null,
    queryFn: async ({ pageParam, signal }) => {
      const messages = await cursor(pageParam).queryFn({ signal });
      const page = messages.slice(0, batch);
      return {
        items: chatItems(page, ws, c.id),
        next: messages.length > batch ? page.at(-1)?.id : undefined,
      };
    },
    getNextPageParam: (page) => page.next,
    gcTime: 0,
    enabled: c.workspace_id === ws,
  });
  const blocked =
    !!query.error &&
    (!query.isFetchNextPageError ||
      ["denied", "unauthorized", "not_found", "auth_required", "not_allowed_now"].includes(
        asError(query.error).code,
      ));
  const all = useMemo(
    () => (blocked ? [] : (query.data?.pages.flatMap((p) => p.items) ?? [])),
    [blocked, query.data],
  );
  return { query, all, failed: blocked };
}

export function ResultsPicker({ chat, close }: { chat: Conversation; close: () => void }) {
  const ws = useWorkspace().id;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const online = useStatus().state === "online";
  const can = useCan();
  if (
    !online ||
    !can("messages.list") ||
    ws !== chat.workspace_id ||
    chat.agent_access === "none" ||
    !agentAccess(me.data, chat.agent_ids, "view") ||
    !me.data ||
    me.error ||
    (me.data.workspaces && !me.data.workspaces.includes(ws))
  )
    return (
      <Dialog open title={t("Files and results")} onOpenChange={(o) => !o && close()}>
        <p role="alert">{t("Results are unavailable here. Reopen the chat to check access.")}</p>
      </Dialog>
    );
  return (
    <ChatResults
      key={JSON.stringify([chat.workspace_id, chat.id, me.data.role, me.data.device_id, me.data.agents])}
      chat={chat}
      close={close}
    />
  );
}

function ChatResults({ chat, close }: { chat: Conversation; close: () => void }) {
  const { query, all, failed } = useResults(chat);
  const [comparing, compare] = useState(false);
  const compareButton = useRef<HTMLButtonElement>(null);
  const returnTo = useRef<HTMLButtonElement>(null);
  const historyButton = useRef<HTMLButtonElement>(null);
  const backButton = useRef<HTMLButtonElement>(null);
  const [lastPreview, rememberPreview] = useState("");
  const hasReads = useHasAll(["files.read", "files.preview"]);
  const ws = useWorkspace().id;
  const [filter, setFilter] = useState<Filter>("all");
  const [agent, setAgent] = useState("");
  const [action, setAction] = useState<ChangeFilter>("all");
  const [needle, setNeedle] = useState("");
  const [limit, more] = useState(shown);
  const [picked, pick] = useState("");
  const { actor } = useWho();
  const can = useCan();
  const text = needle.trim().toLocaleLowerCase();
  const [history, setHistory] = useState<string>();
  const [historyRow, rememberRow] = useState("");
  const thread =
    history && all.some((item) => item.kind === "file" && item.file.file_id === history)
      ? history
      : undefined;
  const versions = useMemo(() => (thread ? textVersions(all, thread) : []), [all, thread]);
  const mayCompare =
    hasReads && can("messages.list") && can("files.preview") && can("files.read") && ws === chat.workspace_id;
  const repeats = useMemo(() => {
    const counts = new Map<string, number>();
    for (const item of all)
      if (item.kind === "file") {
        const id = item.file.file_id;
        counts.set(id, (counts.get(id) ?? 0) + 1);
      }
    return counts;
  }, [all]);
  const found = thread
    ? all.filter((item) => item.kind === "file" && item.file.file_id === thread)
    : all.filter(
        (item) =>
          (filter === "change"
            ? matchesChange(item, agent, action)
            : filter === "all" || filter === item.kind) &&
          (!text ||
            [
              name(item),
              actor(item.sender),
              ...(item.kind === "file" ? [item.path ?? "", item.from ?? ""] : []),
              ...("columns" in item ? item.columns : []),
            ].some((field) => field.toLocaleLowerCase().includes(text))),
      );
  const selected = all.find((item) => item.key === picked);
  // One level per dismissal, even if Escape arrives while focus is still
  // moving into a preview. Keep the callback valid across dialog renders.
  const inPreview = useRef(false);
  const back = () => {
    inPreview.current = false;
    rememberPreview(picked);
    pick("");
  };
  const leaveHistory = () => {
    setHistory(undefined);
    requestAnimationFrame(() => historyButton.current?.focus());
  };
  const dismiss = (open: boolean) => {
    if (!open) {
      if (inPreview.current) back();
      else if (thread) leaveHistory();
      else close();
    }
  };
  const source = (item: Result) => {
    close();
    go(`/chat/${encodeURIComponent(chat.id)}?message=${encodeURIComponent(item.message)}`);
  };
  const byKind = {
    all: t("All results"),
    file: t("Files"),
    change: t("File changes"),
    chart: t("Charts"),
    table: t("Tables"),
  };

  if (comparing)
    return (
      <ResultComparison
        chat={chat.id}
        versions={!failed && mayCompare ? versions : []}
        checking={query.isRefetching}
        back={() => compare(false)}
        source={source}
      />
    );
  // Swap the contents of this dialog for a chart/table instead of mounting
  // a second dismissible layer on top of the first one.
  if (!failed && selected && "view" in selected)
    return (
      <Dialog
        open
        onOpenChange={dismiss}
        title={selected.name.length > 90 ? selected.name.slice(0, 89) + "…" : selected.name}
        about={t("Snapshot from this reply")}
        width="lg"
        actions={
          <Button size="sm" onClick={() => source(selected)}>
            {t("Go to message")}
          </Button>
        }
      >
        <Snapshot item={selected} />
      </Dialog>
    );
  if (!failed && selected?.kind === "file" && bound(selected.file.version) && can("files.preview")) {
    return (
      <AttachmentPreview
        file={selected.file}
        about={revision(selected)}
        onSource={() => source(selected)}
        close={back}
        onOpenLatest={close}
      />
    );
  }
  return (
    <Dialog
      open
      title={t("Files and results")}
      onOpenAutoFocus={(event) => {
        const target = returnTo.current ?? compareButton.current;
        if (target) {
          event.preventDefault();
          target.focus();
        }
      }}
      about={chat.title ? (chat.title.length > 90 ? chat.title.slice(0, 89) + "…" : chat.title) : undefined}
      width="lg"
      onOpenChange={dismiss}
    >
      {thread ? (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="font-medium">{t("File history in this chat")}</p>
          <div className="flex flex-wrap gap-2">
            {mayCompare && versions.length >= 2 && (
              <Button
                size="sm"
                ref={compareButton}
                onClick={() => {
                  rememberPreview("");
                  compare(true);
                }}
              >
                {t("Compare versions")}
              </Button>
            )}
            <Button size="sm" ref={backButton} onClick={leaveHistory}>
              {t("Back to results")}
            </Button>
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-[minmax(0,1fr)_10rem] items-center gap-2 narrow:grid-cols-1">
          <SearchField
            className="min-w-0"
            value={needle}
            onChange={(v) => {
              setNeedle(v);
              more(shown);
            }}
            placeholder={t("Search names, columns or senders")}
            autoFocus
          />
          <Select<Filter>
            value={filter}
            label={t("Result type")}
            onChange={(v) => {
              setFilter(v);
              setAgent("");
              setAction("all");
              more(shown);
            }}
            options={(Object.keys(byKind) as Filter[]).map((value) => ({ value, label: byKind[value] }))}
          />
        </div>
      )}
      {!thread && filter === "change" && !query.isPending && !failed && (
        <ChangeFilters
          items={all}
          found={found}
          agent={agent}
          action={action}
          actor={actor}
          choose={(next, kind) => {
            setAgent(next);
            setAction(kind);
            more(shown);
          }}
        />
      )}
      {!thread && filter === "all" && !text && all.some(changeKind) && (
        <Button
          size="sm"
          className="mt-3"
          icon={FileClock}
          onClick={() => {
            setFilter("change");
            more(shown);
          }}
        >
          {t("Review file changes")}
        </Button>
      )}
      <div className="mt-3">
        {query.isPending ? (
          <Waiting />
        ) : (
          !failed && (
            <>
              {found.length ? (
                <ul className="divide-y divide-line" aria-label={t("Results in this chat")}>
                  {found.slice(0, limit).map((item) => {
                    const pin = item.kind === "file" && bound(item.file.version);
                    const detail =
                      item.kind === "file"
                        ? [revision(item), bytes(item.file.size)].join(" · ")
                        : item.kind === "change"
                          ? changeDescription(item)
                          : (item.kind === "chart" ? t("Chart") : t("Table")) +
                            " · " +
                            tn(item.count, "1 row", "{n} rows");
                    const available =
                      item.kind !== "change" && (item.kind !== "file" || (pin && can("files.preview")));
                    return (
                      <li
                        className="flex items-center gap-3 py-3 narrow:flex-wrap narrow:gap-2"
                        key={item.key}
                      >
                        <div
                          className={cx(
                            "grid size-10 shrink-0 place-items-center rounded-lg",
                            item.kind === "chart" ? "bg-accent-soft text-fg" : "bg-inner text-fg2",
                          )}
                          aria-hidden
                        >
                          {item.kind === "file" ? (
                            <FileGlyph mime={item.file.mime} />
                          ) : item.kind === "change" ? (
                            <FileClock size={18} />
                          ) : item.kind === "chart" ? (
                            <ChartNoAxesColumn size={19} />
                          ) : (
                            <Table2 size={18} />
                          )}
                        </div>
                        <div className="min-w-0 flex-1 narrow:basis-[calc(100%-3.5rem)]">
                          <p className="line-clamp-2 font-medium wrap-anywhere" title={name(item)}>
                            {name(item)}
                          </p>
                          {item.kind === "file" &&
                            item.path &&
                            (item.path !== item.file.name || item.from) && (
                              <p className="text-sm text-fg2 wrap-anywhere">
                                {item.from && (
                                  <>
                                    <bdi>{item.from}</bdi> →{" "}
                                  </>
                                )}
                                <bdi>{item.path}</bdi>
                              </p>
                            )}
                          <p className="text-sm text-mute wrap-anywhere">
                            {detail} · {actor(item.sender)} · <Time at={item.at} />
                          </p>
                        </div>
                        <div className="flex items-center gap-1 narrow:ml-12">
                          {item.kind === "file" && !thread && (repeats.get(item.file.file_id) ?? 0) > 1 && (
                            <IconButton
                              size="sm"
                              icon={FileClock}
                              ref={historyRow === item.key ? historyButton : undefined}
                              label={t("History of {file}", { file: item.file.name })}
                              onClick={() => {
                                rememberRow(item.key);
                                setHistory(item.file.file_id);
                                requestAnimationFrame(() =>
                                  (compareButton.current ?? backButton.current)?.focus(),
                                );
                              }}
                            />
                          )}
                          {available && (
                            <Button
                              size="sm"
                              ref={lastPreview === item.key ? returnTo : undefined}
                              onClick={() => {
                                inPreview.current = true;
                                pick(item.key);
                              }}
                            >
                              {item.kind === "file" ? t("Preview") : t("Explore")}
                            </Button>
                          )}
                          {item.kind === "file" && !pin && canOpen("file") && can("files.get") && (
                            <Button
                              size="sm"
                              onClick={() => {
                                close();
                                openPanel("file", item.file.file_id);
                              }}
                            >
                              {t("Open latest in Files")}
                            </Button>
                          )}
                          <IconButton
                            size="sm"
                            icon={MessageSquareText}
                            label={t("Go to message")}
                            onClick={() => source(item)}
                          />
                        </div>
                      </li>
                    );
                  })}
                </ul>
              ) : (
                <div className="flex flex-col items-center gap-2 py-7 text-center text-fg2">
                  <FolderOpen size={26} className="text-mute" aria-hidden />
                  <p>
                    {filter === "change" && !text && !agent && action === "all"
                      ? t("No file changes were recorded in the messages checked.")
                      : text || filter !== "all"
                        ? t("No matching results in the messages checked.")
                        : t("Files, charts and tables from this chat will appear here.")}
                  </p>
                </div>
              )}
              {found.length > limit ? (
                <Button size="sm" onClick={() => more(limit + shown)}>
                  {t("Show more results")}
                </Button>
              ) : (
                query.hasNextPage &&
                !query.error && (
                  <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-3 text-sm text-mute">
                    <span>{t("Earlier messages haven’t been checked yet.")}</span>
                    <Button
                      size="sm"
                      disabled={query.isFetching}
                      busy={query.isFetchingNextPage}
                      onClick={() => void query.fetchNextPage()}
                    >
                      {t("Check earlier messages")}
                    </Button>
                  </div>
                )
              )}
            </>
          )
        )}
        {query.error && (
          <ErrorNote
            error={asError(query.error)}
            onRetry={() => void (query.isFetchNextPageError ? query.fetchNextPage() : query.refetch())}
          />
        )}
      </div>
    </Dialog>
  );
}

function Snapshot({ item }: { item: Extract<Result, { kind: "chart" | "table" }> }) {
  const view = item.view;
  const explore = { expanded: true, title: item.name };
  if ("type" in view) return <ViewBody view={view} explore={explore} />;
  const native = !view.stacked && !view.horizontal && ["line", "bar", "area", "pie"].includes(view.kind);
  return (
    <>
      {view.unit && <p className="mb-2 text-sm text-mute">{view.unit}</p>}
      {native ? (
        <View spec={nativeChart(view)} explore={{ ...explore, unit: view.unit }} />
      ) : (
        <SpecialPlot chart={view} />
      )}
    </>
  );
}
