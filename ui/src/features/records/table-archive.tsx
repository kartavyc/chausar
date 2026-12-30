import { Archive, ArchiveRestore } from "lucide-react";
import { useState } from "react";
import type { TypeDef } from "@/contracts";
import { type Agent, type Input, type Output, useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting, full, toast } from "@/kit";
import { tableAgentLabels, useTableAccess } from "./table-access";

type Target = Input<"objects.preview_table_archive">;
type Review = Output<"objects.preview_table_archive">;

export function useArchiveSupport() {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return (
    useHasAll(["objects.preview_table_archive", "objects.set_table_archive"]) &&
    !me.error &&
    !!me.data?.host_owner
  );
}

type Props = {
  kind: TypeDef;
  creator?: Agent;
  who: string;
  ready: boolean;
  refresh: () => void;
};

export function TableArchive(props: Props) {
  const { kind, creator, who, ready, refresh } = props;
  const workspace = useWorkspace();
  const supported = useArchiveSupport();
  const reader = useTableAccess(kind.schema_agent_id!);
  const [pending, setPending] = useState<{ target: Target; title: string; who: string; key: string }>();
  const restore = kind.table_archived_at != null;
  const target: Target = {
    workspace_id: workspace.id,
    table: kind.name,
    version: kind.version ?? 0,
    creator_id: kind.schema_agent_id!,
    creator_name: creator?.name ?? null,
    restore,
  };
  if (!reader || !supported || (!restore && !creator)) return null;
  return (
    <>
      <Button
        size="sm"
        icon={restore ? ArchiveRestore : Archive}
        disabled={!ready}
        onClick={() => setPending({ target, title: kind.plural, who, key: crypto.randomUUID() })}
      >
        {restore ? t("Restore table") : t("Archive table")}
      </Button>
      {pending && (
        <ArchiveDialog
          key={pending.key}
          target={pending.target}
          who={pending.who}
          title={pending.title}
          request={pending.key}
          ready={ready}
          current={who === pending.who && JSON.stringify(pending.target) === JSON.stringify(target)}
          close={() => setPending(undefined)}
          refresh={refresh}
        />
      )}
    </>
  );
}

function ArchiveDialog({
  target,
  who,
  title,
  request,
  ready,
  current,
  close,
  refresh,
}: {
  target: Target;
  who: string;
  title: string;
  request: string;
  ready: boolean;
  current: boolean;
  close: () => void;
  refresh: () => void;
}) {
  const review = useOp("objects.preview_table_archive", target, {
    revision: request,
    topics: ["objects", "object_types", "agents", "devices", "policies", "privacy"],
  });
  const save = useAction("objects.set_table_archive", { quiet: true });
  const { restore } = target;
  // Keep the first answer on screen. An event can invalidate it, never replace
  // the numbers under an owner's finger with a different confirmation.
  const [seen, setSeen] = useState<Review>();
  if (!seen && review.data) setSeen(review.data);
  const stale = !current || (seen && seen.revision !== review.data?.revision);
  return (
    <Dialog
      open
      title={restore ? t("Restore table?") : t("Archive table?")}
      onOpenChange={(open) => !open && !save.isPending && close()}
      about={
        restore
          ? t("This table returns to active lists. You can change fields and share new links again.")
          : t(
              "This hides the table from active lists and pauses field changes and new sharing until you restore it.",
            )
      }
      actions={
        <>
          <Button onClick={close} disabled={save.isPending}>
            {t("Cancel")}
          </Button>
          <Button
            kind={restore ? "primary" : "danger"}
            disabled={!ready || !seen || !!stale || review.isFetching || !!review.error || !!save.error}
            busy={save.isPending}
            onClick={() =>
              seen &&
              save.mutate(
                { target, revision: seen.revision },
                {
                  onSuccess: () => {
                    close();
                    refresh();
                    toast(restore ? t("Table restored") : t("Table archived"));
                  },
                  onError: refresh,
                },
              )
            }
          >
            {restore ? t("Restore table") : t("Archive table")}
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm wrap-anywhere">
        <div>
          <p className="font-semibold">
            <bdi>{title}</bdi> · <bdi>{target.table}</bdi>
          </p>
          <p className="text-fg2">{t("Made by {who}", { who })}</p>
        </div>
        {seen && (
          <div className="space-y-1 rounded-lg border border-line p-3">
            <p>{t("Active records · {n}", { n: seen.records })}</p>
            <p>{t("Archived records · {n}", { n: seen.archived_records })}</p>
            <p>{t("Saved agent links · {n}", { n: seen.links })}</p>
            {seen.unavailable_links > 0 && (
              <p className="text-fg2">
                {t("Agents unavailable or without record access · {n}", { n: seen.unavailable_links })}
              </p>
            )}
          </div>
        )}
        <p>
          {t(
            "Records, history, links and permissions stay in place. Dashboards and workflows can still read or change records as allowed.",
          )}
        </p>
        {save.error ? (
          <ErrorNote error={save.error} />
        ) : stale ? (
          <p role="alert">{t("The table or agent changed. Close this window and review again.")}</p>
        ) : review.error ? (
          <ErrorNote error={review.error} onRetry={() => void review.refetch()} />
        ) : (
          !seen && <Waiting />
        )}
      </div>
    </Dialog>
  );
}

// Records is also the recovery route after the creator has been removed.
export function ArchivedTables() {
  const workspace = useWorkspace();
  const agents = useOp("agents.list", { include_archived: true }, { topics: ["agents", "devices"] });
  const types = useOp("objects.types", { include_archived: true }, { topics: ["object_types", "devices"] });
  for (const q of [types, agents]) {
    if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  }
  if (!types.data || !agents.data) return <Waiting />;
  const team = agents.data.filter((a) => a.workspace_id === workspace.id);
  const label = tableAgentLabels(team);
  const archived = types.data.filter((k) => k.schema_agent_id && k.table_archived_at != null);
  if (!archived.length) return null;
  return (
    <section className="mt-4 space-y-2" aria-label={t("Archived tables")}>
      <h3 className="font-medium">{t("Archived tables")}</h3>
      {archived.map((k) => (
        <div
          key={k.name}
          className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-line p-3 text-sm"
        >
          <div className="min-w-0 wrap-anywhere">
            <p className="font-medium">
              <bdi>{k.plural}</bdi> · <bdi>{k.name}</bdi>
            </p>
            <p className="text-fg2">{t("Made by {who}", { who: label(k.schema_agent_id!) })}</p>
            <p className="text-mute">{full(k.table_archived_at!)}</p>
          </div>
          <TableArchive
            kind={k}
            who={label(k.schema_agent_id!)}
            creator={team.find((a) => a.id === k.schema_agent_id)}
            ready={!types.isFetching && !agents.isFetching}
            refresh={() => void types.refetch()}
          />
        </div>
      ))}
    </section>
  );
}
