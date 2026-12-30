import { useState } from "react";
import type { TypeDef } from "@/contracts";
import { type Agent, type Input, type Output, useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, SearchField, toast } from "@/kit";
import { useAgentAccess } from "@/shell/role";
import { Link, go } from "@/shell/router";
import { tablePath } from "./table-access";

type Change = Input<"objects.set_table_link">;

export function TableSharing({
  kind,
  label,
  here,
  team,
  agentLabel,
  review,
  ready,
  refresh,
}: {
  kind: TypeDef;
  label: string;
  here: Agent;
  team: Agent[];
  agentLabel: (id: string) => string;
  review: Output<"objects.table_links">;
  ready: boolean;
  refresh: () => void;
}) {
  const access = useAgentAccess();
  const writable = useHas("objects.set_table_link");
  const [choosing, choose] = useState(false);
  const [search, find] = useState("");
  const [pending, setPending] = useState<Change>();
  const creator = kind.schema_agent_id!;
  const mine = here.id === creator;
  const archived = kind.table_archived_at != null;
  const details = review.tables[kind.name];
  const recipients = details?.recipients ?? [];
  const person = (id: string) => team.find((a) => a.id === id);
  const canChange = (id: string) => writable && access([here.id, id], "manage");
  const candidates = team.filter(
    (a) =>
      mine &&
      !archived &&
      a.id !== creator &&
      !recipients.includes(a.id) &&
      canChange(a.id) &&
      review.eligible.includes(a.id),
  );
  const filtered = choosing
    ? candidates.filter((a) => agentLabel(a.id).toLowerCase().includes(search.trim().toLowerCase()))
    : [];
  const reset = () => {
    choose(false);
    find("");
    setPending(undefined);
    save.reset();
  };
  const save = useAction("objects.set_table_link", { quiet: true });
  // Mutation callbacks are scoped to this mounted review. A late reply must
  // never send the owner back from a different agent or workspace.
  const apply = (input: Change) =>
    save.mutate(input, {
      onSuccess: () => {
        reset();
        refresh();
        toast(input.share ? t("Table link shared") : t("Table link removed"));
        if (!mine) go(tablePath(here.id), { replace: true });
      },
      onError: refresh,
    });
  const change = (recipient: string, share: boolean): Change => ({
    workspace_id: here.workspace_id,
    table: kind.name,
    version: kind.version ?? 0,
    revision: details?.revision ?? "",
    creator_id: creator,
    creator_name: person(creator)?.name ?? null,
    recipient_id: recipient,
    recipient_name: person(recipient)?.name ?? null,
    share,
  });
  // Keep the reviewed IDs, names and revision even if another window edits the team.
  const current =
    pending &&
    canChange(pending.recipient_id) &&
    JSON.stringify(change(pending.recipient_id, pending.share)) === JSON.stringify(pending) &&
    (pending.share
      ? candidates.some((a) => a.id === pending.recipient_id)
      : recipients.includes(pending.recipient_id));
  const names = mine ? recipients : [here.id];
  const about = t(
    "A link highlights this table in the agent’s list. It gives no extra access to records or fields.",
  );
  return (
    <section
      className="space-y-2 rounded-xl border border-line bg-surface p-3 text-sm"
      aria-label={t("Table links")}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-medium">{t("Table links")}</h3>
        {mine && candidates.length > 0 && (
          <Button size="sm" onClick={() => choose(true)}>
            {t("Share table")}
          </Button>
        )}
      </div>
      <p className="text-fg2">{archived ? t("Links are paused. You can still remove them.") : about}</p>
      {!names.length && <p className="text-mute">{t("No links shared yet.")}</p>}
      {mine && !archived && writable && !candidates.length && (
        <p className="text-mute">{t("No more agents are available to share with.")}</p>
      )}
      {names.map((id) => (
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2" key={id}>
          <div className="min-w-0 wrap-anywhere">
            {mine && !archived && person(id) ? (
              <Link className="underline underline-offset-2" to={tablePath(id, kind.name)}>
                <bdi>{agentLabel(id)}</bdi>
              </Link>
            ) : (
              <bdi>{agentLabel(id)}</bdi>
            )}
            {!review.eligible.includes(id) && (
              <p className="text-mute">
                {t("This agent is unavailable or needs permission to look up records.")}
              </p>
            )}
          </div>
          {canChange(id) && (
            <Button size="sm" onClick={() => setPending(change(id, false))}>
              {t("Remove link")}
            </Button>
          )}
        </div>
      ))}
      {!mine && person(creator) && (
        <Link className="inline-block underline underline-offset-2" to={tablePath(creator, kind.name)}>
          {t("Open the original agent’s table")}
        </Link>
      )}
      {(choosing || pending) && (
        <Dialog
          open
          onOpenChange={(open) => !open && !save.isPending && reset()}
          title={pending && !pending.share ? t("Remove table link?") : t("Share table")}
          about={
            pending && !pending.share
              ? t("This removes the shortcut. Records, fields and existing permissions stay the same.")
              : about
          }
          actions={
            <>
              <Button onClick={reset} disabled={save.isPending}>
                {t("Cancel")}
              </Button>
              {pending && (
                <Button
                  kind={pending.share ? "primary" : "danger"}
                  busy={save.isPending}
                  disabled={!current || !ready || !!save.error}
                  onClick={() => apply(pending)}
                >
                  {pending.share ? t("Share link") : t("Remove link")}
                </Button>
              )}
            </>
          }
        >
          <div className="space-y-3 wrap-anywhere">
            <div>
              <p className="font-semibold">
                <bdi>{label}</bdi>
              </p>
              <p className="text-sm text-fg2">{t("Made by {who}", { who: agentLabel(creator) })}</p>
            </div>
            {pending ? (
              <>
                <div>
                  <p className="text-sm text-fg2">{t("Agent")}</p>
                  <bdi className="font-medium">{agentLabel(pending.recipient_id)}</bdi>
                </div>
                {!current && (
                  <p role="alert">{t("The table or agent changed. Close this window and review again.")}</p>
                )}
                {save.error && <ErrorNote error={save.error} />}
              </>
            ) : (
              <>
                <p className="text-sm text-fg2">
                  {t("Choose an active agent that can already look up records.")}
                </p>
                <SearchField value={search} onChange={find} placeholder={t("Find an agent")} />
                {!filtered.length && <p role="status">{t("Nothing matches")}</p>}
                {filtered.map((a) => (
                  <button
                    type="button"
                    key={a.id}
                    className="block w-full rounded-md border border-line p-3 text-left hover:bg-hover"
                    onClick={() => setPending(change(a.id, true))}
                  >
                    <bdi>{agentLabel(a.id)}</bdi>
                  </button>
                ))}
              </>
            )}
          </div>
        </Dialog>
      )}
    </section>
  );
}
