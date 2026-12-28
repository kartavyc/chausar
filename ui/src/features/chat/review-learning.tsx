import type { Agent, Conversation, LearningReview as ReviewStatus, Provider } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useProviders } from "@/features/ai/use-providers";
import { t, tn } from "@/i18n";
import { Button, Dialog, Load, Time, toast } from "@/kit";
import { useOwner } from "@/shell/role";

export function useMayReview(c: Conversation) {
  const owner = useOwner();
  const ws = useWorkspace();
  const enabled = useHasAll(["skills.review_chat", "skills.review_status"]);
  const learning = (ws.settings as { learning?: unknown } | null)?.learning;
  return (
    !!owner &&
    enabled &&
    ws.id === c.workspace_id &&
    (learning === undefined || learning === true) &&
    c.kind === "direct" &&
    c.origin !== "history_import" &&
    c.state === "open" &&
    c.agent_ids.length === 1
  );
}

export function LearningReview({ id, agent, close }: { id: string; agent: Agent; close: () => void }) {
  const query = useOp("skills.review_status", { id }, { topics: ["jobs", "runs", "workspaces", "messages"] });
  const { list } = useProviders();
  const review = useAction("skills.review_chat", {
    onSuccess: () => {
      toast(t("Review queued"));
      close();
    },
  });
  const status = query.data;
  const provider = list.find((p) => p.id === status?.provider_id);
  const key = status?.key;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Review for learning")}
      width="sm"
      actions={
        <>
          <Button onClick={close}>{t("Close")}</Button>
          {key && (
            <Button
              kind="primary"
              busy={review.isPending}
              disabled={!provider?.connected || query.isError}
              onClick={() => review.mutate({ id, key })}
            >
              {t("Review now")}
            </Button>
          )}
        </>
      }
    >
      <Load query={query}>{(s) => <ReviewDetails status={s} agent={agent} provider={provider} />}</Load>
    </Dialog>
  );
}

/** What a review would send, to which account, and what it can keep. Reading this calls no AI. */
export function ReviewDetails({
  status: s,
  agent,
  provider,
}: {
  status: ReviewStatus;
  agent: Agent;
  provider: Provider | undefined;
}) {
  return (
    <div className="flex flex-col gap-3 text-sm text-fg2">
      <div className="rounded-lg border border-line p-3">
        <p className="font-medium text-fg">
          {agentName(agent)} · {tn(s.replies, "1 completed reply", "{n} completed replies")}
        </p>
        {s.provider_id && (
          <p className="break-words">
            {[provider?.name || s.provider_id, s.model].filter(Boolean).join(" · ")}
          </p>
        )}
        {s.reviewed_at && (
          <p>
            {t("Last review")} <Time at={s.reviewed_at} />
          </p>
        )}
      </div>
      {s.pending ? (
        <p role="status">{t("A review is already underway.")}</p>
      ) : s.busy ? (
        <p>{t("Wait for this chat to finish or resume the agent first.")}</p>
      ) : !s.key ? (
        <p>{t("No new replies to review.")}</p>
      ) : (
        <>
          <p>
            {t(
              "This AI will review up to 40 of your messages and their replies, starting with the oldest unreviewed pair. This can use AI credits.",
            )}
          </p>
          <p>{t("It can save memories in this workspace. You decide which suggested skills to use.")}</p>
          {provider?.connected === false && (
            <p>{t("Reconnect the original AI account to review these replies.")}</p>
          )}
        </>
      )}
    </div>
  );
}
