import type { ActiveRun, Conversation } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { useMay } from "@/shell/role";
import { progress } from "./progress";
import { ProviderRecovery } from "./provider-recovery";
import { heldProvider, RECONNECT, SIGN_IN } from "./provider-status";

export function providerHoldRuns(chat: Conversation) {
  if (chat.state !== "open" || chat.channel_state === "archived") return [];
  // WorkingLine already covers the main run, including when the queue is empty.
  const main = progress(chat, false, new Map()).run;
  return chat.active.filter(
    (run) =>
      run !== main &&
      run.state === "waiting" &&
      run.requested_by &&
      run.waiting_for.some((title) => title === SIGN_IN || title === RECONNECT),
  );
}

export function QueueProviderHold({ active, chat }: { active: ActiveRun; chat: Conversation }) {
  const mayRead = useMay("runs.get");
  const query = useOp("runs.get", { id: active.id }, { enabled: mayRead, topics: ["runs", "run_waits"] });
  const run = mayRead && !query.error ? query.data : undefined;
  if (
    run?.id !== active.id ||
    run.conversation_id !== chat.id ||
    run.workspace_id !== chat.workspace_id ||
    run.agent_id !== active.agent_id ||
    run.turn !== active.turn ||
    run.kind !== "chat" ||
    run.state !== "waiting"
  )
    return null;
  const wait = run.waiting.find((w) => w.kind === "provider");
  if (!wait || !active.waiting_for.includes(wait.title)) return null;
  if (wait.title === RECONNECT && wait.until != null) {
    return (
      <p role="status" className="mb-1 px-1 text-sm text-fg2">
        {t(RECONNECT)}
      </p>
    );
  }
  if (wait.title !== SIGN_IN || wait.until != null) return null;
  return (
    <div role="status" className="mb-1 flex flex-wrap items-center gap-x-2 px-1 text-sm text-wait-strong">
      <p className="min-w-0 flex-1">{t(SIGN_IN)}</p>
      <ProviderRecovery key={wait.id} id={heldProvider(run, wait)} issue="login" />
    </div>
  );
}
