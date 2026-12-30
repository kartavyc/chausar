import {
  CircleArrowDown,
  ChevronRight,
  Ellipsis,
  ExternalLink,
  Pin,
  PinOff,
  Search,
  ToolCase,
} from "lucide-react";
import { type ReactNode, useId, useLayoutEffect, useRef } from "react";
import { useCurrentServer, useOp, useStatus } from "@/engine";
import { ComputerSwitcher } from "@/features/agents/computers";
import { useCommands } from "./commands";
import { t } from "@/i18n";
import { cx } from "@/kit/cx";
import { Keys } from "@/kit/keys";
import { ContextMenu, Menu, type MenuItem } from "@/kit/menu";
import { Tip } from "@/kit/overlay";
import { Count, Dot, Spinner } from "@/kit/status";
import { store, useStore } from "@/kit/store";
import { type Area, desktopDestinations, togglePin, useAreas } from "./areas";
import type { Group } from "./feature";
import { openSearch, ui } from "./layout";
import { Link, go } from "./router";
import { macWindow } from "./sidebar-mode";
import { itemLook, SettingsLinks, useSettingsLinks, type SettingsState } from "./sidebar-settings";
import { useDesktopUpdateNotice } from "./desktop-update";
import { goToSetting } from "@/features/settings/target";
import { WindowNavigation } from "./window-navigation";
import { ActivityButton } from "./activity-switcher";
import { WorkspaceSwitcher } from "./workspace-switcher";
import { RailPlan } from "./rail-plan";
import { SidebarAgents } from "./sidebar-agents";

export function Sidebar({ rail, width }: { rail: boolean; width: number }) {
  return (
    <nav
      data-window-chrome
      aria-label={t("Main")}
      className="flex min-h-0 shrink-0 flex-col bg-inner"
      style={{ width: rail ? 52 : width }}
    >
      {macWindow() && !rail && (
        <div
          data-tauri-drag-region
          className="flex min-h-[40px] shrink-0 items-center justify-end pl-[108px] pr-[3px] [&_button]:min-w-[24px] [&_button]:shrink [&_button]:text-fg2"
        >
          <WindowNavigation />
        </div>
      )}
      <NavContent rail={rail} desktop={!!window.__CHAUSAR__} />
    </nav>
  );
}

export function NavContent({
  rail = false,
  desktop = false,
  sheet = false,
}: {
  rail?: boolean;
  desktop?: boolean;
  sheet?: boolean;
}) {
  const areas = useAreas({ sidebar: true });
  const commands = useCommands();
  const scroll = useRef<HTMLDivElement>(null);
  const current = desktop ? desktopDestinations(areas).primary.find((a) => a.active)?.id : undefined;
  useLayoutEffect(() => {
    // Back from a specialist tool can leave every daily link above the viewport.
    // Only move on navigation, so exploring Tools never fights the scroll wheel.
    const pane = scroll.current;
    if (!pane || !current) return;
    pane.scrollTop = 0;
    pane.querySelector<HTMLElement>('[aria-current="page"]')?.scrollIntoView({ block: "nearest" });
  }, [current]);
  const settings = useSettingsLinks(desktop);
  const update = useDesktopUpdateNotice();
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
        className={cx("flex h-14 shrink-0 items-center", rail ? "justify-center" : "px-2")}
        data-tauri-drag-region
      >
        <WorkspaceSwitcher rail={rail} />
      </div>
      <div
        ref={scroll}
        className="@container min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-2 pb-3 [@media(max-height:780px)]:pb-1"
      >
        <NavButton
          rail={rail}
          icon={<Search size={17} strokeWidth={1.75} aria-hidden />}
          label={t("Search")}
          shortcut={shortcut("search")}
          onClick={() => {
            ui.set((v) => ({ ...v, nav: false }));
            openSearch();
          }}
        />
        {desktop ? (
          <DesktopDestinations areas={areas} rail={rail} settings={settings} />
        ) : (
          <>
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
          </>
        )}
      </div>
      <div className="shrink-0 border-t border-line px-2 py-2 [@media(max-height:780px)]:py-1.5">
        {settings.limits && settings.visible.some((s) => s.to === "/settings/usage") && (
          <RailPlan rail={rail} />
        )}
        <Connection rail={rail} />
        {desktop && !sheet && <ComputerSwitcher rail={rail} />}
        {update && (
          <NavButton
            rail={rail}
            label={update}
            icon={<CircleArrowDown size={17} className="text-accent-text" aria-hidden />}
            onClick={() => {
              ui.set((v) => ({ ...v, nav: false }));
              goToSetting("app-updates");
            }}
          />
        )}
        <SettingsLinks rail={rail} settings={settings} main />
      </div>
    </>
  );
}

// Keep the existing desktop disclosure preference independent of web groups.
export const pages = store("chausar.sidebar.pages", { expanded: false });

function DesktopDestinations({
  areas,
  rail,
  settings,
}: {
  areas: Area[];
  rail: boolean;
  settings: SettingsState;
}) {
  const open = useStore(pages, (s) => s.expanded === true);
  const trigger = useRef<HTMLButtonElement>(null);
  const id = useId();
  const { primary, tools, more, setup } = desktopDestinations(areas);
  const dashboards = useOp("dashboards.list", {}, { enabled: more.some((a) => a.id === "dashboards") });
  const hasTools = tools.length + more.length + setup.length + settings.visible.length > 0;
  const toolList = (links: Area[], heading?: string) =>
    links.length > 0 && (
      <>
        {open && !rail && heading && (
          <h2 className="px-2.5 pt-3 pb-1 text-xs font-medium text-mute">{heading}</h2>
        )}
        <ul className="flex flex-col gap-px">
          {links.map((a) => (
            <AreaItem
              key={a.id}
              area={a}
              rail={rail}
              label={a.id === "plans" ? t("Income plans") : undefined}
              folded={!open && !(a.id === "dashboards" && dashboards.data?.length && !dashboards.error)}
              pinButton={open && !rail}
            />
          ))}
        </ul>
      </>
    );
  const title = t("Tools");
  const toggle = (
    <button
      ref={trigger}
      type="button"
      aria-label={title}
      aria-controls={id}
      aria-expanded={open}
      className={cx(
        itemLook(rail, false),
        "aria-expanded:bg-hover aria-expanded:font-medium aria-expanded:text-fg",
      )}
      onClick={() => pages.set({ expanded: !open })}
    >
      <ToolCase size={17} strokeWidth={1.7} aria-hidden className="shrink-0 text-mute" />
      {!rail && (
        <>
          <span className="flex-1 truncate">{title}</span>
          <ChevronRight
            size={14}
            aria-hidden
            className={cx(
              "text-mute transition-transform duration-150 motion-reduce:transition-none",
              open && "rotate-90",
            )}
          />
        </>
      )}
    </button>
  );
  return (
    <>
      <ul className="mt-4 flex flex-col gap-1 [@media(max-height:780px)]:mt-3 [@media(max-height:780px)]:gap-0.5">
        {primary.map((a) => (
          <AreaItem key={a.id} area={a} rail={rail} fixed pinButton={open && !rail && a.pinned} />
        ))}
      </ul>
      {hasTools && (
        <div
          className="mt-3 [@media(max-height:780px)]:mt-2"
          role="group"
          aria-label={title}
          onKeyDown={(e) => {
            if (
              !open ||
              e.key !== "Escape" ||
              e.defaultPrevented ||
              e.nativeEvent.isComposing ||
              e.keyCode === 229 ||
              // Menus and reviews render in portals and handle their own Escape.
              !e.currentTarget.contains(e.target as Node)
            )
              return;
            e.preventDefault();
            pages.set({ expanded: false });
            trigger.current?.focus();
          }}
        >
          {rail ? (
            <Tip text={title} side="right">
              {toggle}
            </Tip>
          ) : (
            toggle
          )}
          <div id={id}>
            {open && <ActivityButton rail={rail} />}
            {toolList(tools)}
            {open && <SidebarAgents rail={rail} />}
            {toolList(more, t("More"))}
            {toolList(setup, t("Set up"))}
            <SettingsLinks rail={rail} settings={settings} expanded={open} />
          </div>
        </div>
      )}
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
function AreaItem({
  area,
  rail,
  label = t(area.title),
  folded = false,
  fixed = false,
  pinButton = false,
}: {
  area: Area;
  rail: boolean;
  label?: string;
  folded?: boolean;
  fixed?: boolean;
  pinButton?: boolean;
}) {
  const useBadge = area.useBadge ?? none;
  const n = useBadge();
  // Keep the badge hook mounted while folded. A request for attention
  // promotes the destination immediately, without persisting activity.
  if (folded && !area.pinned && !area.active && !n) return null;
  const Icon = area.icon;
  const menu: MenuItem[] = [
    { label: t("Open in new window"), icon: ExternalLink, onSelect: () => window.open(area.path, "_blank") },
    (fixed ? area.pinned : area.group !== "top") && {
      label: area.pinned ? t("Unpin") : t("Keep in sidebar"),
      icon: area.pinned ? PinOff : Pin,
      onSelect: () => togglePin(area.id),
    },
  ];
  const link = (
    <Link
      to={area.path}
      aria-current={area.active ? "page" : undefined}
      aria-label={rail ? label : undefined}
      aria-description={rail && n > 0 ? t("{n} need you", { n }) : undefined}
      title={rail ? undefined : label}
      onClick={() => ui.set((v) => ({ ...v, nav: false }))}
      className={cx(itemLook(rail, area.active), pinButton && "pr-8")}
    >
      <Icon
        size={17}
        strokeWidth={area.active ? 2.1 : 1.7}
        aria-hidden
        className={cx("shrink-0", area.active ? "text-accent-text" : "text-mute")}
      />
      {!rail && <span className="min-w-0 flex-1 truncate">{label}</span>}
      {!rail && !pinButton && area.pinned && <Pin size={12} className="shrink-0 text-mute" aria-hidden />}
      {n > 0 && (rail ? <Dot className="absolute right-1.5 top-1.5" /> : <Count n={n} />)}
      {n > 0 && <span className="sr-only">{t("{n} need you", { n })}</span>}
    </Link>
  );
  return (
    <li className="group/page relative">
      <ContextMenu items={menu}>
        <span className="block">
          {rail ? (
            <Tip text={label} side="right">
              {link}
            </Tip>
          ) : (
            link
          )}
        </span>
      </ContextMenu>
      {pinButton && (
        <button
          type="button"
          aria-label={area.pinned ? t("Unpin {page}", { page: label }) : t("Pin {page}", { page: label })}
          title={area.pinned ? t("Unpin") : t("Keep in sidebar")}
          onClick={() => togglePin(area.id)}
          className={cx(
            "absolute right-1 top-1/2 grid size-6 -translate-y-1/2 place-items-center rounded-md text-mute hover:bg-press hover:text-fg touch:size-8",
            !area.pinned &&
              "opacity-0 group-hover/page:opacity-100 group-focus-within/page:opacity-100 touch:opacity-100",
          )}
        >
          <Pin size={13} aria-hidden className={area.pinned ? "fill-current" : undefined} />
        </button>
      )}
    </li>
  );
}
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
