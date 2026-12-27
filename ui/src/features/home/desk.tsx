import {
  ArrowUpRight,
  PanelRightOpen,
  CalendarDays,
  FileStack,
  type LucideIcon,
  Plug,
  Workflow,
  PanelsTopLeft,
  Clapperboard,
} from "lucide-react";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";

import { Link } from "@/shell/router";
import { useAppAccess } from "@/features/connections/app-access";
import { dockWindow, hasDock } from "@/features/chat/dock-window";
import { Goal } from "./goal";
import { Running } from "./running";

function Shortcut({
  to,
  icon: Icon,
  title,
  hint,
}: {
  to: string;
  icon: LucideIcon;
  title: string;
  hint: string;
}) {
  return (
    <Link to={to} className="group -mx-2 flex items-center gap-3 rounded-lg p-2.5 hover:bg-inner">
      <Icon size={17} aria-hidden className="shrink-0 text-fg2 group-hover:text-accent-text" />
      <span className="min-w-0 flex-1">
        <span className="block font-medium">{title}</span>
        <span className="block text-sm text-mute">{hint}</span>
      </span>
      <ArrowUpRight
        size={14}
        aria-hidden
        className="shrink-0 text-mute opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100"
      />
    </Link>
  );
}

export function Desk() {
  const connectors = useOp("connectors.list", {});
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const access = useAppAccess();
  const tools = servers.data?.filter((s) => s.enabled && !s.asking && s.state === "ready") ?? [];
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
  const calendar = useHas("calendar.events");
  const flows = useHas("workflows.list");
  const boards = useHas("dashboards.list");
  const content = useHas("content.assets");
  const files = useHas("files.list");
  const connect = useHas("connectors.list");
  return (
    <div className="min-w-0">
      <Running />
      <Goal />
      <section>
        <h3 className="mb-1 text-base font-semibold">{t("Quick actions")}</h3>
        <div className="mt-1 space-y-0.5">
          {hasDock() && (
            <button
              type="button"
              onClick={() => dockWindow({ action: "open" })}
              className="-mx-2 flex w-full items-center gap-3 rounded-lg p-2.5 text-left hover:bg-inner"
            >
              <PanelRightOpen size={17} className="shrink-0 text-fg2" aria-hidden />
              <span>
                <span className="block font-medium">{t("Agent dock")}</span>
                <span className="block text-sm text-mute">{t("Keep a small chat above other windows")}</span>
              </span>
            </button>
          )}
          {connect && (
            <Shortcut
              to="/connections"
              icon={Plug}
              title={t("Manage connections")}
              hint={hints || t("Add email, calendar or research tools")}
            />
          )}
          {flows && (
            <Shortcut
              to="/workflows"
              icon={Workflow}
              title={t("Automate a task")}
              hint={t("Build a repeatable set of steps")}
            />
          )}
          {boards && (
            <Shortcut
              to="/dashboards"
              icon={PanelsTopLeft}
              title={t("Track results")}
              hint={t("See your numbers in one place")}
            />
          )}
          {content && (
            <Shortcut
              to="/content"
              icon={Clapperboard}
              title={t("Create content")}
              hint={t("Prepare a post, image or video")}
            />
          )}
          {calendar && (
            <Shortcut
              to="/calendar"
              icon={CalendarDays}
              title={t("View calendar")}
              hint={t("Check your schedule")}
            />
          )}
          {files && (
            <Shortcut
              to="/files"
              icon={FileStack}
              title={t("Browse files")}
              hint={t("Find a document or upload one")}
            />
          )}
        </div>
      </section>
    </div>
  );
}
