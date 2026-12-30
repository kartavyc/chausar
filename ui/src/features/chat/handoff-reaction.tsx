import { ChatOrigin } from "./decision-chat";
import { useState } from "react";
import type { ChatBrowserHandoff } from "@/engine/ops";
import { language, t } from "@/i18n";
import { Button, Dialog } from "@/kit";

// A reaction opens a review; the existing handoff operation checks the exact request again.
export function HandoffReaction({
  item,
  disabled,
  onConfirm,
}: {
  item: ChatBrowserHandoff;
  disabled: boolean;
  onConfirm: (trigger: HTMLButtonElement) => void;
}) {
  const [review, setReview] = useState(false);
  const hi = language() === "hi";
  return (
    <>
      <Button size="sm" disabled={disabled} onClick={() => setReview(true)}>
        <span aria-hidden="true">👍</span> {hi ? "वापस देने की समीक्षा करें" : "Review hand back with a reaction"}
      </Button>
      {review && (
        <Dialog
          open
          onOpenChange={(open) => setReview(open)}
          title={hi ? "नियंत्रण वापस देने की समीक्षा करें" : "Review handing back control"}
          actions={
            <>
              <Button onClick={() => setReview(false)}>{t("Cancel")}</Button>
              <Button
                kind="primary"
                disabled={disabled}
                onClick={(event) => {
                  setReview(false);
                  onConfirm(event.currentTarget);
                }}
              >
                {item.clear_checkout ? t("Clear page and hand back") : t("Hand back")}
              </Button>
            </>
          }
        >
          <ChatOrigin />
          <p>
            {hi
              ? "इस चैट में एजेंट को इस टैब का नियंत्रण वापस दें।"
              : "Hand control of this tab back to the agent in this chat."}
          </p>
          <p className="mt-2 break-all">
            {hi ? "टैब" : "Tab"}: {item.tab}
          </p>
          <p className="break-all">
            {hi ? "अनुरोध" : "Request"}: {item.request}
          </p>
          {item.clear_checkout && (
            <p className="mt-2">
              {hi
                ? "वापस देने से पहले पेज साफ़ किया जाएगा।"
                : "The page will be cleared before control is handed back."}
            </p>
          )}
        </Dialog>
      )}
    </>
  );
}
