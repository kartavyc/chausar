import { AppOption } from "@/features/connections/directory";
import { ArrowLeft, BookOpen, Search as SearchIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Agent, Memory } from "@/contracts";
import { asError, useAction, useCall, useHasAll, useOp } from "@/engine";
import { Add } from "@/features/connections/servers";
import { memoryServices, type Destination } from "@/features/connections/catalog";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, List, Row, Textarea, Waiting, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { agentName } from "./names";
import { noteSearch, noteResults, type Search } from "./outside-notes";

export function BringNotes({
  blockedBy,
  agent,
  known,
  refresh,
}: {
  blockedBy?: string;
  agent: Agent;
  known: Memory[];
  refresh: () => void;
}) {
  const enabled = useHasAll(["memory.copy_private", "mcp.memory_search", "mcp.list"]);
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState<Destination>();
  if (!enabled) return null;
  return (
    <>
      <Button
        icon={BookOpen}
        size="sm"
        disabled={!!blockedBy}
        aria-describedby={blockedBy}
        onClick={() => setOpen(true)}
      >
        {t("Bring in notes")}
      </Button>
      {open && (
        <NoteDialog
          key={agent.id}
          agent={agent}
          known={known}
          refresh={refresh}
          add={setAdding}
          close={() => setOpen(false)}
        />
      )}
      {adding && <Add initial={adding} onClose={() => setAdding(undefined)} />}
    </>
  );
}

function NoteDialog({
  agent,
  known,
  refresh,
  add,
  close,
}: {
  agent: Agent;
  known: Memory[];
  refresh: () => void;
  add: (service: Destination) => void;
  close: () => void;
}) {
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const [key, select] = useState<string>();
  const sources = (servers.data ?? [])
    .flatMap((server) => server.tools.map((tool) => noteSearch(server, tool)))
    .filter((s) => s !== null);
  const active = sources.find((s) => s.ready && s.tool.access_id === key);
  const manage = (id: string) => {
    close();
    openPanel("mcp", id);
  };
  return (
    <Dialog
      open
      title={t("Bring in notes")}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      about={t("Choose what {name} can remember. Your chat stays here.", { name: agentName(agent) })}
    >
      <div className="flex flex-col gap-4">
        {servers.error ? (
          <ErrorNote error={servers.error} onRetry={() => void servers.refetch()} />
        ) : !servers.data ? (
          <Waiting />
        ) : active ? (
          <>
            <div>
              <Button icon={ArrowLeft} size="sm" onClick={() => select(undefined)}>
                {t("Change source")}
              </Button>
            </div>
            <Review
              key={key}
              source={active}
              agent={agent}
              known={known}
              saved={() => {
                refresh();
                close();
              }}
            />
          </>
        ) : (
          <>
            {key && <p role="alert">{t("The connection changed. Choose the account again.")}</p>}
            {sources.length > 0 && (
              <List>
                {sources.map(({ server, tool, ready }) => (
                  <Row
                    key={tool.tool}
                    title={server.title}
                    sub={server.transport.kind === "http" ? server.transport.url : server.transport.command}
                    meta={ready ? t("Search") : t("Check access")}
                    onOpen={() => (ready ? select(tool.access_id!) : manage(server.id))}
                  />
                ))}
              </List>
            )}
            {sources.some((s) => !s.ready) && (
              <p className="text-sm text-fg2">
                {t(
                  "Check the connection and review its search tool. Only tools you trust to read notes can be used here.",
                )}
              </p>
            )}
            <div>
              <h3 className="font-medium">{t("Connect a memory service")}</h3>
              <p className="my-2 text-sm text-fg2">
                {t("Add an account, check its tools and come back here. No notes are copied automatically.")}
              </p>
              {memoryServices.map((service) => (
                <AppOption
                  key={service.url}
                  servers={servers.data ?? []}
                  destination={service}
                  onClose={close}
                  onChoose={(dest) => {
                    close();
                    add(dest);
                  }}
                />
              ))}
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
}

type Result =
  | { state: "idle" | "searching" }
  | { state: "found"; notes: string[] }
  | { state: "failed"; message: string };
function Review({
  source,
  agent,
  known,
  saved,
}: {
  source: Search;
  agent: Agent;
  known: Memory[];
  saved: () => void;
}) {
  const { server, tool, scope, needsScope } = source;
  const call = useCall();
  const copy = useAction("memory.copy_private", {
    onSuccess: () => {
      toast(t("Private note saved"));
      saved();
    },
  });
  const [query, setQuery] = useState("");
  const [id, setId] = useState("");
  const [edit, setEdit] = useState<string>();
  const [result, setResult] = useState<Result>({ state: "idle" });
  const current = useRef<AbortController | null>(null);
  useEffect(() => () => current.current?.abort(), []);
  const pending = result.state === "searching";
  const reset = () => {
    current.current?.abort();
    setResult({ state: "idle" });
    setEdit(undefined);
  };
  const ready = query.trim() && (!needsScope || id.trim()) && !pending;
  async function search() {
    if (!ready || !tool.access_id) return;
    reset();
    const controller = new AbortController();
    current.current = controller;
    setResult({ state: "searching" });
    try {
      const response = await call(
        "mcp.memory_search",
        {
          server_id: server.id,
          access_id: tool.access_id,
          tool: tool.tool,
          query: query.trim(),
          ...(scope && id.trim() ? { [scope]: id.trim() } : {}),
        },
        controller.signal,
      );
      if (!controller.signal.aborted) setResult({ state: "found", notes: noteResults(response) });
    } catch (e) {
      if (!controller.signal.aborted) setResult({ state: "failed", message: asError(e).message });
    }
  }
  const label = server.title.trim().slice(0, 100);
  const same = known.some((m) => m.text === edit?.trim());
  return (
    <div className="flex flex-col gap-4">
      <div className="min-w-0 rounded-lg border border-line p-3">
        <p className="font-medium break-words">{server.title}</p>
        <p className="text-sm text-fg2 break-all">
          {server.transport.kind === "http" ? server.transport.url : server.transport.command} · {tool.name}
        </p>
      </div>
      {edit !== undefined ? (
        <>
          <Field
            label={t("Review the note")}
            hint={t("Only {name} gets this copy. Treat it as outside information.", {
              name: agentName(agent),
            })}
          >
            <Textarea
              rows={5}
              maxLength={2000}
              value={edit}
              disabled={copy.isPending}
              onChange={(e) => setEdit(e.target.value)}
            />
          </Field>
          {!!known.length && (
            <details>
              <summary>{t("Compare with existing notes")}</summary>
              <ul className="mt-2 max-h-48 overflow-y-auto">
                {known.map((m) => (
                  <li key={m.id} className="border-t border-line py-2 break-words">
                    {m.text}
                  </li>
                ))}
              </ul>
            </details>
          )}
          {same && <p role="status">{t("This note is already saved.")}</p>}
          <div className="flex flex-wrap gap-2">
            <Button onClick={() => setEdit(undefined)} disabled={copy.isPending}>
              {t("Back to results")}
            </Button>
            <Button
              kind="primary"
              disabled={!edit.trim() || same}
              busy={copy.isPending}
              onClick={() => copy.mutate({ agent_id: agent.id, label, text: edit.trim() })}
            >
              {t("Save private note")}
            </Button>
          </div>
        </>
      ) : (
        <>
          <form
            className="grid gap-3"
            onSubmit={(e) => {
              e.preventDefault();
              void search();
            }}
          >
            {scope && (
              <Field label={scope === "bank_id" ? t("Memory bank") : t("User ID")} optional={!needsScope}>
                <Input
                  value={id}
                  maxLength={128}
                  onChange={(e) => {
                    reset();
                    setId(e.target.value);
                  }}
                />
              </Field>
            )}
            <Field label={t("What should we look up?")}>
              <Input
                value={query}
                maxLength={500}
                onChange={(e) => {
                  reset();
                  setQuery(e.target.value);
                }}
              />
            </Field>
            <p className="text-sm text-fg2">
              {t(
                "Only the fields above go to this account. The service may keep the search or charge for it.",
              )}
            </p>
            <Button type="submit" kind="primary" icon={SearchIcon} disabled={!ready} busy={pending}>
              {t("Search notes")}
            </Button>
          </form>
          {result.state === "failed" && <p role="alert">{result.message}</p>}
          {result.state === "found" &&
            (result.notes.length ? (
              <div>
                <p className="mb-2 text-sm text-fg2">
                  {t("Choose one result to review. Nothing has been saved yet.")}
                </p>
                <List>
                  {result.notes.map((text, i) => (
                    <Row key={i} title={text} meta={t("Review")} onOpen={() => setEdit(text)} />
                  ))}
                </List>
              </div>
            ) : (
              <p role="status">{t("No short notes to show. Try a more specific search.")}</p>
            ))}
        </>
      )}
    </div>
  );
}
