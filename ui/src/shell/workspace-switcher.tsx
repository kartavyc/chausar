import { ChevronsUpDown, Download, Plus, Server, ShieldCheck } from "lucide-react";
import { useState } from "react";
import {
  useChosenWorkspace,
  useCurrentServer,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
} from "@/engine";
import { canConnect, usePrivateOnly } from "@/engine/network";
import { servers } from "@/engine/servers";
import { workspaceName } from "@/engine/workspace-name";
import { useComputerBindings, local } from "@/features/agents/computer-keys";
import { previousAddress } from "@/features/agents/computer-list";
import { WorkspaceElsewhere } from "@/features/workspaces/elsewhere";
import { t } from "@/i18n";
import { Logo } from "@/kit/logo";
import { cx } from "@/kit/cx";
import { Menu, type MenuItem } from "@/kit/menu";
import { useStore } from "@/kit/store";
import { accountMenuExportScope } from "./account-menu-exports";
import { Join } from "./join";
import { ui } from "./layout";
import { useMay } from "./role";
import { go } from "./router";
import { chooseServer, serverLabel } from "./server-choice";
import { WorkspaceDialog } from "./workspace-dialog";

export function WorkspaceSwitcher({ rail }: { rail: boolean }) {
  const ws = useWorkspace();
  const [, choose] = useChosenWorkspace();
  const all = useOp("workspaces.list", {});
  const { servers: known } = useStore(servers);
  usePrivateOnly();
  const here = useCurrentServer();
  const status = useStatus();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const { data: ops } = useOperations();
  const [joining, setJoining] = useState(false);
  const [creating, setCreating] = useState(false);
  const makes = useMay("workspaces.create");
  const computers = useComputerBindings();
  const [elsewhere, setElsewhere] = useState(false);
  const { remote, actions: exportActions } = accountMenuExportScope({
    online: status.state === "online",
    me: status.state === "online" && !me.error ? me.data : undefined,
    server: here,
    host: window.__CHAUSAR__,
    pageOrigin: window.location?.origin,
    ops,
  });
  const switchTo = (id: string) => {
    ui.set((v) => ({ ...v, nav: false }));
    if (id === ws.id) return;
    choose(id);
    go("/");
  };
  const desktop = window.__CHAUSAR__;
  const history = new Set(desktop ? known.filter((s) => previousAddress(s, desktop)) : []);
  const current = known.filter((s) => !history.has(s) && URL.canParse(s.url));
  const serverItems: MenuItem[] = [
    ...current.map((s) => ({
      label:
        desktop && local(s)
          ? t("This computer")
          : desktop && s.name === "This computer" && !s.login
            ? new URL(s.url).host
            : serverLabel(s),
      checked: s.id === here.id,
      disabled: !canConnect(s.url),
      onSelect: () => chooseServer(s),
    })),
    history.size > 0 && {
      label: t("Previous addresses"),
      items: [...history].map((s) => ({
        label: new URL(s.url).host,
        checked: s.id === here.id,
        disabled: s.token === desktop?.token || !canConnect(s.url),
        onSelect: () => chooseServer(s),
      })),
    },
  ];
  const items: MenuItem[] = [
    ...(all.data ?? [])
      .filter((w) => w.state === "active")
      .map((w) => ({
        label: workspaceName(w, all.data),
        checked: w.id === ws.id,
        onSelect: () => switchTo(w.id),
      })),
    "separator",
    // A teammate sees only the workspaces chosen for them, and makes none.
    makes && { label: t("New workspace"), icon: Plus, onSelect: () => setCreating(true) },
    // What this device may do differs by computer, so the dialog asks the one chosen.
    computers.some(({ server }) => server.id !== here.id) && {
      label: t("New workspace on another computer"),
      icon: Plus,
      onSelect: () => setElsewhere(true),
    },
    ...exportActions.map((action) => ({
      label: action.label,
      hint: action.hint,
      icon: action.kind === "workspace" ? Download : ShieldCheck,
      onSelect: () => {
        ui.set((v) => ({ ...v, nav: false }));
        go(action.path);
      },
    })),
    remote && { label: t("Server access and sign out"), onSelect: () => go("/settings/this-device") },
    { label: t("Join by invitation"), icon: Server, onSelect: () => setJoining(true) },
    known.length > 1 && {
      label: t("Server"),
      icon: Server,
      items: serverItems,
    },
  ];
  return (
    <>
      <Menu
        align="start"
        label={t("Workspaces")}
        items={items}
        trigger={
          <button
            type="button"
            aria-label={t("Workspace: {name}", { name: workspaceName(ws, all.data) })}
            title={workspaceName(ws, all.data)}
            className={cx(
              "flex min-w-0 items-center rounded-lg text-left transition-colors duration-150 hover:bg-hover motion-reduce:transition-none",
              rail ? "size-9 justify-center" : "w-full gap-2.5 px-2 py-1",
            )}
          >
            <Logo size={rail ? 19 : 22} />
            {!rail && (
              <>
                <span className="min-w-0 flex-1">
                  <bdi className="block truncate text-[1rem] font-semibold tracking-tight">
                    {workspaceName(ws, all.data)}
                  </bdi>
                  {remote && (here.login || !computers.some(({ server }) => server.id === here.id)) && (
                    <bdi className="block truncate text-xs text-fg2" title={here.url}>
                      {here.login ? serverLabel(here) : new URL(here.url).host}
                    </bdi>
                  )}
                </span>
                <ChevronsUpDown size={14} className="shrink-0 text-mute" aria-hidden />
              </>
            )}
          </button>
        }
      />
      {joining && <Join onClose={() => setJoining(false)} />}
      <WorkspaceDialog open={creating} onOpenChange={setCreating} onCreated={switchTo} />
      {elsewhere && <WorkspaceElsewhere onClose={() => setElsewhere(false)} />}
    </>
  );
}
