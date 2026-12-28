import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  type EngineError,
  type Input,
  type OpName,
  type Output,
  asError,
  useCall,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Time } from "@/kit";

const ops = {
  list: "phone.recovery",
  review: "phone.abandon_review",
  abandon: "phone.abandon",
} as const;

type Offer = Output<typeof ops.list>[number];

export function usePhoneAbandonAvailable() {
  const operations = useOperations();
  const status = useStatus();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return (
    status.state === "online" &&
    !me.error &&
    me.data?.host_owner === true &&
    Object.values(ops).every((op) => operations.data?.has(op))
  );
}

function evidence(offer: Offer) {
  switch (offer.proof) {
    case "ambiguous":
      return t("Twilio reported conflicting call references.");
    case "ready":
      return offer.verification_failed
        ? t("Chausar could not verify this call reference.")
        : t("Twilio reported a call reference for this receipt.");
    case "waiting":
      return t("Waiting for Twilio to identify this call.");
    case "unavailable":
      return t(
        "Review the call in Twilio and the receipt in Activity. This check needs a call reference from Twilio.",
      );
  }
}

export function PhoneAbandon() {
  const call = useCall();
  const client = useQueryClient();
  const workspace = useWorkspace().id;
  function invoke<N extends OpName>(op: N, input: Input<N>, signal?: AbortSignal) {
    return call(op, input, signal).catch((error) => {
      throw asError(error);
    });
  }
  const queryKey = [ops.list, workspace];
  const recovery = useQuery<Offer[], EngineError>({
    queryKey,
    queryFn: ({ signal }) => invoke(ops.list, {}, signal),
    meta: { topics: ["phone", "receipts"] },
    gcTime: 0,
    refetchInterval: 5000,
  });
  const review = useMutation<Output<typeof ops.review>, EngineError, string>({
    mutationFn: (id) => invoke(ops.review, { id }),
    gcTime: 0,
  });
  const abandon = useMutation<Output<typeof ops.abandon>, EngineError, Input<typeof ops.abandon>>({
    mutationFn: (input) => invoke(ops.abandon, input),
    onSettled: () => {
      review.reset();
      void client.invalidateQueries({ queryKey });
      void client.invalidateQueries({ queryKey: ["phone.recent", workspace] });
    },
    gcTime: 0,
  });
  const offers = recovery.data?.filter(
    (offer) =>
      offer.can_review ||
      offer.abandoned_at != null ||
      !offer.original_line_connected ||
      offer.verification_failed ||
      offer.proof !== "ready",
  );
  if (recovery.error) return <ErrorNote error={recovery.error} />;
  if (!offers?.length) return null;
  const busy = review.isPending || abandon.isPending;
  return (
    <section aria-label={t("Unverified call attempts")} className="rounded-md border border-line p-4">
      <h3 className="font-medium">{t("Unverified call attempts")}</h3>
      <ul className="divide-y divide-line">
        {offers.map((offer) => {
          const shown = offer.can_review && review.data?.id === offer.id ? review.data : undefined;
          return (
            <li key={offer.id} className="flex flex-col items-start gap-2 py-2 text-sm wrap-anywhere">
              <p>
                {t("Receipt {id}", { id: offer.id })} · <Time at={offer.created_at} />
              </p>
              {offer.abandoned_at != null ? (
                <>
                  <p role="status">{t("Attempt abandoned. The outcome remains uncertain.")}</p>
                  {offer.proof !== "waiting" && <p className="text-fg2">{evidence(offer)}</p>}
                </>
              ) : (
                <>
                  {!offer.original_line_connected && (
                    <p className="text-fg2">{t("The original phone line is disconnected.")}</p>
                  )}
                  {(offer.original_line_connected || offer.proof !== "waiting") && (
                    <p className="text-fg2">{evidence(offer)}</p>
                  )}
                  {!offer.can_review ? (
                    <p role="status">{t("Wait for the call window to end before reviewing this attempt.")}</p>
                  ) : shown ? (
                    <>
                      {shown.from && shown.to && (
                        <p className="nums">{t("From {from} to {to}", { from: shown.from, to: shown.to })}</p>
                      )}
                      <p>
                        {t("Check the original call in Twilio if you can. The call may have gone through.")}
                      </p>
                      <p>
                        {t(
                          "Abandoning keeps the outcome uncertain and uses up the permission for this call. Chausar won’t redial.",
                        )}
                      </p>
                      <div className="flex flex-wrap gap-2">
                        <Button
                          kind="danger"
                          size="sm"
                          busy={abandon.isPending}
                          onClick={() => abandon.mutate({ id: shown.id, version: shown.version })}
                        >
                          {t("Abandon this attempt")}
                        </Button>
                        <Button size="sm" disabled={busy} onClick={() => review.reset()}>
                          {t("Cancel")}
                        </Button>
                      </div>
                    </>
                  ) : (
                    <Button
                      size="sm"
                      busy={review.isPending && review.variables === offer.id}
                      disabled={busy}
                      onClick={() => {
                        abandon.reset();
                        review.mutate(offer.id);
                      }}
                    >
                      {t("Review abandonment")}
                    </Button>
                  )}
                </>
              )}
            </li>
          );
        })}
      </ul>
      {review.error && <ErrorNote error={review.error} />}
      {abandon.error && <ErrorNote error={abandon.error} />}
    </section>
  );
}
