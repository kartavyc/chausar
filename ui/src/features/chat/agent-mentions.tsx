import { AtSign, X } from "lucide-react";
import { useId } from "react";
import type { Agent } from "@/contracts";
import { useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { cx, IconButton, useStore } from "@/kit";
import { useAgentAccess, useMay } from "@/shell/role";
import type { DraftStore } from "./drafts";
import type { AgentMention } from "./composer-tokens";
import { mentionFeedback, mentionProblem, reviewedMention } from "./mention-review";

export function useAgentMentions(draft: DraftStore, team: Agent[], focus: () => void) {
  const selected = useStore(draft, (d) => d.mentions);
  const workspace = useWorkspace().id;
  const maySend = useMay("messages.send");
  const access = useAgentAccess();
  const details = useId();
  const canChat = (id: string) => maySend && access([id], "chat");
  const available = team.filter(
    (a) => a.workspace_id === workspace && a.state === "active" && !a.hidden && canChat(a.id),
  );
  const chips = selected?.map((mention) => {
    const agent = team.find((a) => a.id === mention.id);
    const problem = mentionProblem(mention, agent, workspace, canChat(mention.id));
    return { mention, agent, problem };
  });
  function update(index: number, next?: AgentMention) {
    draft.set((d) => {
      if (!selected || d.mentions !== selected) return d;
      const mentions = next
        ? selected.map((m, n) => (n === index ? next : m))
        : selected.filter((_, n) => n !== index);
      return { ...d, mentions: mentions.length ? mentions : undefined };
    });
    focus();
  }
  return {
    available: available.filter((a) => !selected?.some((mention) => mention.id === a.id)),
    blocked: chips?.some(({ problem }) => problem !== undefined) ?? false,
    chips: !!chips?.length && (
      <ul
        aria-label={t("Mentioned agents")}
        className="flex flex-wrap gap-1.5 border-b border-line px-3 py-2"
      >
        {chips.map(({ mention, agent, problem }, index) => {
          const label = agent && !problem ? agentName(agent) : mention.label || t("Agent");
          const detail = `${details}-${index}`;
          const renamed = problem === "renamed" && agent ? reviewedMention(agent) : undefined;
          return (
            <li key={mention.id || index} className={cx("min-w-0", problem && "w-full")}>
              <span
                className={cx(
                  "inline-flex max-w-full items-center gap-1 rounded-md bg-press pl-2 text-sm",
                  problem && "text-wait-strong",
                )}
              >
                <AtSign size={14} aria-hidden className="shrink-0 text-accent-text" />
                <bdi className="truncate">{label}</bdi>
                <IconButton
                  icon={X}
                  size="sm"
                  label={t("Remove mention of {name}", { name: label })}
                  aria-describedby={problem ? detail : undefined}
                  onClick={() => update(index)}
                />
              </span>
              {problem && (
                <div className="flex flex-wrap items-center gap-x-2 text-xs text-wait-strong">
                  <p id={detail} role="status">
                    {mentionFeedback(problem, renamed?.label ?? label)}
                  </p>
                  {renamed && (
                    <button
                      type="button"
                      className="text-accent-text underline"
                      aria-describedby={detail}
                      onClick={() => update(index, renamed)}
                    >
                      {t("Use {name}", { name: renamed.label })}
                    </button>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ul>
    ),
  };
}
