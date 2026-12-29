import { ChartNoAxesColumn, CreditCard, type LucideIcon, Server, Settings } from "lucide-react";
import { type OpName, useOperations } from "@/engine";
import { t } from "@/i18n";
import { cx } from "@/kit/cx";
import { Tip } from "@/kit/overlay";
import { ui } from "./layout";
import { SidebarLimits } from "./sidebar-limits";
import { useOwner } from "./role";
import { Link, usePlace } from "./router";

export const itemLook = (rail: boolean, active: boolean) =>
  cx(
    typeof window !== "undefined" && window.__CHAUSAR__
      ? "h-9 [@media(max-height:780px)_and_(pointer:fine)]:h-8"
      : "h-[2.125rem] [@media(max-height:780px)_and_(pointer:fine)]:h-[1.875rem]",
    "relative flex w-full items-center gap-3 rounded-lg text-left transition-colors duration-150 motion-reduce:transition-none touch:h-11",
    rail ? "justify-center" : "px-2.5",
    active
      ? "bg-surface font-semibold text-fg shadow-sm ring-1 ring-inset ring-line"
      : "text-fg2 hover:bg-hover hover:text-fg",
  );

const ownerSettingsLinks = [
  { to: "/settings/usage", label: "AI usage", icon: ChartNoAxesColumn, needs: "usage.summary" },
  { to: "/settings/billing", label: "Plans and credits", icon: CreditCard, needs: "billing.connection" },
  { to: "/settings/servers", label: "Servers", icon: Server, needs: "servers.list" },
] satisfies { to: string; label: string; icon: LucideIcon; needs: OpName }[];

export function useSettingsLinks(shortcuts: boolean) {
  const { path } = usePlace();
  const owner = useOwner();
  const { data: ops, error } = useOperations();
  const visible = shortcuts && owner ? ownerSettingsLinks.filter(({ needs }) => ops?.has(needs)) : [];
  const current = path.replace(/\/$/, "");
  const active =
    visible.find(({ to }) => to === current)?.to ??
    (current === "/settings" || current.startsWith("/settings/") ? "/settings" : undefined);
  return { visible, active, limits: !error && ops?.has("providers.list") };
}

export type SettingsState = ReturnType<typeof useSettingsLinks>;
export function SettingsLinks({
  rail,
  settings,
  main = false,
  expanded = false,
}: {
  rail: boolean;
  settings: SettingsState;
  main?: boolean;
  expanded?: boolean;
}) {
  const { visible, active } = settings;
  const links = main
    ? [{ to: "/settings", label: "Settings", icon: Settings }]
    : visible.filter((s) => expanded || s.to === active);
  return links.map(({ to, label, icon: Icon }) => {
    const here = to === active;
    const title = t(label);
    const link = (
      <Link
        key={to}
        to={to}
        onClick={() => ui.set((v) => ({ ...v, nav: false }))}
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
    const destination = rail ? (
      <Tip key={to} text={title} side="right">
        {link}
      </Tip>
    ) : (
      link
    );
    if (to !== "/settings/usage" || !settings.limits) return destination;
    return (
      <div key={to} className={cx("flex items-center", rail ? "flex-col" : "[&_a]:min-w-0")}>
        {destination}
        <SidebarLimits />
      </div>
    );
  });
}
