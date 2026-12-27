import { useState } from "react";
import type { ThreadView } from "@/contracts";
import { asError, type EngineError, useCall, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Facts, Textarea } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { Suggest } from "./suggest";

type LinkedReplyInput = { thread_id: string; reply_revision: string; text: string };
type LinkedReplyReview = {
  thread_id: string;
  reply_revision: string;
  text: string;
  from: string;
  to: string;
  review: string;
};

// Keep the two calls typed while the generated registry is updated separately.
declare module "@/contracts" {
  interface Ops {
    "inbox.whatsapp_review": { input: LinkedReplyInput; output: LinkedReplyReview };
    "inbox.whatsapp_reply": { input: LinkedReplyReview; output: InboxMessage };
  }
}

export function WhatsAppReply({ view, refresh }: { view: ThreadView; refresh: () => void }) {
  const owner = useOwner();
  const online = useStatus().state === "online";
  const call = useCall();
  const [text, edit] = useState("");
  const [reviewed, show] = useState<LinkedReplyReview>();
  const [error, fail] = useState<EngineError>();
  const [busy, wait] = useState(false);
  const receipt = error?.get("receipt_id");
  const review = reviewed?.reply_revision === view.reply_revision ? reviewed : undefined;
  const errorNote = error && (
    <ErrorNote
      error={error}
      action={
        receipt && canOpen("receipt") ? (
          <Button size="sm" onClick={() => openPanel("receipt", receipt)}>
            {t("View receipt")}
          </Button>
        ) : undefined
      }
    />
  );
  if (!owner) return null;
  if (view.thread.group_chat || view.draft_block || !view.reply_to) {
    if (errorNote) return errorNote;
    if (
      view.draft_block === "no_contact" ||
      view.draft_block === "delivery_pending" ||
      view.thread.state !== "open"
    )
      return null;
    return <p role="status">{t("Reply in WhatsApp on your phone.")}</p>;
  }

  async function submit() {
    if (busy || !online) return;
    fail(undefined);
    wait(true);
    try {
      if (!review) {
        show(
          await call("inbox.whatsapp_review", {
            thread_id: view.thread.id,
            reply_revision: view.reply_revision,
            text,
          }),
        );
      } else {
        await call("inbox.whatsapp_reply", review);
        edit("");
        show(undefined);
        refresh();
      }
    } catch (e) {
      fail(asError(e));
      show(undefined);
      refresh();
    } finally {
      wait(false);
    }
  }

  return (
    <div className="flex min-w-0 flex-col gap-3">
      {review ? (
        <section
          aria-label={t("Review WhatsApp reply")}
          className="space-y-3 rounded-lg border border-line p-3"
        >
          <Facts
            rows={[
              [t("From"), review.from],
              [t("To"), review.to],
            ]}
          />
          <p className="whitespace-pre-wrap wrap-anywhere" dir="auto">
            {review.text}
          </p>
          <p className="text-sm text-fg2">
            {t("Chausar checks this chat in WhatsApp before sending this one text.")}
          </p>
        </section>
      ) : (
        <>
          <Suggest
            view={view}
            currentKey={text}
            hasText={!!text}
            busy={busy}
            insert={(words) => edit(words)}
          />
          <Textarea
            aria-label={t("Reply")}
            placeholder={t("Write a reply")}
            maxLength={4000}
            value={text}
            disabled={busy}
            onChange={(event) => edit(event.target.value)}
          />
        </>
      )}
      {errorNote}
      {reviewed && !review && !error && (
        <p role="status">{t("The WhatsApp conversation changed. Check it and review the reply again.")}</p>
      )}
      {!online && <p role="status">{t("Reconnect to Chausar to check the link.")}</p>}
      <div className="flex flex-wrap gap-2">
        {review && (
          <Button disabled={busy} onClick={() => show(undefined)}>
            {t("Edit reply")}
          </Button>
        )}
        <Button kind="primary" busy={busy} disabled={!online || !text.trim()} onClick={() => void submit()}>
          {review ? t("Send this WhatsApp reply") : t("Review WhatsApp reply")}
        </Button>
      </div>
    </div>
  );
}
