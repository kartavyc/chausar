import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { type Agent, opQuery, useEngine, useEvents, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Input, Waiting, date, useNow } from "@/kit";
import { agentName, cleanText } from "./names";

const search = "memory.search_archive";

export function MemoryArchive({ agent }: { agent?: Agent }) {
  const supported = useHas(search);
  const online = useStatus().state === "online";
  const workspace = useWorkspace().id;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  if (
    !supported ||
    !online ||
    me.isError ||
    !me.data?.host_owner ||
    (me.data.workspaces && !me.data.workspaces.includes(workspace)) ||
    (agent && agent.workspace_id !== workspace)
  )
    return null;
  const title = agent
    ? t("Search {name}’s replaced private notes", { name: agentName(agent) })
    : t("Search replaced shared notes");
  return <ArchiveDialog key={JSON.stringify([workspace, agent?.id])} title={title} agentId={agent?.id} />;
}

function ArchiveDialog({ title, agentId }: { title: string; agentId?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="mb-4">
      <Button size="sm" onClick={() => setOpen(true)}>
        {agentId ? t("Search replaced private notes") : title}
      </Button>
      {open && (
        <Dialog open onOpenChange={setOpen} title={title} width="md">
          <ArchiveSearch agentId={agentId} />
        </Dialog>
      )}
    </div>
  );
}

function ArchiveSearch({ agentId }: { agentId?: string }) {
  const [text, change] = useState("");
  const [query, submit] = useState("");
  const valid = /[\p{L}\p{N}]/u.test(text);
  return (
    <>
      <p className="text-sm text-fg2">
        {t("These notes were replaced. Searching them does not put them back into replies.")}
      </p>
      <form
        className="my-3 flex items-center gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (valid) submit(text.trim());
        }}
      >
        <Input
          autoFocus
          type="search"
          autoComplete="off"
          value={text}
          aria-label={t("Words in a past note")}
          placeholder={t("Words in a past note")}
          maxLength={160}
          onChange={(event) => {
            change(event.target.value);
            submit("");
          }}
        />
        <Button type="submit" kind="primary" disabled={!valid}>
          {t("Search")}
        </Button>
      </form>
      {query && <Matches query={query} agentId={agentId} />}
    </>
  );
}

function Matches({ query, agentId }: { query: string; agentId?: string }) {
  const [offset, page] = useState(0);
  const workspace = useWorkspace().id;
  const [revision, refresh] = useState(0);
  // Invalidation alone can reuse a pending first read from before an erasure.
  useEvents((event) => {
    if (
      event.topic === "devices" ||
      (event.workspace_id === workspace &&
        (["privacy", "memories", "workspaces"].includes(event.topic) ||
          (event.topic === "agents" && event.entity_id === agentId && event.kind === "deleted")))
    ) {
      refresh(event.seq);
    }
  });
  const options = opQuery(useEngine(), workspace, search, { query, agent_id: agentId, offset }, [
    "devices",
    "agents",
    "workspaces",
    "privacy",
  ]);
  const result = useQuery({
    ...options,
    queryKey: [...options.queryKey, revision],
    gcTime: 0,
    refetchOnMount: "always",
  });
  const now = useNow(true);
  if (result.error) return <ErrorNote error={result.error} onRetry={() => void result.refetch()} />;
  if (!result.data || result.isFetching) return <Waiting />;
  const notes = result.data.notes.filter((m) => m.expires_at == null || m.expires_at > now);
  return (
    <>
      {!notes.length && <p role="status">{t("No replaced notes match those words.")}</p>}
      <ul className="divide-y divide-line">
        {notes.map((m) => (
          <li key={m.id} className="py-3 wrap-anywhere">
            <p className="text-sm font-medium">
              {m.ended_at == null
                ? t("End date unknown")
                : t("Ended {date}", { date: date(m.ended_at, { year: true }) })}
            </p>
            <p className="my-1">{cleanText(m.text)}</p>
            <p className="text-sm text-fg2">
              {[
                cleanText(m.subject),
                m.source === "owner"
                  ? t("You said it")
                  : m.source === "record"
                    ? t("A record shows it")
                    : t("Chausar noted it"),
                t("Saved {date}", { date: date(m.created_at, { year: true }) }),
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
          </li>
        ))}
      </ul>
      {(offset > 0 || result.data.more) && (
        <div className="mt-3 flex flex-wrap gap-2">
          <Button disabled={!offset} onClick={() => page(Math.max(0, offset - 20))}>
            {t("Previous notes")}
          </Button>
          <Button disabled={!result.data.more} onClick={() => page(offset + result.data.notes.length)}>
            {t("Next notes")}
          </Button>
        </div>
      )}
    </>
  );
}
