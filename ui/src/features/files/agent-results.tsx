import { useInfiniteQuery } from "@tanstack/react-query";
import { BarChart3, FileText, FolderOpen, MessageSquareText, Table2 } from "lucide-react";
import { useState } from "react";
import {
  type Input as OpInput,
  asError,
  opQuery,
  useEngine,
  useEvents,
  useHas,
  useOp,
  useWorkspace,
} from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  Field,
  Input,
  Page,
  SearchField,
  Select,
  Time,
  Waiting,
  bytes,
} from "@/kit";
import { useCan, useMay } from "@/shell/role";
import { Link } from "@/shell/router";
import { agentResultInput, emptyResultFilters, type ResultFilters } from "./agent-result-filters";
import { type AgentArtifact, ArtifactPreview } from "./agent-result-preview";

const op = "files.agent_results";
const topics = ["messages", "conversations", "agents", "devices", "privacy", "workspaces", "files"];

function resultSelection(item: AgentArtifact) {
  return JSON.stringify([item.key, item.name, item.target]);
}

export default function AgentResultsScreen() {
  const workspace = useWorkspace().id;
  const supported = useHas(op);
  const allowed = useMay(op);
  return (
    <Page title={t("Agent results")} width="wide" up={{ to: "/files", label: t("Files") }}>
      {supported && allowed ? (
        <AgentResults key={workspace} />
      ) : (
        <Empty icon={FolderOpen} title={t("Agent results are unavailable here.")} />
      )}
    </Page>
  );
}

function AgentResults() {
  const workspace = useWorkspace().id;
  const mayListAgents = useMay("agents.list");
  const agents = useOp("agents.list", { include_archived: true }, { enabled: mayListAgents, topics });
  const options =
    mayListAgents && !agents.error
      ? (agents.data ?? []).filter((agent) => agent.workspace_id === workspace && !agent.hidden)
      : [];
  const [filters, setFilters] = useState(emptyResultFilters);
  const input = agentResultInput(filters);
  const filtered = Boolean(filters.query.trim() || filters.agent || filters.from || filters.through);
  const set = (key: keyof ResultFilters, value: string) =>
    setFilters((current) => ({ ...current, [key]: value }));
  return (
    <>
      <fieldset className="mb-5">
        <legend className="sr-only">{t("Filter agent results")}</legend>
        <div className="grid items-end gap-3 sm:grid-cols-2 lg:grid-cols-[2fr_1.2fr_1fr_1fr]">
          <SearchField
            placeholder={t("Search result names")}
            value={filters.query}
            onChange={(value) => set("query", value)}
            maxLength={240}
          />
          {mayListAgents && (
            <Field label={t("Agent")}>
              <Select
                value={filters.agent || "all"}
                onChange={(value) => set("agent", value === "all" ? "" : value)}
                options={[
                  { value: "all", label: t("All agents") },
                  ...(filters.agent && !options.some((agent) => agent.id === filters.agent)
                    ? [{ value: filters.agent, label: t("Agent unavailable"), disabled: true }]
                    : []),
                  ...options.map((agent) => ({ value: agent.id, label: agentName(agent) })),
                ]}
              />
            </Field>
          )}
          <Field label={t("Created from")}>
            <Input
              type="date"
              value={filters.from}
              max={filters.through || undefined}
              onChange={(event) => set("from", event.target.value)}
            />
          </Field>
          <Field label={t("Created through")}>
            <Input
              type="date"
              value={filters.through}
              min={filters.from || undefined}
              onChange={(event) => set("through", event.target.value)}
            />
          </Field>
        </div>
        {!input && (
          <p role="alert" className="mt-2 text-sm text-fail">
            {t("Choose valid dates in order.")}
          </p>
        )}
        <div className="mt-2 flex min-h-7 flex-wrap items-center justify-between gap-2">
          <p className="text-sm text-mute">{t("Dates use this device’s time zone.")}</p>
          {filtered && (
            <Button size="sm" kind="ghost" onClick={() => setFilters(emptyResultFilters)}>
              {t("Clear filters")}
            </Button>
          )}
        </div>
        {mayListAgents && agents.error && (
          <ErrorNote error={agents.error} onRetry={() => void agents.refetch()} />
        )}
      </fieldset>
      {input && <ResultsList key={JSON.stringify(input)} input={input} filtered={filtered} />}
    </>
  );
}

function ResultsList({ input, filtered }: { input: OpInput<typeof op>; filtered: boolean }) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const can = useCan();
  const mayPreview = useHas("files.agent_result") && can("files.agent_result");
  const mayReadSource = useHas("messages.get") && can("messages.get");
  const mayOpenChat = useHas("conversations.get") && can("conversations.get");
  const [selected, select] = useState<AgentArtifact>();
  const [revision, setRevision] = useState(0);
  useEvents((event) => {
    const invalidated =
      event.topic === "devices" ||
      (event.workspace_id === workspace &&
        (["privacy", "workspaces"].includes(event.topic) ||
          (["messages", "conversations", "files", "agents"].includes(event.topic) &&
            event.kind === "deleted")));
    if (invalidated) {
      select(undefined);
      setRevision((value) => value + 1);
    } else if (
      event.workspace_id === workspace &&
      selected &&
      ((event.topic === "messages" && event.entity_id === selected.message_id) ||
        (event.topic === "conversations" && event.entity_id === selected.conversation_id) ||
        (event.topic === "agents" && event.entity_id === selected.agent_id) ||
        (event.topic === "files" &&
          selected.target.kind === "file" &&
          event.entity_id === selected.target.id))
    ) {
      select(undefined);
    }
  });
  const options = opQuery(engine, workspace, op, input, topics);
  const results = useInfiniteQuery({
    queryKey: [...options.queryKey, revision],
    meta: options.meta,
    initialPageParam: null as string | null,
    queryFn: ({ pageParam: cursor, signal }) =>
      opQuery(engine, workspace, op, { ...input, cursor }, topics).queryFn({ signal }),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
    refetchOnMount: "always",
    gcTime: 0,
  });
  const error = results.error && asError(results.error);
  const denied = error && ["not_found", "denied", "unauthorized"].includes(error.code);
  if (error && (denied || !results.isFetchNextPageError))
    return <ErrorNote error={error} onRetry={() => void results.refetch()} />;
  if (results.isPending || results.isRefetching) return <Waiting />;

  const items = results.data?.pages.flatMap((page) => page.items) ?? [];
  const active = selected && items.find((item) => resultSelection(item) === resultSelection(selected));
  if (!items.length)
    return (
      <Empty
        icon={FolderOpen}
        title={filtered ? t("No results match these filters.") : t("No agent results yet")}
      >
        {!filtered && t("Files, charts and tables from agent replies will appear here.")}
      </Empty>
    );
  return (
    <>
      <ul aria-label={t("Agent results")} className="divide-y divide-line">
        {items.map((item) => {
          const kind = item.target.kind;
          const Icon = kind === "file" ? FileText : kind === "chart" ? BarChart3 : Table2;
          const name = cleanText(item.name) || t("Untitled result");
          const type = kind === "file" ? bytes(item.target.size) : kind === "chart" ? t("Chart") : t("Table");
          return (
            <li key={item.key} className="flex flex-wrap items-start gap-x-3 gap-y-2 py-3">
              <Icon size={18} className="mt-0.5 shrink-0 text-mute" aria-hidden />
              <div className="min-w-0 flex-1 basis-56">
                <p className="font-medium wrap-anywhere">
                  <bdi>{name}</bdi>
                </p>
                <p className="text-sm text-fg2 wrap-anywhere">
                  <bdi>{agentName({ name: item.agent_name, lead: item.agent_lead })}</bdi>
                  {" · "}
                  {type}
                  {" · "}
                  <Time at={item.created_at} />
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                {mayPreview && (
                  <Button
                    size="sm"
                    aria-label={t("Open result {name}", { name })}
                    onClick={() => select(item)}
                  >
                    {t("Open result")}
                  </Button>
                )}
                {mayReadSource && mayOpenChat && <SourceLink item={item} />}
              </div>
            </li>
          );
        })}
      </ul>
      {results.error && <ErrorNote error={results.error} onRetry={() => void results.fetchNextPage()} />}
      {results.hasNextPage && !results.error && (
        <Button
          size="sm"
          className="mt-3"
          busy={results.isFetchingNextPage}
          onClick={() => void results.fetchNextPage()}
        >
          {t("Load more results")}
        </Button>
      )}
      {active && mayPreview && (
        <ArtifactPreview
          key={resultSelection(active)}
          item={active}
          close={() => select(undefined)}
          sourceLink={mayReadSource && mayOpenChat && <SourceLink item={active} />}
          topics={topics}
        />
      )}
    </>
  );
}

function SourceLink({ item }: { item: AgentArtifact }) {
  const chat = cleanText(item.conversation_title) || t("Conversation");
  return (
    <Button asChild size="sm" kind="ghost">
      <Link
        to={`/chat/${encodeURIComponent(item.conversation_id)}?message=${encodeURIComponent(item.message_id)}`}
        aria-label={t("Go to source message in {chat}", { chat })}
        title={chat}
      >
        <MessageSquareText size={15} aria-hidden />
        {t("Go to message")}
      </Link>
    </Button>
  );
}
