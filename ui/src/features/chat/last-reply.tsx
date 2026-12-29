import { Activity } from "lucide-react";
import { type Conversation, useHas } from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, clock } from "@/kit";
import { closePanel, openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { usePlace } from "@/shell/router";
import { useOpenTranscript } from "./live";
import { lastReply, runTarget } from "./run-selection";

export function useLastReply(chat: Conversation) {
  const { messages, reader } = useOpenTranscript(chat.id);
  const { byId } = useAgents();
  const can = useCan();
  const may = useHas("runs.get") && can("runs.get") && can("messages.list");
  const panel = usePlace().query.get("panel");
  const reply = reader && may ? lastReply(chat, messages) : undefined;
  if (reply?.sender.kind !== "agent") return null;
  const target = runTarget(reply)!;
  const label = [t("Last reply"), agentName(byId.get(reply.sender.agent_id)), clock(reply.created_at)].join(
    " · ",
  );
  const active = panel === "run:" + target;
  return {
    label,
    active,
    icon: Activity,
    onSelect: () => (active ? closePanel() : openPanel("run", target)),
  };
}

export function LastReply({ chat }: { chat: Conversation }) {
  const item = useLastReply(chat);
  if (!item) return null;
  const { label, active, onSelect } = item;
  return (
    <Button
      kind="ghost"
      icon={Activity}
      className="text-sm! aria-pressed:bg-accent-soft aria-pressed:text-accent-text @max-[58rem]/chat:w-8 @max-[58rem]/chat:px-0! @max-[58rem]/chat:touch:w-10"
      title={label}
      aria-label={label}
      aria-pressed={active}
      onClick={onSelect}
    >
      <span className="@max-[58rem]/chat:hidden">{t("Last reply")}</span>
    </Button>
  );
}
