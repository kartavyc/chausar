import { ComputerSession } from "@/features/computer/session";
import { ArrowLeft, ArrowRight, ChevronLeft, PanelLeft } from "lucide-react";
import type { ReactNode } from "react";
import { useCommands } from "./commands";
import { t } from "@/i18n";
import { IconButton } from "@/kit/button";
import { prefs } from "@/kit/prefs";
import { useStore } from "@/kit/store";
import { useNarrow } from "./layout";
import { back, forward, go, usePlace } from "./router";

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
  const commands = useCommands();
  const shortcut = (id: string) => commands.find((c) => c.id === id)?.shortcut;
  const { index, length } = usePlace();
  const rail = useStore(prefs, (p) => p.sidebar === "rail");
  return (
    <>
      <header
        data-tauri-drag-region
        className="flex h-12 shrink-0 items-center gap-1 border-b border-line pl-2 pr-3 narrow:pl-3"
      >
        <title>{`${title} · Chausar`}</title>
        {narrow ? (
          up && (
            <IconButton
              icon={ChevronLeft}
              label={up.label}
              onClick={() => go(up.to)}
              className="-ml-2"
              plainTip
            />
          )
        ) : (
          <>
            <IconButton
              icon={PanelLeft}
              label={rail ? t("Show sidebar") : t("Hide sidebar")}
              shortcut={shortcut("sidebar")}
              onClick={() => prefs.set((p) => ({ ...p, sidebar: rail ? "open" : "rail" }))}
            />
            <IconButton
              icon={ArrowLeft}
              label={t("Back")}
              shortcut={shortcut("back")}
              disabled={index === 0}
              onClick={back}
            />
            <IconButton
              icon={ArrowRight}
              label={t("Forward")}
              shortcut={shortcut("forward")}
              disabled={index >= length}
              onClick={forward}
            />
            <span className="mx-1.5 h-4 w-px bg-line-strong" aria-hidden />
            {up && (
              <>
                <button
                  type="button"
                  onClick={() => go(up.to)}
                  className="rounded-sm px-1 text-mute hover:text-fg"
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
        <h1 className="min-w-0 flex-1 truncate px-1 text-base font-semibold narrow:text-lg">{title}</h1>
        {!narrow && <ComputerSession />}
        {actions && <div className="flex shrink-0 items-center gap-1.5">{actions}</div>}
      </header>
      {narrow && <ComputerSession separate />}
    </>
  );
}
