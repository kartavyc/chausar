import { useEffect, useRef, type RefObject } from "react";
import type { Agent } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { agentName } from "./names";
import { AgentRemovalReview } from "./removal-review";

export function RemoveAgent({
  agent,
  returnTo,
  close,
  onRemoved,
}: {
  agent: Agent;
  returnTo: RefObject<HTMLElement | null>;
  close: () => void;
  onRemoved: () => void;
}) {
  const supported = useHas("agents.remove_preview");
  const review = useAction("agents.remove_preview", { quiet: true });
  const remove = useAction("agents.remove", { quiet: true, onSuccess: onRemoved });
  const { id } = agent;
  const load = review.mutate;
  const requested = useRef<string | null>(null);
  useEffect(() => {
    if (supported && requested.current !== id) {
      requested.current = id;
      load({ id });
    }
  }, [id, load, supported]);

  const stale = remove.error?.code === "conflict";
  const busy = review.isPending || remove.isPending;
  function reload() {
    remove.reset();
    load({ id });
  }
  function confirm() {
    if (!busy && supported && !stale && review.data) {
      remove.mutate({ id, reviewed: review.data.revision });
    }
  }

  return (
    <Dialog
      open
      title={t("Delete {name}?", { name: agentName(agent) })}
      about={t("Review what will be deleted and what will stay.")}
      returnTo={returnTo}
      onOpenChange={(open) => !open && !remove.isPending && close()}
      actions={
        <>
          <Button onClick={close} disabled={remove.isPending}>
            {t("Cancel")}
          </Button>
          {review.error || stale ? (
            <Button kind="primary" disabled={!supported || busy} onClick={reload}>
              {t("Review again")}
            </Button>
          ) : (
            <Button
              kind="danger"
              busy={remove.isPending}
              disabled={!supported || busy || !review.data}
              onClick={confirm}
            >
              {remove.error ? t("Try again") : t("Delete")}
            </Button>
          )}
        </>
      }
    >
      {!supported && <p>{t("Update this engine to review agent removal.")}</p>}
      {review.isPending && <Waiting />}
      {review.data && <AgentRemovalReview shown={review.data.shown} />}
      {review.error && <ErrorNote error={review.error} />}
      {remove.error && <ErrorNote error={remove.error} />}
    </Dialog>
  );
}
