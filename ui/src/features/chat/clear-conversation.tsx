import { useState } from "react";
import type { Agent } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { works } from "@/features/ai/ask";
import { choiceLabels } from "@/features/ai/catalogue";
import { ReviewCost } from "@/features/ai/review-cost";
import { useProviders } from "@/features/ai/use-providers";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Load } from "@/kit";
import { ReviewDetails } from "./review-learning";

/**
 * Clears one chat. Where the owner may review it for learning, that is offered first and never
 * started for them. Clearing does not wait for a review, or for one to succeed.
 */
export function ClearConversation({
  id,
  reviewer,
  close,
}: {
  id: string;
  /** The chat's agent, when its replies may be reviewed. */
  reviewer?: Agent;
  close: () => void;
}) {
  const clear = useAction("conversations.clear", { quiet: true, onSuccess: close });
  const dismiss = () => {
    if (!clear.isPending) close();
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && dismiss()}
      title={t("Clear this conversation?")}
      about={t(
        "Chausar will remove the messages and any private side chats started from them, stop replies and ask the memory service to remove its copies.",
      )}
      width="sm"
      actions={
        <>
          <Button disabled={clear.isPending} onClick={dismiss}>
            {t("Cancel")}
          </Button>
          <Button kind="danger" autoFocus busy={clear.isPending} onClick={() => clear.mutate({ id })}>
            {t("Clear conversation")}
          </Button>
        </>
      }
    >
      {clear.error && <ErrorNote className="mb-3" error={clear.error} />}
      {reviewer && <ReviewFirst id={id} agent={reviewer} clearing={clear.isPending} />}
    </Dialog>
  );
}

function ReviewFirst({ id, agent, clearing }: { id: string; agent: Agent; clearing: boolean }) {
  const query = useOp(
    "skills.review_status",
    { id },
    { topics: ["jobs", "runs", "workspaces", "messages", "providers", "background_reviews"] },
  );
  const { list, query: providers } = useProviders();
  const [starting, setStarting] = useState(false);
  /** When the last review had finished, as this one was started. */
  const [before, setBefore] = useState<number>();
  const review = useAction("skills.review_chat", { quiet: true });
  const status = query.data;
  const automatic = status?.before_clear;
  const selection = automatic?.selection;
  const account = automatic ? selection?.comparison?.provider_id : status?.provider_id;
  const provider = list.find((p) => p.id === account);
  const key = automatic
    ? provider &&
      works(provider) &&
      !providers.isError &&
      !providers.isFetching &&
      !query.isFetching &&
      provider.name === selection?.provider &&
      automatic.key
    : status?.key;
  const ended = before !== undefined && !!status && !status.pending;
  const finished = ended && (status.reviewed_at ?? 0) > before;

  const start = () => {
    if (!status || !key) return;
    const last = status.reviewed_at ?? 0;
    setStarting(true);
    setBefore(undefined);
    // The status shown was read before this review. Read it again before saying how it went, and
    // when it was refused, so the next try is for the replies as they are now.
    const settle = async (started: boolean) => {
      const latest = await query.refetch();
      if (started && !latest.isError) setBefore(last);
      setStarting(false);
    };
    review.mutate(
      { id, key, ...(automatic && { lower_cost: true }) },
      { onSuccess: () => settle(true), onError: () => settle(false) },
    );
  };

  return (
    <section aria-label={t("Review for learning first")} className="flex flex-col gap-3 text-sm text-fg2">
      <div>
        <h3 className="font-medium text-fg">{t("Review for learning first")}</h3>
        <p>{t("Optional. Nothing is reviewed unless you choose Review now.")}</p>
      </div>
      {ended && (
        <p role="status">
          {finished
            ? t("The review finished. Anything it saved stays after you clear.")
            : t("The review did not finish. You can try again or clear the conversation without it.")}
        </p>
      )}
      {finished && <Kept id={id} />}
      <Load query={query}>
        {(s) =>
          automatic && (!selection || !key) ? (
            <p role="status">
              {t(
                "The lower-cost review is unavailable. Check the account and prices in Background reviews or clear without a review.",
              )}
            </p>
          ) : (
            <>
              <ReviewDetails
                status={
                  s.pending
                    ? { ...s, provider_id: null }
                    : selection
                      ? { ...s, provider_id: account, model: selection.model }
                      : s
                }
                agent={agent}
                provider={
                  selection && provider
                    ? { ...provider, name: choiceLabels(list).get(provider.id) ?? provider.id }
                    : provider
                }
              />
              {selection && <ReviewCost selection={selection} />}
            </>
          )
        }
      </Load>
      {status?.pending && (
        <p>
          {t(
            "If you clear now, this review saves nothing. Text already sent to the AI cannot be taken back.",
          )}
        </p>
      )}
      {review.error && <ErrorNote error={review.error} />}
      {(review.error || query.isError) && <p>{t("Clearing the conversation does not need a review.")}</p>}
      {key && (
        <Button
          className="self-start"
          busy={starting}
          disabled={!provider?.connected || query.isError || clearing}
          onClick={start}
        >
          {t("Review now")}
        </Button>
      )}
    </section>
  );
}

/** What was saved from this chat, newest first, so it does not outlive the messages unseen. */
function Kept({ id }: { id: string }) {
  const query = useOp("memory.list", { limit: 1000 });
  return (
    <Load query={query}>
      {(all) => {
        const kept = all.filter((m) => m.origin.conversation_id === id && m.state !== "superseded");
        if (!kept.length) return <p>{t("No new memories came from this chat.")}</p>;
        return (
          <div>
            <h4 className="font-medium text-fg">{t("Memories kept from this chat")}</h4>
            <ul className="list-disc pl-5">
              {kept.map((m) => (
                <li key={m.id} className="wrap-anywhere">
                  {m.text}
                </li>
              ))}
            </ul>
          </div>
        );
      }}
    </Load>
  );
}
