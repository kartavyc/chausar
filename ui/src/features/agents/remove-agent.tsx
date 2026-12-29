import { useEffect, useRef, useState, type RefObject } from "react";
import type { Agent } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { agentName } from "./names";
import { DeletionDetails } from "./removal-status";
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
  const status = useHas("agents.removal_status");
  const [checking, check] = useState(false);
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

  const stale = remove.error?.code === "conflict" || remove.error?.code === "not_found";
  const deleted = (remove.error?.data as { deleted?: boolean } | undefined)?.deleted === true;
  const name = review.data?.shown.find((line) => line.label === "Agent" && !line.written)?.text;
  const confirmed = review.data?.revision?.trim() ? { id, reviewed: review.data.revision } : undefined;
  const incomplete = review.data && !confirmed;
  const cancel = useRef<HTMLButtonElement>(null);
  const busy = review.isPending || remove.isPending;
  function reload() {
    // Never leave keyboard focus on a button about to become Delete.
    cancel.current?.focus();
    check(false);
    remove.reset();
    load({ id });
  }
  function confirm() {
    if (!busy && supported && !stale && !deleted && confirmed) {
      check(false);
      remove.mutate(confirmed);
    }
  }

  return (
    <Dialog
      open
      title={
        checking
          ? t("Deletion details")
          : deleted
            ? t("Agent deleted")
            : t("Delete {name}?", { name: agentName(name ? { name } : agent) })
      }
      about={deleted || checking ? undefined : t("Review what will be deleted and what will stay.")}
      returnTo={returnTo}
      onOpenChange={(open) => !open && !remove.isPending && (deleted ? onRemoved() : close())}
      actions={
        <>
          <Button ref={cancel} autoFocus onClick={deleted ? onRemoved : close} disabled={remove.isPending}>
            {deleted || checking ? t("Done") : t("Cancel")}
          </Button>
          {deleted || checking ? null : review.error || stale || incomplete ? (
            <Button kind="primary" disabled={!supported || busy} onClick={reload}>
              {t("Review again")}
            </Button>
          ) : (
            <Button
              kind="danger"
              busy={remove.isPending}
              disabled={!supported || busy || !confirmed}
              onClick={confirm}
            >
              {remove.error ? t("Try again") : t("Delete")}
            </Button>
          )}
        </>
      }
    >
      {(!supported || incomplete) && <p>{t("Update this engine to review agent removal.")}</p>}
      {review.isPending && <Waiting />}
      {review.data && !stale && !deleted && !checking && (
        <AgentRemovalReview key={review.data.revision} shown={review.data.shown} />
      )}
      {review.error && <ErrorNote error={review.error} />}
      {remove.error && <ErrorNote error={remove.error} />}
      {status &&
        confirmed &&
        remove.error &&
        remove.error.code !== "conflict" &&
        (deleted || checking ? (
          <DeletionDetails review={confirmed} />
        ) : (
          <Button size="sm" className="mt-3" onClick={() => check(true)}>
            {t("Check deletion details")}
          </Button>
        ))}
    </Dialog>
  );
}
