import { chooseServer, serverLabel } from "@/shell/server-choice";
import { workspaceName } from "@/engine/workspace-name";
import { useComputerBindings } from "@/features/agents/computer-keys";
import { WorkspaceElsewhere } from "@/features/workspaces/elsewhere";
import { Join } from "./join";
import {
  ChartNoAxesColumn,
  ChevronsUpDown,
  ChevronRight,
  CreditCard,
  Download,
  Ellipsis,
  ExternalLink,
  type LucideIcon,
  Pin,
  PinOff,
  Plus,
  Search,
  Server,
  Settings,
  ShieldCheck,
} from "lucide-react";
import { type ReactNode, useState } from "react";
import {
  type OpName,
  useChosenWorkspace,
  useCurrentServer,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
} from "@/engine";
import { canConnect, usePrivateOnly } from "@/engine/network";
import { servers } from "@/engine/servers";
import { useCommands } from "./commands";
import { t } from "@/i18n";
import { Logo } from "@/kit/logo";
import { cx } from "@/kit/cx";
import { Keys } from "@/kit/keys";
import { ContextMenu, Menu, type MenuItem } from "@/kit/menu";
import { Tip } from "@/kit/overlay";
import { Count, Dot, Spinner } from "@/kit/status";
import { store, useStore } from "@/kit/store";
import { type Area, togglePin, useAreas } from "./areas";
import type { Group } from "./feature";
import { openSearch, ui } from "./layout";
import { Link, go, usePlace } from "./router";
import { useCan, useMay, useOwner } from "./role";
import { accountMenuExportScope } from "./account-menu-exports";
import { ActivityButton } from "./activity-switcher";
import { SidebarAgents } from "./sidebar-agents";
import { WorkspaceDialog } from "./workspace-dialog";

export function Sidebar({ rail, width }: { rail: boolean; width: number }) {
  return (
    <nav
      aria-label={t("Main")}
      className="flex min-h-0 shrink-0 flex-col bg-inner"
      style={{ width: rail ? 52 : width }}
    >
      <NavContent rail={rail} settingsShortcuts={!!window.__CHAUSAR__} />
    </nav>
  );
}

export function NavContent({
  rail = false,
  settingsShortcuts = false,
}: {
  rail?: boolean;
  settingsShortcuts?: boolean;
}) {
  const { data: operations } = useOperations();
  const can = useCan();
  // Engine support alone does not make a page readable on a restricted login.
  // A viewer can still open a page whose editing operations are unavailable.
  const areas = useAreas().filter((area) =>
    area.needs.every((op) => operations?.get(op)?.effect !== "read" || can(op)),
  );
  const commands = useCommands();
  const shortcut = (id: string) => commands.find((c) => c.id === id)?.shortcut;
  const group = (g: Group) => areas.filter((a) => a.group === g);
  // A heading over nothing says nothing: areas without one wait together under "More".
  const bare = (["run", "setup"] as const).filter((g) => !group(g).some((a) => a.shown));
  const rest = areas.filter(
    (a) =>
      !a.shown && ((rail && a.group !== undefined) || a.group === "top" || bare.some((g) => g === a.group)),
  );
  return (
    <>
      <div
        className={cx(
          "flex h-16 shrink-0 items-center [@media(max-height:780px)]:h-14",
          rail ? "justify-center" : "px-2",
        )}
        data-tauri-drag-region
      >
        <WorkspaceSwitcher rail={rail} />
      </div>
      <div className="@container min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-2 pb-3 [@media(max-height:780px)]:pb-1">
        <NavButton
          rail={rail}
          icon={<Search size={17} strokeWidth={1.75} aria-hidden />}
          label={t("Search")}
          shortcut={shortcut("search")}
          onClick={() => openSearch()}
        />
        <Items areas={group("top")} rail={rail} className="mt-3 [@media(max-height:780px)]:mt-1" />
        <ActivityButton rail={rail} />
        <SidebarAgents rail={rail} />
        <Cluster group="run" title={t("Run")} areas={group("run")} rail={rail} />
        <Cluster group="setup" title={t("Set up")} areas={group("setup")} rail={rail} />
        {rest.length > 0 && (
          <div className="mt-4">
            <More areas={rest} rail={rail} />
          </div>
        )}
      </div>
      <div className="shrink-0 border-t border-line px-2 py-2 [@media(max-height:780px)]:py-1.5">
        <Connection rail={rail} />
        <SettingsLinks rail={rail} shortcuts={settingsShortcuts} />
      </div>
    </>
  );
}

// Only these static display preferences are shared between windows. Never save names or activity.
const folded = store("chausar.sidebar.groups", { run: false, setup: false });

function Cluster({
  group,
  title,
  areas,
  rail,
}: {
  group: "run" | "setup";
  title: string;
  areas: Area[];
  rail: boolean;
}) {
  const closed = useStore(folded, (s) => s[group] === true) && !rail;
  if (!areas.some((a) => a.shown)) return null;
  const kept = (a: Area) => a.shown && (!closed || a.active || a.pinned);
  const waiting = areas.filter((a) => !kept(a));
  return (
    <section aria-label={title} className="mt-4 [@media(max-height:780px)]:mt-1">
      <header
        className={cx(
          "flex h-7 items-center touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6",
          !rail && "pr-1",
        )}
      >
        {rail ? (
          <span className="mx-auto h-px w-5 bg-line-strong" aria-hidden />
        ) : (
          <h2 className="flex-1 text-sm font-medium text-mute">
            <button
              type="button"
              aria-expanded={!closed}
              onClick={() => folded.set((s) => ({ ...s, [group]: !closed }))}
              className="flex h-7 w-full items-center gap-1 rounded-md px-1.5 hover:bg-hover hover:text-fg touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6"
            >
              <ChevronRight
                size={13}
                aria-hidden
                className={cx("transition-transform", !closed && "rotate-90")}
              />
              {title}
            </button>
          </h2>
        )}
        {!rail && waiting.length > 0 && <More title={title} areas={waiting} />}
      </header>
      <Items areas={areas.filter(kept)} rail={rail} />
    </section>
  );
}

/** Additional destinations and the unpinned links of a folded section. */
function More({ title, areas, rail = false }: { title?: string; areas: Area[]; rail?: boolean }) {
  return (
    <Menu
      align="start"
      side="right"
      label={title ?? t("More")}
      items={areas.map((a) => ({
        label: t(a.title),
        icon: a.icon,
        onSelect: () => {
          ui.set((v) => ({ ...v, nav: false }));
          go(a.path);
        },
      }))}
      trigger={
        title ? (
          <button
            type="button"
            aria-label={t("More in {group}", { group: title })}
            className="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-sm font-medium text-fg2 hover:bg-press hover:text-fg touch:h-10"
          >
            {t("More")} <Ellipsis size={13} aria-hidden />
          </button>
        ) : (
          <button type="button" aria-label={t("More")} className={itemLook(rail, false)}>
            <Ellipsis size={17} aria-hidden className="shrink-0 text-mute" />
            {!rail && t("More")}
          </button>
        )
      }
    />
  );
}

function Items({ areas, rail, className }: { areas: Area[]; rail: boolean; className?: string }) {
  return (
    <ul className={cx("flex flex-col gap-px", className)}>
      {areas
        .filter((a) => a.shown)
        .map((a) => (
          <AreaItem key={a.id} area={a} rail={rail} />
        ))}
    </ul>
  );
}

const none = () => 0;
function AreaItem({ area, rail }: { area: Area; rail: boolean }) {
  const useBadge = area.useBadge ?? none;
  const n = useBadge();
  const Icon = area.icon;
  const menu: MenuItem[] = [
    { label: t("Open in new window"), icon: ExternalLink, onSelect: () => window.open(area.path, "_blank") },
    (area.group === "run" || area.group === "setup") && {
      label: area.pinned ? t("Unpin") : t("Keep in sidebar"),
      icon: area.pinned ? PinOff : Pin,
      onSelect: () => togglePin(area.id),
    },
  ];
  const link = (
    <Link
      to={area.path}
      aria-current={area.active ? "page" : undefined}
      aria-label={rail ? t(area.title) : undefined}
      onClick={() => ui.set((v) => ({ ...v, nav: false }))}
      className={itemLook(rail, area.active)}
    >
      <Icon
        size={17}
        strokeWidth={area.active ? 2.1 : 1.7}
        aria-hidden
        className={cx("shrink-0", area.active ? "text-accent-text" : "text-mute")}
      />
      {!rail && <span className="min-w-0 flex-1 truncate">{t(area.title)}</span>}
      {!rail && area.pinned && <Pin size={12} className="shrink-0 text-mute" aria-hidden />}
      {n > 0 && (rail ? <Dot className="absolute right-1.5 top-1.5" /> : <Count n={n} />)}
      {n > 0 && <span className="sr-only">{t("{n} need you", { n })}</span>}
    </Link>
  );
  return (
    <li className="relative">
      <ContextMenu items={menu}>
        <span className="block">
          {rail ? (
            <Tip text={t(area.title)} side="right">
              {link}
            </Tip>
          ) : (
            link
          )}
        </span>
      </ContextMenu>
    </li>
  );
}
const itemLook = (rail: boolean, active: boolean) =>
  cx(
    "relative flex h-[2.125rem] [@media(max-height:780px)_and_(pointer:fine)]:h-[1.875rem] w-full items-center gap-3 rounded-lg text-left transition-colors touch:h-11",
    rail ? "justify-center" : "px-2.5",
    active
      ? "bg-surface font-semibold text-fg shadow-sm ring-1 ring-inset ring-line"
      : "text-fg2 hover:bg-hover hover:text-fg",
  );

function NavButton({
  rail,
  icon,
  label,
  shortcut,
  onClick,
}: {
  rail: boolean;
  icon: ReactNode;
  label: string;
  shortcut?: string;
  onClick: () => void;
}) {
  const button = (
    <button
      type="button"
      aria-label={rail ? label : undefined}
      onClick={onClick}
      className={cx(itemLook(rail, false), !rail && "border border-line bg-surface text-mute shadow-xs")}
    >
      <span className="shrink-0 text-mute">{icon}</span>
      {!rail && <span className="min-w-0 flex-1 truncate">{label}</span>}
      {!rail && shortcut && <Keys combo={shortcut} className="touch:hidden" />}
    </button>
  );
  return rail ? (
    <Tip text={label} side="right">
      {button}
    </Tip>
  ) : (
    button
  );
}

const ownerSettingsLinks = [
  { to: "/settings/usage", label: "AI usage", icon: ChartNoAxesColumn, needs: "usage.summary" },
  { to: "/settings/billing", label: "Plans and credits", icon: CreditCard, needs: "billing.connection" },
  { to: "/settings/servers", label: "Servers", icon: Server, needs: "servers.list" },
] satisfies { to: string; label: string; icon: LucideIcon; needs: OpName }[];

function SettingsLinks({ rail, shortcuts }: { rail: boolean; shortcuts: boolean }) {
  const { path } = usePlace();
  const owner = useOwner();
  const { data: ops } = useOperations();
  const visible = shortcuts && owner ? ownerSettingsLinks.filter(({ needs }) => ops?.has(needs)) : [];
  const current = path.replace(/\/$/, "");
  const active =
    visible.find(({ to }) => to === current)?.to ??
    (current === "/settings" || current.startsWith("/settings/") ? "/settings" : undefined);
  return [...visible, { to: "/settings", label: "Settings", icon: Settings }].map(
    ({ to, label, icon: Icon }) => {
      const here = to === active;
      const title = t(label);
      const link = (
        <Link
          key={to}
          to={to}
          aria-current={here ? "page" : undefined}
          aria-label={rail ? title : undefined}
          className={itemLook(rail, here)}
        >
          <Icon
            size={17}
            strokeWidth={1.75}
            aria-hidden
            className={cx("shrink-0", here ? "text-accent-text" : "text-mute")}
          />
          {!rail && <span className="truncate">{title}</span>}
        </Link>
      );
      return rail ? (
        <Tip key={to} text={title} side="right">
          {link}
        </Tip>
      ) : (
        link
      );
    },
  );
}

/** Quiet while connected. */
function Connection({ rail }: { rail: boolean }) {
  const status = useStatus();
  const server = useCurrentServer();
  if (status.state === "online") return null;
  return (
    <div className={cx("flex h-8 items-center gap-2.5 text-sm text-fg2", rail ? "justify-center" : "px-2.5")}>
      <Spinner />
      {!rail && <span className="truncate">{t("Connecting to {name}", { name: server.name })}</span>}
    </div>
  );
}

function WorkspaceSwitcher({ rail }: { rail: boolean }) {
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
    if (id === ws.id) return;
    choose(id);
    go("/");
  };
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
      items: known.map((s) => ({
        label: serverLabel(s),
        checked: s.id === here.id,
        disabled: !canConnect(s.url),
        onSelect: () => chooseServer(s),
      })),
    },
  ];
  return (
    <>
      <div
        className={cx(
          "relative flex min-w-0 items-center rounded-md hover:bg-hover",
          rail ? "w-9 justify-center" : "w-full gap-3 px-2",
        )}
      >
        {!rail && <Logo size={24} />}
        <div className={cx("min-w-0", !rail && "flex-1")}>
          {!rail && <span className="block text-lg font-semibold tracking-tight">Chausar</span>}
          {remote && !rail && (
            <span className="block truncate text-xs text-fg2" title={here.url}>
              {here.login ? serverLabel(here) : new URL(here.url).host}
            </span>
          )}
          <Menu
            align="start"
            label={t("Workspaces")}
            items={items}
            trigger={
              <button
                type="button"
                aria-label={t("Workspace: {name}", { name: workspaceName(ws, all.data) })}
                className={cx(
                  "flex min-w-0 items-center rounded-md text-left after:absolute after:inset-0 after:rounded-md",
                  rail ? "size-9 justify-center" : "w-full gap-2 text-sm text-mute",
                )}
              >
                {rail ? (
                  <Logo size={19} />
                ) : (
                  <>
                    <span className="flex-1 truncate">{workspaceName(ws, all.data)}</span>
                    <ChevronsUpDown size={14} className="shrink-0" aria-hidden />
                  </>
                )}
              </button>
            }
          />
        </div>
      </div>
      {joining && <Join onClose={() => setJoining(false)} />}
      <WorkspaceDialog open={creating} onOpenChange={setCreating} onCreated={switchTo} />
      {elsewhere && <WorkspaceElsewhere onClose={() => setElsewhere(false)} />}
    </>
  );
}
