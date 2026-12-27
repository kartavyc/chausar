import { useState } from "react";
import { useAction, useHasAll, useOp, WorkspaceScope, type Output } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, confirm, Dialog, Empty, ErrorNote, List, Load, Row, Status } from "@/kit";
import { useOwner } from "@/shell/role";
import { OfferDetails } from "./offer-details";

type Offer = Output<"mcp.offers">[number];
type WorkspaceChoice = { id: string; name: string; status?: string };

export function ManageOffers() {
  const owner = useOwner();
  const has = useHasAll(["mcp.offers", "mcp.offer_assign", "mcp.offer_remove"]);
  const [open, setOpen] = useState(false);
  if (!owner || !has) return null;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Manage workspace offers")}
      </Button>
      {open && (
        <WorkspaceScope workspace={null}>
          <OfferManager onClose={() => setOpen(false)} />
        </WorkspaceScope>
      )}
    </>
  );
}

function OfferManager({ onClose }: { onClose: () => void }) {
  const query = useOp("mcp.offers", {}, { topics: ["mcp_offers", "mcp_servers", "workspaces"] });
  const [editing, setEditing] = useState<Offer | null>(null);
  const close = () => setEditing(null);
  if (editing) return <EditOffer offer={editing} onClose={close} />;
  return (
    <Dialog open title={t("Workspace offers")} onOpenChange={(open) => !open && onClose()} width="lg">
      <Load query={query} isEmpty={(list) => !list.length} empty={<Empty title={t("No workspace offers")} />}>
        {(offers) => (
          <List>
            {offers.map((offer) => (
              <Row
                key={offer.id}
                stack
                title={offer.title}
                sub={
                  offer.workspaces.length
                    ? offer.workspaces.map((space) => space.name ?? space.workspace_id).join(", ")
                    : t("No workspaces have this offer")
                }
                meta={offer.future && <Status tone="quiet">{t("Includes future workspaces")}</Status>}
                onOpen={() => setEditing(offer)}
              />
            ))}
          </List>
        )}
      </Load>
    </Dialog>
  );
}

function EditOffer({ offer, onClose }: { offer: Offer; onClose: () => void }) {
  const query = useOp("workspaces.list", {});
  const [ids, setIds] = useState(() => offer.workspaces.map((space) => space.workspace_id));
  const [future, setFuture] = useState(offer.future);
  const save = useAction("mcp.offer_assign", { quiet: true, onSuccess: onClose });
  const remove = useAction("mcp.offer_remove", { quiet: true, onSuccess: onClose });
  const busy = save.isPending || remove.isPending;
  const existing = new Map(offer.workspaces.map((space) => [space.workspace_id, space]));
  const choices: WorkspaceChoice[] = (query.data ?? [])
    .filter((space) => space.state === "active" || existing.has(space.id))
    .map((space) => ({
      id: space.id,
      name: space.name,
      status: space.state === "active" ? undefined : t("Archived"),
    }));
  for (const space of offer.workspaces) {
    if (!choices.some((choice) => choice.id === space.workspace_id)) {
      choices.push({
        id: space.workspace_id,
        name: space.name ?? space.workspace_id,
        status: t("Workspace unavailable"),
      });
    }
  }
  const selected = choices.map((choice) => {
    const space = existing.get(choice.id);
    return {
      ...choice,
      status:
        choice.status ??
        (space && (space.on ? t("On") : space.set_up ? t("Switched off") : t("Awaiting setup"))),
    };
  });
  const stale = (save.error ?? remove.error)?.code === "conflict";
  return (
    <Dialog
      open
      title={offer.title}
      onOpenChange={(open) => !open && !busy && onClose()}
      width="lg"
      actions={
        <>
          <Button disabled={busy} onClick={onClose}>
            {t("Back")}
          </Button>
          <Button
            kind="danger"
            disabled={busy || stale}
            busy={remove.isPending}
            onClick={async () => {
              const yes = await confirm({
                title: t("Remove this offer?"),
                about: t(
                  "This takes the offer back everywhere and switches off every server set up from it.",
                ),
                action: t("Remove offer"),
                danger: true,
              });
              if (yes) {
                save.reset();
                remove.mutate({ id: offer.id, seen: offer.version });
              }
            }}
          >
            {t("Remove offer")}
          </Button>
          <Button
            kind="primary"
            disabled={busy || stale || !query.data}
            busy={save.isPending}
            onClick={() => {
              remove.reset();
              save.mutate({ id: offer.id, seen: offer.version, workspaces: ids, future });
            }}
          >
            {t("Save workspaces")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <OfferDetails transport={offer.transport} tools={offer.tools} />
        <p className="text-fg2">
          {t("Clearing a workspace takes back its offer and switches off its installed servers.")}
        </p>
        <Load query={query}>
          {() => (
            <WorkspaceChoices
              choices={selected}
              ids={ids}
              setIds={setIds}
              future={future}
              setFuture={setFuture}
              disabled={busy || stale}
            />
          )}
        </Load>
        {(save.error ?? remove.error) && <ErrorNote error={(save.error ?? remove.error)!} />}
      </div>
    </Dialog>
  );
}

export function WorkspaceChoices({
  choices,
  ids,
  setIds,
  future,
  setFuture,
  disabled,
}: {
  choices: WorkspaceChoice[];
  ids: string[];
  setIds: (ids: string[]) => void;
  future: boolean;
  setFuture: (future: boolean) => void;
  disabled: boolean;
}) {
  return (
    <fieldset className="space-y-2">
      <legend className="font-medium">{t("Workspaces")}</legend>
      {choices.map(({ id, name, status }) => (
        <div key={id} className="flex flex-wrap items-center justify-between gap-2">
          <Checkbox
            label={name}
            checked={ids.includes(id)}
            disabled={disabled}
            onChange={(on) => setIds(on ? [...ids, id] : ids.filter((current) => current !== id))}
          />
          {status && <span className="text-sm text-fg2">{status}</span>}
        </div>
      ))}
      <Checkbox
        label={t("Also offer to future workspaces")}
        checked={future}
        onChange={setFuture}
        disabled={disabled}
      />
    </fieldset>
  );
}
