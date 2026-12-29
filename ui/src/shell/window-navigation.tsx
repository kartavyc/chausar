import { ArrowLeft, ArrowRight, Menu, PanelLeft } from "lucide-react";
import { t } from "@/i18n";
import { IconButton } from "@/kit/button";
import { useSidebarMode } from "./sidebar-mode";
import { useCommands } from "./commands";
import { useNarrow } from "./layout";
import { back, forward, usePlace } from "./router";

export function WindowNavigation() {
  const commands = useCommands();
  const shortcut = (id: string) => commands.find((c) => c.id === id)?.shortcut;
  const { index, length } = usePlace();
  const narrow = useNarrow();
  const { rail, toggle } = useSidebarMode();
  return (
    <>
      <IconButton
        icon={narrow ? Menu : PanelLeft}
        label={rail || narrow ? t("Show sidebar") : t("Hide sidebar")}
        shortcut={shortcut("sidebar")}
        data-sidebar-toggle=""
        onClick={(event) => {
          const button = event.currentTarget;
          toggle();
          // The Mac window moves this control between the sidebar and toolbar.
          if (!narrow && event.detail === 0)
            requestAnimationFrame(() => {
              if (!button.isConnected && !document.querySelector('[role="dialog"]'))
                document.querySelector<HTMLElement>("[data-sidebar-toggle]")?.focus();
            });
        }}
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
    </>
  );
}
