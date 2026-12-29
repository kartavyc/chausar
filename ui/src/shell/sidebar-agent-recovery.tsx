import { ArchiveRestore, Settings2 } from "lucide-react";
import { useRef } from "react";
import type { Agent } from "@/contracts";
import type { useAgentActions } from "@/features/agents/actions";
import { agentName } from "@/features/agents/names";
import { openAgentSettings } from "@/features/agents/settings-route";
import { t } from "@/i18n";
import { Menu, cx, type MenuItem } from "@/kit";

/** If the focused row disappeared, follow it to recovery or back to its new position. */
export function focusAfterAgentChange(id: string) {
  requestAnimationFrame(() => {
    if (document.activeElement !== document.body) return;
    const row = document.querySelector<HTMLElement>(`[data-sidebar-row="a:${CSS.escape(id)}"]`);
    (
      row ??
      document.querySelector<HTMLElement>("[data-agent-recovery]") ??
      document.querySelector<HTMLElement>('[data-sidebar-row^="a:"]')
    )?.focus();
  });
}

export function SidebarAgentRecovery({
  agents,
  controls,
  rail,
}: {
  agents: Agent[];
  controls: ReturnType<typeof useAgentActions>;
  rail: boolean;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const hidden: MenuItem[] = [];
  const archived: MenuItem[] = [];
  const keys: string[] = [];
  for (const agent of agents) {
    const away = agent.state === "archived";
    if (!away && !agent.hidden) continue;
    const action = away ? controls.archiveAction(agent, () => trigger) : controls.visibilityAction(agent);
    if (!action) continue;
    keys.push(JSON.stringify([agent.id, agent.name, away]));
    (away ? archived : hidden).push({
      label: agentName(agent),
      items: [
        action,
        { label: t("Manage agent"), icon: Settings2, onSelect: () => openAgentSettings(agent.id, "manage") },
      ],
    });
  }
  if (!keys.length) return null;
  const label = t("Hidden and archived agents");
  return (
    <Menu
      key={keys.join()}
      side="right"
      align="start"
      label={label}
      items={[
        !!hidden.length && { heading: t("Hidden agents") },
        ...hidden,
        "separator",
        !!archived.length && { heading: t("Archived agents") },
        ...archived,
      ]}
      trigger={
        <button
          type="button"
          ref={trigger}
          title={label}
          aria-label={label}
          data-agent-recovery
          className={cx(
            "grid shrink-0 place-items-center rounded-md text-mute hover:bg-press hover:text-fg touch:h-9",
            rail ? "h-7 w-full" : "size-6 touch:w-9",
          )}
        >
          <ArchiveRestore size={rail ? 17 : 15} aria-hidden />
        </button>
      }
    />
  );
}
