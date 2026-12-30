import { ArrowLeft, ChevronRight, Table2 } from "lucide-react";
import type { TypeDef } from "@/contracts";
import { type Agent, useHas, useOp, useWorkspace } from "@/engine";
import { tableAgentLabels, tablePath } from "./table-access";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Waiting } from "@/kit";
import { Link, useQueryValue } from "@/shell/router";
import { RecordTable } from "./screen";
import { TableArchive, useArchiveSupport } from "./table-archive";
import { TableSharing } from "./table-sharing";

export function AgentRecords({ agent }: { agent: Agent }) {
  const workspace = useWorkspace();
  const [selected] = useQueryValue("table");
  const archive = useArchiveSupport();
  const types = useOp("objects.types", archive ? { include_archived: true } : {}, {
    topics: ["object_types", "devices"],
  });
  const agents = useOp("agents.list", { include_archived: true }, { topics: ["agents", "devices"] });
  const supported = useHas("objects.table_links");
  const review = useOp(
    "objects.table_links",
    {},
    {
      enabled: supported,
      topics: ["agents", "object_types", "policies", "devices"],
    },
  );
  for (const q of [types, agents, review]) {
    if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  }
  if (!types.data || !agents.data || (supported && !review.data)) return <Waiting />;
  const team = agents.data.filter((a) => a.workspace_id === workspace.id);
  const agentLabel = tableAgentLabels(team);
  const here = team.find((a) => a.id === agent.id);
  if (!here || (review.data && review.data.workspace_id !== workspace.id))
    return <Empty title={t("Agent settings are unavailable here.")} />;

  const links = (kind: TypeDef) => review.data?.tables[kind.name]?.recipients ?? [];
  const made = types.data.filter((k) => k.schema_agent_id === here.id);
  const owned = made.filter((k) => k.table_archived_at == null);
  const archived = made.filter((k) => k.table_archived_at != null);
  const shared = types.data.filter(
    (k) =>
      k.table_archived_at == null &&
      k.schema_agent_id &&
      k.schema_agent_id !== here.id &&
      links(k).includes(here.id),
  );
  const all = [...made, ...shared];
  const label = (k: TypeDef) =>
    all.some((v) => v.name !== k.name && v.plural === k.plural) ? k.plural + " · " + k.name : k.plural;
  const who = agentLabel(here.id);
  const list = (heading: string, items: TypeDef[]) => (
    <section aria-label={heading}>
      <h3 className="mb-2 font-medium wrap-anywhere">{heading}</h3>
      <ul className="divide-y divide-line rounded-xl border border-line">
        {items.map((k) => (
          <li key={k.name}>
            <Link
              to={tablePath(here.id, k.name)}
              className="flex items-center gap-3 rounded-xl p-3 hover:bg-hover"
            >
              <Table2 size={18} aria-hidden className="shrink-0 text-mute" />
              <span className="min-w-0 flex-1 wrap-anywhere">
                <bdi className="font-medium">{label(k)}</bdi>
                <span className="mt-0.5 block text-sm text-fg2">
                  {k.schema_agent_id !== here.id && (
                    <>
                      {t("Made by {who}", { who: agentLabel(k.schema_agent_id!) })}
                      {" · "}
                    </>
                  )}
                  {k.fields
                    .filter((f) => !f.removed)
                    .map((f) => f.title)
                    .join(" · ")}
                </span>
              </span>
              <ChevronRight size={16} aria-hidden className="shrink-0 text-mute" />
            </Link>
          </li>
        ))}
      </ul>
    </section>
  );
  const visibility = (
    <p className="text-sm text-fg2 wrap-anywhere">
      {t("People and agents in {workspace} can read or change records as their permissions allow.", {
        workspace: workspace.name,
      })}{" "}
      {t("Only the original agent and the workspace owner can change fields.")}
    </p>
  );
  if (!selected)
    return (
      <div className="space-y-5">
        {visibility}
        {owned.length > 0 && list(t("Made by {who}", { who }), owned)}
        {made.length === 0 && (
          <p className="text-sm text-fg2 wrap-anywhere">{t("{who} has not made any tables yet.", { who })}</p>
        )}
        {shared.length > 0 && list(t("Shared with {who}", { who }), shared)}
        {archived.length > 0 && list(t("Archived tables"), archived)}
        <Button asChild size="sm">
          <Link to="/records">{t("All workspace tables")}</Link>
        </Button>
      </div>
    );
  const kind = all.find((k) => k.name === selected);
  return (
    <div className="space-y-4">
      <Button asChild kind="ghost" size="sm">
        <Link to={tablePath(here.id)}>
          <ArrowLeft size={15} aria-hidden />
          {t("Back to agent tables")}
        </Link>
      </Button>
      {!kind ? (
        <Empty title={t("This table is unavailable.")} />
      ) : (
        <>
          <div className="space-y-1 wrap-anywhere">
            <h2 className="text-lg font-semibold">
              <bdi>{label(kind)}</bdi>
            </h2>
            <p className="text-sm">{t("Made by {who}", { who: agentLabel(kind.schema_agent_id!) })}</p>
            {kind.table_archived_at == null ? (
              visibility
            ) : (
              <p className="text-sm text-fg2">
                {t("This table is archived. Restore it to show it in active lists.")}
              </p>
            )}
          </div>
          {kind.schema_agent_id === here.id && (
            <TableArchive
              key={JSON.stringify([workspace.id, here.id, kind.name, kind.table_archived_at])}
              kind={kind}
              creator={here}
              who={who}
              ready={!types.isFetching && !agents.isFetching && !review.isFetching}
              refresh={() => {
                void types.refetch();
                if (supported) void review.refetch();
              }}
            />
          )}
          {review.data && (
            <TableSharing
              key={"links:" + kind.name}
              kind={kind}
              label={label(kind)}
              here={here}
              team={team}
              agentLabel={agentLabel}
              review={review.data}
              ready={!types.isFetching && !agents.isFetching && !review.isFetching}
              refresh={() => void review.refetch()}
            />
          )}
          {kind.table_archived_at == null && <RecordTable key={kind.name} kind={kind} />}
        </>
      )}
    </div>
  );
}
