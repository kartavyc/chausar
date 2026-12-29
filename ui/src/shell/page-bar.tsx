import { ComputerSession } from "@/features/computer/session";
import { ChevronLeft } from "lucide-react";
import { use, type ReactNode } from "react";
import { WindowNavigation } from "./window-navigation";
import { PanelRestoreTarget } from "./panel-scope";
import { macWindow } from "./sidebar-mode";
import { IconButton } from "@/kit/button";
import { useNarrow } from "./layout";
import { go } from "./router";

/** The one bar at the top of every screen: where you are, how to go back, what you can do here. */
export function PageBar({
  title,
  lead,
  actions,
  up,
}: {
  title: string;
  lead?: ReactNode;
  actions?: ReactNode;
  up?: { to: string; label: string };
}) {
  const narrow = useNarrow();
  const restore = use(PanelRestoreTarget);
  return (
    <>
      <header
        data-tauri-drag-region
        className="@container flex min-h-12 shrink-0 flex-wrap items-center gap-1 border-b border-line px-2 py-1 narrow:gap-0 narrow:px-1.5"
      >
        <title>{`${title} · Chausar`}</title>
        {narrow ? (
          up && (
            <IconButton
              icon={ChevronLeft}
              label={up.label}
              onClick={() => go(up.to)}
              className="-ml-1"
              plainTip
            />
          )
        ) : (
          <>
            {!macWindow() && (
              <>
                <WindowNavigation />
                <span className="mx-1.5 h-4 w-px bg-line-strong" aria-hidden />
              </>
            )}
            {up && (
              <>
                <button
                  type="button"
                  onClick={() => go(up.to)}
                  className="max-w-36 truncate rounded-sm px-1 text-mute hover:text-fg"
                >
                  {up.label}
                </button>
                <span className="text-mute" aria-hidden>
                  /
                </span>
              </>
            )}
          </>
        )}
        {lead && <span className="ml-1 flex shrink-0 items-center">{lead}</span>}
        <h1 title={title} className="min-w-20 flex-1 truncate px-1 text-base font-semibold">
          {title}
        </h1>
        {!narrow && <ComputerSession />}
        {actions && (
          <div className="ml-auto flex max-w-full flex-wrap items-center justify-end gap-1.5 @max-[40rem]:gap-0.5">
            {actions}
          </div>
        )}
        {restore && <span ref={restore} className="flex shrink-0 empty:hidden" />}
      </header>
      {narrow && <ComputerSession separate />}
    </>
  );
}
