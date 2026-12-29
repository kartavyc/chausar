import type { ActiveRun, Conversation } from "@/contracts";
import { ListChecks } from "lucide-react";
import { useWho } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { cx, IconButton } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { useMay } from "@/shell/role";
import { matchingRun, progress } from "./progress";
import { ProviderWait } from "./provider-wait";
import { providerWaitTitle, RECONNECT, SIGN_IN } from "./provider-status";

export function providerHoldRuns(chat: Conversation) {
  if (chat.state !== "open" || chat.channel_state === "archived") return [];
  // WorkingLine already covers the main run, including when the queue is empty.
  const main = progress(chat, false, new Map()).run;
  return chat.active.filter(
    (run) =>
      run !== main && run.state === "waiting" && run.requested_by && run.waiting_for.some(providerWaitTitle),
  );
}

export function QueueProviderHold({ active, chat }: { active: ActiveRun; chat: Conversation }) {
  const { byId } = useWho();
  const mayRead = useMay("runs.get");
  const query = useOp("runs.get", { id: active.id }, { enabled: mayRead, topics: ["runs", "run_waits"] });
  const run = mayRead && !query.error ? matchingRun(chat, active, query.data) : undefined;
  if (run?.kind !== "chat" || run.state !== "waiting") return null;
  const wait = run.waiting.find(
    (w) => w.kind === "provider" && active.waiting_for.includes(w.title) && providerWaitTitle(w.title),
  );
  if (
    !wait ||
    (wait.title === RECONNECT && wait.until == null) ||
    (wait.title === SIGN_IN && wait.until != null)
  )
    return null;
  const agent = agentName(byId.get(run.agent_id));
  return (
    <div
      role="status"
      className={cx(
        "mb-1 flex flex-wrap items-center gap-x-2 gap-y-1 px-1 text-sm",
        wait.until == null ? "text-wait-strong" : "text-fg2",
      )}
    >
      <bdi className="font-medium wrap-anywhere">{agent}</bdi>
      <ProviderWait run={run} wait={wait} />
      <IconButton
        size="sm"
        icon={ListChecks}
        label={t("View progress for {agent}", { agent })}
        onClick={() => openPanel("run", run.id)}
      />
    </div>
  );
}
