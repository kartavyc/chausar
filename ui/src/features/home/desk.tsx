import { CalendarDays, PanelRightOpen, Plug } from "lucide-react";
import type { MoneyGoal } from "@/contracts";
import { Goal } from "./goal";
import { useHasAll } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { dockWindow, hasDock } from "@/features/chat/dock-window";
import { FollowUps } from "./follow-ups";
import { WorkReview } from "./work-review";
import { UseComputer } from "@/features/computer/start";

const action =
  "inline-flex min-h-8 items-center gap-2 rounded-md px-2 text-sm font-medium text-fg2 hover:text-fg hover:bg-hover touch:min-h-10";

/** Keep the launchers mounted across refreshes so an open review keeps its place. */
export function Desk({ fresh, talks, goal }: { fresh: boolean; talks: boolean; goal?: MoneyGoal }) {
  const can = useCan();
  const calendar = useHasAll(["calendar.events", "calendar.book"]) && can("calendar.events");
  const connections =
    useHasAll(["connectors.list", "connections.start", "connections.finish"]) && can("connectors.list");
  const desktop = window.__CHAUSAR__?.platform === "desktop";
  const shortcuts = (
    <>
      <Goal goal={goal} />
      {talks && <UseComputer />}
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
    </>
  );
  return (
    <div className="-mx-2 flex min-w-0 flex-wrap items-center gap-x-1 gap-y-1 text-sm text-fg2 [&_button]:gap-2 [&_button]:border-transparent [&_button]:bg-transparent [&_button]:px-2 [&_button]:text-sm [&_button]:text-fg2 [&_button:hover]:bg-hover [&_button:hover]:text-fg">
      <FollowUps />
      <WorkReview fresh={fresh} />
      {calendar && (
        <Link to="/calendar" className={action}>
          <CalendarDays size={15} aria-hidden />
          {t("View calendar")}
        </Link>
      )}
      {desktop ? (
        <details className="not-has-[button]:not-has-[a]:hidden">
          <summary className="cursor-pointer rounded-md px-2 py-1.5 font-medium hover:bg-hover">
            {t("More actions")}
          </summary>
          <div className="flex flex-wrap items-center gap-1">
            {shortcuts}
            {connections && (
              <Link to="/connections" className={action}>
                <Plug size={15} aria-hidden />
                {t("Manage connections")}
              </Link>
            )}
          </div>
        </details>
      ) : (
        shortcuts
      )}
    </div>
  );
}
