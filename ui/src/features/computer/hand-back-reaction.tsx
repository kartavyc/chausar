import { useState } from "react";
import { said } from "@/i18n/said";
import { t } from "@/i18n";
import { cleanText } from "@/features/agents/names";
import { Button, Dialog } from "@/kit";

// A reaction only opens a review. The caller keys this by the control revision,
// so a stop, release or other change closes a review nobody has confirmed.
export function HandBackReaction({
  workspace,
  note,
  disabled,
  onConfirm,
}: {
  workspace: string;
  note: string | null | undefined;
  disabled: boolean;
  onConfirm: () => void;
}) {
  const [review, setReview] = useState(false);
  return (
    <>
      <Button size="sm" disabled={disabled} onClick={() => setReview(true)}>
        <span aria-hidden="true">👍</span> {t("Review hand back with a reaction")}
      </Button>
      {review && (
        <Dialog
          open
          onOpenChange={setReview}
          title={t("Review handing back control")}
          actions={
            <>
              <Button onClick={() => setReview(false)}>{t("Cancel")}</Button>
              <Button
                kind="primary"
                disabled={disabled}
                onClick={() => {
                  setReview(false);
                  onConfirm();
                }}
              >
                {t("Hand back")}
              </Button>
            </>
          }
        >
          <p className="break-words">
            {t("Hand control of the computer back to the agent in {workspace}.", { workspace })}
          </p>
          {note && <p className="mt-2 break-words">{cleanText(said(note))}</p>}
          <p className="mt-2">
            {t(
              "Hand back lets Chausar use allowed apps again. It does not resend your request or restart a finished task.",
            )}
          </p>
        </Dialog>
      )}
    </>
  );
}
