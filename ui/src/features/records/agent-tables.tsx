import { MessageSquarePlus, Table2 } from "lucide-react";
import { useState } from "react";
import type { TypeDef } from "@/contracts";
import { useHasAll, useStatus, useWorkspace } from "@/engine";
import { draftStore, useDraftKey, useHasDraft } from "@/features/chat/drafts";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { t } from "@/i18n";
import { Button, Dialog, SearchField } from "@/kit";
import { agentName } from "../agents/names";
import { useAgents } from "../agents/use-agents";
import { ArchivedTables, useArchiveSupport } from "./table-archive";
import { AddRecords } from "../dashboards/add-records";

function useMaker() {
  const { query, byId } = useAgents();
  return (kind: TypeDef) => {
    const agent = byId.get(kind.schema_agent_id ?? "");
    return agent
      ? t("Made by {who}", { who: agentName(agent) })
      : query.data && !query.error
        ? t("Original agent unavailable")
        : t("Agent table");
  };
}

export function AgentTableNote({ kind }: { kind: TypeDef }) {
  const maker = useMaker();
  return (
    <p className="flex items-center gap-2 text-sm text-mute">
      <Table2 size={16} aria-hidden className="shrink-0" />
      <span className="wrap-anywhere">
        <bdi className="font-medium">{maker(kind)}</bdi>
        {" · "}
        {t("Only the original agent and the workspace owner can change fields.")}
      </span>
    </p>
  );
}

export function AgentTables({ kinds, onKind }: { kinds: TypeDef[]; onKind: (name: string) => void }) {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState("");
  const maker = useMaker();
  const can = useCan();
  const start =
    useHasAll(["conversations.create", "messages.send", "agents.list"]) &&
    can("conversations.create") &&
    can("messages.send") &&
    can("objects.type_save");
  const workspace = useWorkspace();
  const hasAgents = useHasAll(["agents.list", "objects.types", "objects.get", "objects.query"]);
  const online = useStatus().state === "online";
  const canRestore = useArchiveSupport() && hasAgents && online;
  const any = kinds.some((k) => k.schema_agent_id);
  if (!any && !start && !canRestore) return null;
  const rows = kinds.filter(
    (k) =>
      k.schema_agent_id &&
      [k.plural, k.name, maker(k), ...k.fields.filter((f) => !f.removed).map((f) => f.title)].some((x) =>
        x.toLowerCase().includes(q.trim().toLowerCase()),
      ),
  );
  return (
    <>
      <Button
        size="sm"
        icon={Table2}
        onClick={() => {
          setOpen(true);
          setQ("");
        }}
      >
        {t("Agent tables")}
      </Button>
      {open && (
        <Dialog
          open
          onOpenChange={setOpen}
          title={t("Agent tables")}
          about={t(
            "Open a table to work on its records, or add a live view to a dashboard. Everyone keeps their existing access.",
          )}
        >
          {start && <RequestTable />}
          {any && (
            <div className="flex flex-col gap-3">
              <SearchField placeholder={t("Find a table, agent or field")} value={q} onChange={setQ} />
              {!rows.length && (
                <p role="status" className="text-sm text-mute">
                  {t("Nothing matches")}
                </p>
              )}
              {rows.map((k) => (
                <section key={k.name} aria-label={k.plural} className="rounded-xl border border-line p-4">
                  <div className="flex flex-wrap items-baseline justify-between gap-1 wrap-anywhere">
                    <h3 className="font-semibold">
                      <bdi>{k.plural}</bdi>
                    </h3>
                    <span className="text-sm text-mute">{maker(k)}</span>
                  </div>
                  <p className="mt-1 line-clamp-2 text-sm text-mute wrap-anywhere">
                    {k.fields
                      .filter((f) => !f.removed)
                      .map((f) => f.title)
                      .join("  ·  ")}
                  </p>
                  <div className="mt-3 flex flex-wrap items-center gap-2">
                    <Button
                      size="sm"
                      kind="primary"
                      onClick={() => {
                        setOpen(false);
                        onKind(k.name);
                      }}
                    >
                      {t("Open table")}
                    </Button>
                    <AddRecords kind={k} query={{ type: k.name, sort: [{ field: "title", dir: "asc" }] }} />
                  </div>
                </section>
              ))}
            </div>
          )}
          {canRestore && <ArchivedTables key={workspace.id} />}
        </Dialog>
      )}
    </>
  );
}

function RequestTable() {
  const key = useDraftKey("new");
  const pending = useHasDraft(key);
  const ask = () => {
    const draft = draftStore(key);
    const current = draft.get();
    // Never replace a draft or combine an unrelated file with this request.
    if (!pending && !current.text && !current.files.length && !current.unsaved) {
      draft.set({
        ...current,
        text: t(
          "Help me make a table you maintain in Records. Ask what I want to track and suggest the fields before creating it. Leave the rows empty.",
        ),
      });
    }
    go("/chat/new");
  };
  return (
    <div className="mb-4 flex flex-wrap items-center gap-2">
      <Button size="sm" icon={MessageSquarePlus} onClick={ask}>
        {pending ? t("Resume draft") : t("Ask for a table")}
      </Button>
      <p className="text-sm text-mute">
        {pending
          ? t("Finish your new chat draft first.")
          : t("Choose an agent and edit the request in Chat before sending.")}
      </p>
    </div>
  );
}
