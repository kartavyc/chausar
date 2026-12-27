import { Bot, ChevronDown, Plus, X } from "lucide-react";
import type { Agent } from "@/contracts";
import { agentName } from "@/features/agents/names";
import { Face } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Menu, type MenuItem } from "@/kit";
import type { AgentFolderGroup } from "@/shell/agent-folders";

export function buildAgentFilterItems({
  ungrouped,
  folders,
  activeId,
  onSelect,
}: {
  ungrouped: Agent[];
  folders: AgentFolderGroup[];
  activeId?: string;
  onSelect: (id: string | null) => void;
}): MenuItem[] {
  const items: MenuItem[] = [
    {
      label: t("All agents"),
      checked: !activeId,
      onSelect: () => onSelect(null),
    },
  ];
  for (const agent of ungrouped) {
    items.push({
      label: agentName(agent),
      hint: agent.unread > 0 ? t("{n} unread", { n: agent.unread }) : undefined,
      checked: activeId === agent.id,
      onSelect: () => onSelect(agent.id),
    });
  }
  for (const group of folders) {
    items.push("separator");
    items.push({ heading: group.folder });
    for (const agent of group.agents) {
      items.push({
        label: agentName(agent),
        hint: agent.unread > 0 ? t("{n} unread", { n: agent.unread }) : undefined,
        checked: activeId === agent.id,
        onSelect: () => onSelect(agent.id),
      });
    }
  }
  return items;
}

export function AgentFilterBar({
  activeAgent,
  showTrigger,
  canStartChat,
  items,
  onStartChat,
  onClear,
}: {
  activeAgent?: Agent;
  showTrigger: boolean;
  canStartChat: boolean;
  items: MenuItem[];
  onStartChat: () => void;
  onClear: () => void;
}) {
  if (activeAgent) {
    const name = agentName(activeAgent);
    return (
      <div className="mx-2 mb-1 flex items-center gap-1 rounded-md bg-accent-soft px-2 py-1 text-sm text-accent-text">
        <Menu
          align="start"
          label={t("Filter by agent")}
          items={items}
          trigger={
            <button
              type="button"
              aria-label={t("Filtered by {name}", { name })}
              className="flex min-w-0 flex-1 items-center gap-1.5 rounded-sm py-0.5 text-left outline-none focus-visible:outline-2 focus-visible:outline-focus"
            >
              <Face agent={activeAgent} size={18} />
              <span className="min-w-0 flex-1 truncate font-medium" dir="auto">
                {name}
              </span>
              <ChevronDown size={13} aria-hidden className="shrink-0 opacity-75" />
            </button>
          }
        />
        {canStartChat && activeAgent.state !== "archived" && (
          <button
            type="button"
            aria-label={t("New chat with {name}", { name })}
            onClick={onStartChat}
            className="grid size-6 shrink-0 place-items-center rounded-sm hover:bg-hover focus-visible:outline-2 focus-visible:outline-focus touch:size-8"
          >
            <Plus size={14} aria-hidden />
          </button>
        )}
        <button
          type="button"
          aria-label={t("Clear agent filter")}
          onClick={onClear}
          className="grid size-6 shrink-0 place-items-center rounded-sm hover:bg-hover focus-visible:outline-2 focus-visible:outline-focus touch:size-8"
        >
          <X size={14} aria-hidden />
        </button>
      </div>
    );
  }
  if (!showTrigger) return null;
  return (
    <Menu
      align="start"
      label={t("Filter by agent")}
      items={items}
      trigger={
        <button
          type="button"
          className="mx-2 mb-1 flex h-7 items-center gap-2 rounded-md px-2 text-left text-sm text-fg2 hover:bg-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-10"
        >
          <Bot size={14} aria-hidden className="shrink-0 text-mute" />
          <span className="min-w-0 flex-1 truncate">{t("Filter by agent")}</span>
          <ChevronDown size={13} aria-hidden className="shrink-0 text-mute" />
        </button>
      }
    />
  );
}
