import type { Conversation } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";

// These are fixed provider wait titles from the engine. Check the typed wait too:
// a question or task title in the chat can contain the same words.
const SIGN_IN = "The AI for this chat needs sign-in or an updated key.";
const RECONNECT = "The AI connection was interrupted. Chausar will try again automatically.";

export function providerHoldRuns(chat: Conversation) {
  if (chat.state !== "open" || chat.channel_state === "archived") return [];
  return chat.active.filter(
    (run) =>
      run.state === "waiting" &&
      run.requested_by &&
      run.waiting_for.some((title) => title === SIGN_IN || title === RECONNECT),
  );
}

export function QueueProviderHold({ id, chat, owner }: { id: string; chat: string; owner: boolean }) {
  const can = useCan();
  const mayRead = can("runs.get");
  const query = useOp("runs.get", { id }, { enabled: mayRead, topics: ["runs", "run_waits"] });
  const run = mayRead && !query.error ? query.data : undefined;
  if (run?.id !== id || run.conversation_id !== chat || run.kind !== "chat" || run.state !== "waiting")
    return null;
  const wait = run.waiting.find((w) => w.kind === "provider");
  if (wait?.title === RECONNECT && wait.until != null) {
    return (
      <p role="status" className="mb-1 px-1 text-sm text-wait-strong">
        {t(RECONNECT)}
      </p>
    );
  }
  if (wait?.title !== SIGN_IN || wait.until != null) return null;
  const mayConnect = owner && can("providers.list") && can("providers.connect");
  const provider = wait.key.startsWith("provider:") ? wait.key.slice("provider:".length) : "";
  const settings = provider && provider !== "default" ? `?${new URLSearchParams({ provider })}` : "";
  return (
    <div role="status" className="mb-1 flex flex-wrap items-center gap-x-2 px-1 text-sm text-wait-strong">
      <p className="min-w-0 flex-1">
        {t(SIGN_IN)}
        {!mayConnect && <> {t("Ask the owner to restore access to the AI this chat uses.")}</>}
      </p>
      {mayConnect && (
        <Button size="sm" asChild>
          <Link to={`/settings/ai${settings}`}>{t("AI settings")}</Link>
        </Button>
      )}
    </div>
  );
}
