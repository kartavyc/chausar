import { useState } from "react";
import type { ThreadView } from "@/contracts";
import { asError, type EngineError, useCall, useStatus } from "@/engine";
import type { LarkReview } from "@/contracts";
import { t } from "@/i18n";
import { Button, ErrorNote, Facts, Textarea } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";

export function LarkReply({ view, refresh }: { view: ThreadView; refresh: () => void }) {
  const owner = useOwner();
  const online = useStatus().state === "online";
  const call = useCall();
  const [text, edit] = useState("");
  const [reviewed, show] = useState<LarkReview>();
  const [error, fail] = useState<EngineError>();
  const [busy, wait] = useState(false);
  const review = reviewed?.reply_revision === view.reply_revision ? reviewed : undefined;
  const receipt = error?.get("receipt_id");
  if (!owner) return null;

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
  if (view.draft_block || !view.reply_to) {
    if (errorNote) return errorNote;
    if (view.draft_block === "account")
      return <p role="status">{t("Check this Feishu or Lark bot in Connections before replying.")}</p>;
    return null;
  }

  async function submit() {
    if (busy || !online) return;
    wait(true);
    fail(undefined);
    try {
      if (review) {
        await call("inbox.lark_reply", review);
        show(undefined);
        edit("");
        refresh();
      } else {
        show(
          await call("inbox.lark_review", {
            thread_id: view.thread.id,
            reply_revision: view.reply_revision,
            text,
          }),
        );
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
          aria-label={t("Review Feishu or Lark reply")}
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
        </section>
      ) : (
        <Textarea
          aria-label={t("Reply")}
          placeholder={t("Write a reply")}
          maxLength={4000}
          value={text}
          disabled={busy}
          onChange={(event) => edit(event.target.value)}
        />
      )}
      {errorNote}
      {reviewed && !review && !error && (
        <p role="status">{t("The conversation changed. Check it and review the reply again.")}</p>
      )}
      <div className="flex flex-wrap gap-2">
        {review && (
          <Button disabled={busy} onClick={() => show(undefined)}>
            {t("Edit reply")}
          </Button>
        )}
        <Button kind="primary" busy={busy} disabled={!online || !text.trim()} onClick={() => void submit()}>
          {review ? t("Send this reply") : t("Review Feishu or Lark reply")}
        </Button>
      </div>
    </div>
  );
}
