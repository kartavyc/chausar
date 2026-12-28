/** A live link is an address, never a credential. It uses the viewer's own paired session. */
import { useQuery } from "@tanstack/react-query";
import { Radio } from "lucide-react";
import { useState } from "react";
import { hasPins } from "./pinned";
import type { Dashboard, Device } from "@/contracts";
import {
  asError,
  opQuery,
  useAction,
  useCall,
  useCurrentServer,
  useEngine,
  useHas,
  useOp,
  useWorkspace,
  WorkspaceProvider,
} from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  Empty,
  ErrorNote,
  IconButton,
  Input,
  List,
  Load,
  Page,
  Row,
  Waiting,
  confirm,
  toast,
  toastError,
} from "@/kit";
import { useOwner } from "@/shell/role";
import { go, usePlace } from "@/shell/router";
import { Show } from "./present";

/** Recheck access after every reconnect. A workspace change closes existing device sockets. */
export function LiveDashboard({ id }: { id: string }) {
  const { query } = usePlace();
  const requested = query.get("workspace");
  const current = useWorkspace();
  const workspaces = useQuery({
    ...opQuery(useEngine(), null, "workspaces.list", {}),
    refetchOnMount: "always",
  });
  if (workspaces.error)
    return <ErrorNote error={asError(workspaces.error)} onRetry={() => void workspaces.refetch()} />;
  if (!workspaces.isFetchedAfterMount) return <Waiting />;
  const workspace = workspaces.data?.find((w) => w.id === requested && w.state === "active");
  if (!workspace) return <Unavailable />;
  // A display in another window must not change the workspace the person is using elsewhere.
  return (
    <WorkspaceProvider workspace={workspace}>
      <LiveBoard
        key={JSON.stringify([workspace.id, id, query.get("page")])}
        id={id}
        page={query.get("page")}
        here={current.id === workspace.id}
      />
    </WorkspaceProvider>
  );
}

function Unavailable() {
  return (
    <Page title={t("Live dashboard")} up={{ to: "/dashboards", label: t("Dashboards") }}>
      <Empty title={t("This live dashboard is unavailable")}>
        {t("Ask the owner to check this device’s workspace access and the link.")}
      </Empty>
    </Page>
  );
}

function LiveBoard({ id, page, here }: { id: string; page: string | null; here: boolean }) {
  const ws = useWorkspace();
  const dash = useQuery({
    ...opQuery(useEngine(), ws.id, "dashboards.get", { id }, ["devices", "workspaces"]),
    refetchOnMount: "always",
    refetchInterval: 15_000,
  });
  if (dash.error) {
    const error = asError(dash.error);
    if (error.code === "not_found" || error.code === "denied") return <Unavailable />;
    return <ErrorNote error={error} onRetry={() => void dash.refetch()} />;
  }
  if (!dash.isFetchedAfterMount || !dash.data) return <Waiting />;
  const start = page ? dash.data.pages.find((p) => p.id === page) : dash.data.pages[0];
  if (!start) return <Unavailable />;
  const back = here
    ? `/dashboards/${encodeURIComponent(id)}${page ? "?page=" + encodeURIComponent(page) : ""}`
    : "/dashboards";
  return (
    <Show d={dash.data} start={start} liveWorkspace={ws.name} close={() => go(back, { replace: true })} />
  );
}

export function LiveButton({ dashboard, page }: { dashboard: Dashboard; page?: string }) {
  const [open, set] = useState(false);
  const owner = useOwner();
  if (!owner) return null;
  return (
    <>
      <IconButton icon={Radio} label={t("Share live dashboard")} onClick={() => set(true)} />
      {open && <LiveLink dashboard={dashboard} page={page} close={() => set(false)} />}
    </>
  );
}

function LiveLink({ dashboard, page, close }: { dashboard: Dashboard; page?: string; close: () => void }) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const [failed, setFailed] = useState(false);
  const canManage = useHas("devices.list");
  const url = new URL("/dashboards/" + encodeURIComponent(dashboard.id), new URL(server.url).origin);
  url.searchParams.set("live", "1");
  url.searchParams.set("workspace", ws.id);
  if (page) url.searchParams.set("page", page);
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(url.href);
      setFailed(false);
      toast(t("Link copied"));
    } catch {
      setFailed(true);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Share live dashboard")}
      about={
        dashboard.restricted
          ? t("This link opens the page on paired devices with review access.")
          : t(
              "This link opens a live presentation for devices already paired with {name}. It gives no new access.",
              { name: ws.name },
            )
      }
      actions={
        <>
          <Button
            onClick={() => {
              close();
              go(url.pathname + url.search);
            }}
          >
            {t("Preview live view")}
          </Button>
          <Button kind="primary" onClick={() => void copy()}>
            {t("Copy live link")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="space-y-2">
          <Input
            readOnly
            value={url.href}
            aria-label={t("Live dashboard link")}
            onFocus={(e) => e.currentTarget.select()}
          />
          {failed && <p role="alert">{t("Select the link above and copy it manually.")}</p>}
          {local && (
            <p className="text-sm text-fg2">
              {t(
                "This address works only on this computer. For another device, open Chausar at its shared address first.",
              )}
            </p>
          )}
          <p className="text-sm text-fg2">
            {hasPins(dashboard)
              ? t("Live viewers can see pinned rows. Those figures stay fixed until the reply is removed.")
              : t("Figures refresh as records change. A read-only snapshot keeps its original numbers.")}
          </p>
        </div>
        {canManage && !dashboard.restricted && <Viewers />}
      </div>
    </Dialog>
  );
}

function Viewers() {
  const ws = useWorkspace();
  const devices = useOp("devices.list", {}, { every: 30_000 });
  const canRemove = useHas("devices.revoke");
  const canLimit = useHas("devices.set_workspaces");
  const call = useCall();
  const [checking, set] = useState(false);
  const done = () => {
    void devices.refetch();
    toast(t("Viewer access removed"));
  };
  const revoke = useAction("devices.revoke", { onSuccess: done });
  const limit = useAction("devices.set_workspaces", { onSuccess: done });
  const busy = checking || revoke.isPending || limit.isPending;
  const hasAccess = (d: Device) =>
    !d.revoked_at && d.role === "viewer" && (!d.workspaces || d.workspaces.includes(ws.id));
  async function remove(d: Device) {
    const other = d.workspaces?.filter((id) => id !== ws.id);
    const scoped = Boolean(other?.length);
    const yes = await confirm({
      title: t("Remove access for {name}?", { name: d.name }),
      about: scoped
        ? t("This device loses access to the entire {name} workspace. Its other workspaces stay available.", {
            name: ws.name,
          })
        : t("This signs the device out of every workspace. It will need a new pairing code to reconnect."),
      action: scoped ? t("Remove workspace access") : t("Disconnect device"),
      danger: true,
    });
    if (!yes) return;
    // Do not grant back another workspace if the owner narrowed the scope in another window.
    set(true);
    try {
      const latest = (await call("devices.list", {})).find((item) => item.id === d.id);
      if (
        !latest ||
        !hasAccess(latest) ||
        d.name !== latest.name ||
        JSON.stringify(latest.workspaces) !== JSON.stringify(d.workspaces)
      ) {
        toast(t("Device access changed. Review the updated list."));
        void devices.refetch();
        return;
      }
      if (scoped) limit.mutate({ id: d.id, workspaces: other });
      else revoke.mutate({ id: d.id });
    } catch (e) {
      toastError(asError(e));
    } finally {
      set(false);
    }
  }
  return (
    <section aria-label={t("Paired viewers")} className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-medium">{t("Paired viewers")}</h3>
        <Button size="sm" onClick={() => go("/settings/devices")}>
          {t("Manage devices")}
        </Button>
      </div>
      <p className="text-sm text-fg2">
        {t("A viewer can read the whole workspace. Owners and team members keep their existing access.")}
      </p>
      <Load
        query={devices}
        isEmpty={(all) => !all.some(hasAccess)}
        empty={<p className="text-sm text-mute">{t("No viewer devices for this workspace.")}</p>}
      >
        {(all) => (
          <List>
            {all.filter(hasAccess).map((d) => (
              <Row
                key={d.id}
                title={d.name}
                sub={
                  d.workspaces
                    ? d.workspaces.length === 1
                      ? t("Only this workspace")
                      : t("{n} workspaces", { n: d.workspaces.length })
                    : t("Every workspace")
                }
                meta={
                  (d.workspaces && d.workspaces.length > 1 ? canLimit : canRemove) && (
                    <Button
                      size="sm"
                      disabled={busy}
                      aria-label={t("Remove access for {name}", { name: d.name })}
                      onClick={() => void remove(d)}
                    >
                      {t("Remove access")}
                    </Button>
                  )
                }
              />
            ))}
          </List>
        )}
      </Load>
    </section>
  );
}
