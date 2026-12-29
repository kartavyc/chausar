import { useEffect, useState } from "react";
import { asError, useCall, useStatus } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Status } from "@/kit";
import { type PairingState, watchPairing } from "./whatsapp-pair";

type PairProps = { id: string; review: string; close: () => void };

export function PairPhone(props: PairProps) {
  if (useStatus().state !== "online")
    return <p role="alert">{t("Reconnect to Chausar to check the link.")}</p>;
  return <LivePair key={props.id} {...props} />;
}

function LivePair({ id, review, close }: PairProps) {
  const call = useCall();
  const [state, show] = useState<PairingState | null>(null);
  const [problem, report] = useState("");
  const [checking, retry] = useState(0);
  const [cancelling, cancel] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  useEffect(() => {
    if (cancelling) return;
    return watchPairing(
      (signal) => call("connections.whatsapp_pair", { id }, signal),
      show,
      (e) => report(said(asError(e).message)),
    );
  }, [call, id, checking, cancelling]);
  if (state?.state === "recovery") {
    const clearAttempt = async () => {
      setCleaning(true);
      report("");
      try {
        const input = { id, cleanup_attempt: state.attempt };
        show(await call("connections.whatsapp_pair", input));
      } catch (error) {
        report(said(asError(error).message));
      } finally {
        setCleaning(false);
      }
    };
    return (
      <div className="space-y-4">
        <Status tone="needs">{t("WhatsApp setup was interrupted.")}</Status>
        <p>
          {t("Clear this pairing attempt in WAHA before starting again.")}{" "}
          <code className="break-all">{state.session}</code>
        </p>
        {problem && (
          <div role="alert" className="space-y-2 text-fail">
            <p>{problem}</p>
            <p>
              {t(
                "If you can confirm this session belongs to the pairing attempt, you can remove it in WAHA and retry here.",
              )}
            </p>
          </div>
        )}
        <div className="flex flex-wrap gap-2">
          <Button kind="primary" busy={cleaning} onClick={() => void clearAttempt()}>
            {problem ? t("Retry cleanup") : t("Clear pairing attempt")}
          </Button>
          <Button onClick={close}>{t("Close")}</Button>
        </div>
      </div>
    );
  }
  if (state?.state === "cleaned")
    return (
      <div className="space-y-4">
        <Status tone="done">{t("Pairing attempt cleared. You can start again.")}</Status>
        <Button kind="primary" onClick={close}>
          {t("Done")}
        </Button>
      </div>
    );
  if (state?.state === "linked")
    return (
      <div className="space-y-4">
        <Status tone="done">{t("Linked to {number}", { number: state.number })}</Status>
        <p>{t("Choose a direct chat in Connections to add messages to Inbox.")}</p>
        <Button kind="primary" onClick={close}>
          {t("Done")}
        </Button>
      </div>
    );
  if (state?.state === "expired")
    return (
      <div className="space-y-4">
        <Status tone="needs">{t("The QR code expired. Start again to get a new code.")}</Status>
        <Button onClick={close}>{t("Close")}</Button>
      </div>
    );
  const stop = async () => {
    cancel(true);
    show(null);
    try {
      if (!review) {
        report(t("The account changed. Review it in Connections."));
        return;
      }
      await call("connections.remove", { id, review });
      close();
    } catch (error) {
      report(said(asError(error).message));
    }
  };
  return (
    <div className="space-y-4">
      <p>{t("In WhatsApp on your phone, open Linked devices, choose Link a device and scan the code.")}</p>
      {problem ? (
        <p role="alert" className="text-fail">
          {problem}
        </p>
      ) : state?.state === "pending" && state.png && !cancelling ? (
        <>
          <img
            className="mx-auto w-72 max-w-full rounded-lg bg-white p-3"
            alt={t("WhatsApp pairing QR code")}
            draggable={false}
            src={"data:image/png;base64," + state.png}
          />
          <Status tone="working">{t("Waiting for your phone. Keep this code private.")}</Status>
        </>
      ) : (
        <Status tone="working">{t("Checking WhatsApp…")}</Status>
      )}
      <div className="flex gap-2">
        {cancelling && problem ? (
          <Button onClick={close}>{t("Close")}</Button>
        ) : (
          <>
            {problem && (
              <Button
                disabled={cancelling}
                onClick={() => {
                  report("");
                  retry(checking + 1);
                }}
              >
                {t("Try again")}
              </Button>
            )}
            <Button busy={cancelling} onClick={() => void stop()}>
              {t("Cancel setup")}
            </Button>
          </>
        )}
      </div>
    </div>
  );
}

export { WhatsAppChats } from "./whatsapp-import";
