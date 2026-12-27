import { AtSign, X } from "lucide-react";
import type { Agent } from "@/contracts";
import { useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { cx, IconButton, useStore } from "@/kit";
import { useAgentAccess, useMay } from "@/shell/role";
import type { DraftStore } from "./drafts";

export function useAgentMentions(draft: DraftStore, team: Agent[], focus: () => void) {
  const selected = useStore(draft, (d) => d.mentions);
  const workspace = useWorkspace().id;
  const maySend = useMay("messages.send");
  const access = useAgentAccess();
  const available = team.filter(
    (a) =>
      maySend && a.workspace_id === workspace && a.state === "active" && !a.hidden && access([a.id], "chat"),
  );
  const missing = selected?.some((mention) => !available.some((a) => a.id === mention.id));
  return {
    selected,
    available: available.filter((a) => !selected?.some((mention) => mention.id === a.id)),
    blocked: !!missing,
    chips: !!selected?.length && (
      <div className="flex flex-wrap gap-1.5 border-b border-line px-3 py-2">
        {selected.map((mention, index) => {
          const current = available.find((a) => a.id === mention.id);
          const label = current ? agentName(current) : mention.label || t("Agent");
          return (
            <div
              key={mention.id || index}
              className={cx(
                "flex min-w-0 items-center gap-1 rounded-md bg-press pl-2 text-sm",
                !current && "text-wait-strong",
              )}
            >
              <AtSign size={14} aria-hidden className="shrink-0 text-accent-text" />
              <bdi className="truncate">{label}</bdi>
              <IconButton
                icon={X}
                size="sm"
                label={t("Remove mention of {name}", { name: label })}
                onClick={() => {
                  draft.set((d) =>
                    d.mentions !== selected ? d : { ...d, mentions: selected.filter((_, n) => n !== index) },
                  );
                  focus();
                }}
              />
            </div>
          );
        })}
        {missing && (
          <p role="status" className="w-full text-xs text-wait-strong">
            {t("A mentioned agent is unavailable here. Remove that mention to continue.")}
          </p>
        )}
      </div>
    ),
  };
}
