import type { PhoneCall, PhoneHistory } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Time } from "@/kit";

type RecoveryOffer = {
  id: string;
  created_at: number;
  proof: "unavailable" | "waiting" | "ambiguous" | "ready";
};

export type PhoneReceiptHistory = PhoneHistory & { recovery?: RecoveryOffer[] };

function proofStatus(proof: RecoveryOffer["proof"]) {
  switch (proof) {
    case "waiting":
      return t("Waiting for Twilio to identify this call.");
    case "ambiguous":
      return t("Twilio reported conflicting call references. This receipt is still open.");
    case "ready":
      return t("Twilio reported a call reference for this receipt.");
    default:
      return t(
        "Review the call in Twilio and the receipt in Activity. This check needs a call reference from Twilio.",
      );
  }
}

export function PhoneRecovery({
  line,
  offers,
  recovered,
  refresh,
}: {
  line: string;
  offers: RecoveryOffer[];
  recovered: (call: PhoneCall) => void;
  refresh: () => void;
}) {
  const check = useAction("phone.recent", {
    quiet: true,
    onSuccess: ({ calls }) => {
      const call = calls[0];
      if (call) recovered(call);
      refresh();
    },
  });
  if (!offers.length) return null;
  return (
    <section aria-label={t("Recover an outgoing call")} className="rounded-md border border-line p-4">
      <h3 className="font-medium">{t("Recover an outgoing call")}</h3>
      <p className="text-sm text-fg2">{t("Check which call Twilio accepted. Checking won’t dial again.")}</p>
      <ul className="divide-y divide-line">
        {offers.map((offer) => (
          <li key={offer.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
            <div className="min-w-0 text-sm wrap-anywhere">
              <p>
                {t("Receipt {id}", { id: offer.id })} · <Time at={offer.created_at} />
              </p>
              <p role="status" className="text-fg2">
                {proofStatus(offer.proof)}
              </p>
            </div>
            {offer.proof === "ready" && (
              <Button
                size="sm"
                busy={check.isPending}
                onClick={() => {
                  const input = { id: line, recover_receipt: offer.id };
                  check.mutate(input);
                }}
              >
                {t("Verify this call")}
              </Button>
            )}
          </li>
        ))}
      </ul>
      {check.error && <ErrorNote error={check.error} />}
    </section>
  );
}
