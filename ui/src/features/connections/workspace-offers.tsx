import { useEffect, useRef, useState } from "react";
import type { McpChosenTool, McpServer } from "@/contracts";
import { asError, EngineError, type Output, useAction, useCall, useHas, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, List, Load, Row, Section } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { OfferDetails, OfferTransport } from "./offer-details";
import { WorkspaceChoices } from "./offer-management";

export function OfferServer({ server, disabled }: { server: McpServer; disabled: boolean }) {
  const supported = useHas("mcp.offer_create");
  const [open, setOpen] = useState(false);
  if (!supported || server.offered || server.account_of || !server.tools.length) return null;
  return (
    <>
      <Button size="sm" disabled={disabled} onClick={() => setOpen(true)}>
        {t("Offer to workspaces")}
      </Button>
      {open && <CreateOffer server={server} onClose={() => setOpen(false)} />}
    </>
  );
}

function CreateOffer({ server, onClose }: { server: McpServer; onClose: () => void }) {
  const spaces = useOp("workspaces.list", {});
  const save = useAction("mcp.offer_create", { quiet: true, onSuccess: onClose });
  const [picked, setPicked] = useState<McpChosenTool[]>([]);
  const [ids, setIds] = useState<string[]>([]);
  const [future, setFuture] = useState(false);
  const tools = server.tools.filter((tool) => Boolean(tool.definition));
  const reviewing = new Map(picked.map((tool) => [tool.name, tool.definition]));
  const stale = picked.some(
    (tool) => !tools.some((current) => current.name === tool.name && current.definition === tool.definition),
  );
  const choices = (spaces.data ?? [])
    .filter((space) => space.state === "active" && space.id !== server.workspace_id)
    .map(({ id, name }) => ({ id, name }));
  return (
    <Dialog
      open
      title={t("Offer {name} to workspaces", { name: server.title })}
      about={t("Each workspace sets it up separately with its own credentials and permissions.")}
      onOpenChange={(open) => !open && !save.isPending && onClose()}
      width="lg"
      actions={
        <Button
          kind="primary"
          disabled={!spaces.data || !picked.length || (!ids.length && !future) || stale || save.isPending}
          busy={save.isPending}
          onClick={() =>
            save.mutate({
              id: server.id,
              tools: picked,
              workspaces: ids,
              future,
            })
          }
        >
          {t("Offer to workspaces")}
        </Button>
      }
    >
      <div className="space-y-4">
        <OfferTransport transport={server.transport} />
        <fieldset className="space-y-2">
          <legend className="font-medium">{t("Tools to offer")}</legend>
          {tools.map((tool) => (
            <div key={tool.name} className="wrap-anywhere">
              <Checkbox
                label={tool.name}
                checked={reviewing.get(tool.name) === tool.definition}
                disabled={save.isPending}
                onChange={(on) => {
                  const remaining = picked.filter((choice) => choice.name !== tool.name);
                  const { name, definition } = tool;
                  setPicked(on && definition ? [...remaining, { name, definition }] : remaining);
                }}
              />
              {tool.description && <p className="ml-6 text-sm text-fg2">{tool.description}</p>}
            </div>
          ))}
        </fieldset>
        {stale && (
          <ErrorNote
            error={{ message: t("The server’s tools changed. Choose them again.") }}
            action={
              <Button size="sm" onClick={() => setPicked([])}>
                {t("Clear selection")}
              </Button>
            }
          />
        )}
        <Load query={spaces}>
          {() => (
            <WorkspaceChoices
              choices={choices}
              ids={ids}
              setIds={setIds}
              future={future}
              setFuture={setFuture}
              disabled={save.isPending}
            />
          )}
        </Load>
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

type Offered = Output<"mcp.offered">[number];

// A workspace may be connected to another engine version. Reject the whole
// response before making any of its grants selectable.
function validOffer(offer: Offered): boolean {
  if (
    !offer ||
    typeof offer.title !== "string" ||
    typeof offer.id !== "string" ||
    typeof offer.grant !== "string"
  )
    return false;
  const { transport, tools } = offer;
  if (
    !Array.isArray(tools) ||
    !tools.every(
      (tool) =>
        tool &&
        typeof tool.name === "string" &&
        typeof tool.definition === "string" &&
        (tool.description == null || typeof tool.description === "string") &&
        (tool.effect == null || typeof tool.effect === "string"),
    )
  )
    return false;
  if (transport?.kind === "http") return typeof transport.url === "string";
  return (
    transport?.kind === "stdio" &&
    typeof transport.command === "string" &&
    (transport.cwd == null || typeof transport.cwd === "string") &&
    (transport.args == null ||
      (Array.isArray(transport.args) && transport.args.every((arg) => typeof arg === "string")))
  );
}

export function OfferedHere({ filter }: { filter: string }) {
  const owner = useOwner();
  const supported = useHasAll(["mcp.offered", "mcp.offer_set_up"]);
  const query = useOp(
    "mcp.offered",
    {},
    {
      enabled: owner === true && supported,
      topics: ["mcp_offers", "mcp_servers"],
      select: (offers) => {
        if (!Array.isArray(offers) || !offers.every(validOffer)) {
          throw new EngineError({ code: "internal", message: t("Something went wrong.") });
        }
        return offers;
      },
    },
  );
  const [open, setOpen] = useState<Offered | null>(null);
  const items = (query.data ?? []).filter((offer) =>
    [offer.title, ...offer.tools.map((tool) => tool.name)].some((s) =>
      s.toLowerCase().includes(filter.toLowerCase()),
    ),
  );
  if (!owner || !supported || (!items.length && !query.error && !open)) return null;
  return (
    <Section title={t("Offered to this workspace")}>
      {query.error && <ErrorNote error={query.error} onRetry={() => void query.refetch()} />}
      <List>
        {items.map((offer) => (
          <Row
            key={offer.grant}
            title={offer.title}
            sub={offer.tools.map((tool) => tool.name).join(", ")}
            stack
            showActions
            actions={
              <Button size="sm" onClick={() => setOpen(offer)}>
                {t("Set up here")}
              </Button>
            }
          />
        ))}
      </List>
      {open && <SetUpOffer offer={open} onClose={() => setOpen(null)} />}
    </Section>
  );
}

function SetUpOffer({ offer, onClose }: { offer: Offered; onClose: () => void }) {
  const call = useCall();
  const names = Object.keys(
    (offer.transport.kind === "http" ? offer.transport.headers : offer.transport.env) ?? {},
  );
  const [values, setValues] = useState(() => new Map<string, string>());
  const [error, setError] = useState<EngineError>();
  const [busy, setBusy] = useState(false);
  const request = useRef<AbortController | null>(null);
  useEffect(() => () => request.current?.abort(), [call]);
  async function setUp() {
    const run = new AbortController();
    request.current = run;
    setBusy(true);
    setError(undefined);
    try {
      const result = await call(
        "mcp.offer_set_up",
        { id: offer.id, grant: offer.grant, values: Object.fromEntries(values) },
        run.signal,
      );
      if (run.signal.aborted) return;
      onClose();
      openPanel("mcp", result.id);
    } catch (e) {
      if (run.signal.aborted) return;
      setValues(new Map());
      setError(asError(e));
      setBusy(false);
    }
  }
  return (
    <Dialog
      open
      title={t("Set up {name} here", { name: offer.title })}
      about={t("This adds the listed tools to this workspace. Use credentials for this workspace.")}
      onOpenChange={(open) => !open && !busy && onClose()}
      width="lg"
      actions={
        <Button
          kind="primary"
          busy={busy}
          disabled={busy || names.some((name) => !values.get(name)?.trim())}
          onClick={() => void setUp()}
        >
          {t("Set up here")}
        </Button>
      }
    >
      <div className="space-y-4">
        <OfferDetails transport={offer.transport} tools={offer.tools} />
        {names.map((name) => (
          <Field key={name} label={name}>
            <Input
              type="password"
              autoComplete="off"
              disabled={busy}
              value={values.get(name) ?? ""}
              onChange={(event) => setValues(new Map(values).set(name, event.currentTarget.value))}
            />
          </Field>
        ))}
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
