import { PanelRightOpen, CalendarDays, Plug } from "lucide-react";
import { useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { useAppAccess } from "@/features/connections/app-access";
import { dockWindow, hasDock } from "@/features/chat/dock-window";
import { Goal } from "./goal";
import { FollowUps } from "./follow-ups";
import { WorkReview } from "./work-review";
import { UseComputer } from "@/features/computer/start";

/** Calendar can be hidden in the sidebar. Other shortcuts only appear for tools in use. */
export function Desk({ fresh, talks }: { fresh: boolean; talks: boolean }) {
  const can = useCan();
  const calendar = useHasAll(["calendar.events", "calendar.book"]) && can("calendar.events");
  const connectors = useOp("connectors.list", {}, { enabled: can("connectors.list") });
  const servers = useOp("mcp.list", {}, { enabled: can("mcp.list"), topics: ["mcp_servers"] });
  const access = useAppAccess();
  const tools =
    (servers.isEnabled ? servers.data : undefined)?.filter(
      (s) => s.enabled && !s.asking && s.state === "ready",
    ) ?? [];
  const names = new Set([
    ...(connectors.data?.connectors ?? [])
      .filter(
        (c) =>
          c.connections.some((a) => a.state === "ready" && !!a.account && !a.orphaned && !a.belongs_to) ||
          access.ready(c.id, tools),
      )
      .map((c) => c.name),
    ...tools.map((s) => s.title || s.name),
  ]);
  const hints = Array.from(names).slice(0, 3).join(", ");
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-6 gap-y-4 @min-[52rem]:flex-col @min-[52rem]:items-stretch">
      <div className="-mx-2 flex flex-wrap gap-x-2 gap-y-1 @min-[52rem]:flex-col @min-[52rem]:items-start [&>button]:justify-start [&>button]:gap-2.5 [&>button]:border-transparent [&>button]:bg-transparent [&>button]:px-2 [&>button]:text-sm [&>button]:text-fg2 [&>button:hover]:bg-hover [&>button:hover]:text-fg">
        <FollowUps />
        <WorkReview fresh={fresh} />
        {talks && <UseComputer />}
        {calendar && (
          <Link
            to="/calendar"
            className="inline-flex min-h-8 items-center gap-2.5 rounded-md px-2 text-sm font-medium text-fg2 hover:text-fg hover:bg-hover touch:min-h-10"
          >
            <CalendarDays size={16} aria-hidden />
            {t("View calendar")}
          </Link>
        )}
        {hasDock() && (
          <Button
            size="sm"
            kind="ghost"
            icon={PanelRightOpen}
            title={t("Keep a small chat above other windows")}
            onClick={() => dockWindow({ action: "open" })}
          >
            {t("Agent dock")}
          </Button>
        )}
      </div>
      <Goal />
      {connectors.isEnabled && hints && (
        <Link
          to="/connections"
          className="flex min-w-0 items-center gap-2 rounded text-sm text-fg2 hover:text-fg hover:underline"
        >
          <Plug size={16} aria-hidden className="shrink-0" />
          <span className="sr-only">{t("Manage connections")}</span>
          <span className="truncate">{hints}</span>
        </Link>
      )}
    </div>
  );
}
