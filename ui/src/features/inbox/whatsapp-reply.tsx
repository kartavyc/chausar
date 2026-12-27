import { useState } from "react";
import type { ThreadView, WhatsAppReview } from "@/contracts";
import { asError, type EngineError, useCall, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Facts, Textarea, bytes } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { Attach, FileList, useSelection, type Picked } from "./files";
import { Suggest } from "./suggest";

type ReviewedReply = WhatsAppReview & {
  attachment?: { revision: Picked; mime: string; size: number } | null;
};

export function WhatsAppReply({ view, refresh }: { view: ThreadView; refresh: () => void }) {
  const owner = useOwner();
  const online = useStatus().state === "online";
  const call = useCall();
  const [text, edit] = useState("");
  const [picked, pick] = useState<Picked>();
  const [reviewed, show] = useState<ReviewedReply>();
  const [error, fail] = useState<EngineError>();
  const [busy, wait] = useState(false);
  const receipt = error?.get("receipt_id");
  const review = reviewed?.reply_revision === view.reply_revision ? reviewed : undefined;
  const selection = useSelection(
    picked ? [picked] : [],
    !!owner && !!view.reply_to && !view.draft_block,
    false,
    (file) => {
      if (!file.size) return t("Choose a WhatsApp attachment between 1 byte and 16 MB.");
      if (
        file.path.split("/").some((part) => part.startsWith(".")) ||
        file.path.split("/")[0]?.toLowerCase() === "linked"
      )
        return t("Choose a file stored in this workspace.");
    },
  );
  const attachment = review?.attachment;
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
    if (busy || !online || selection.blocked) return;
    fail(undefined);
    wait(true);
    try {
      if (!review) {
        const request = {
          thread_id: view.thread.id,
          reply_revision: view.reply_revision,
          text,
          ...(picked && { attachment: picked }),
        };
        show(await call("inbox.whatsapp_review", request));
      } else {
        await call("inbox.whatsapp_reply", review);
        edit("");
        pick(undefined);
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
          {attachment && (
            <Facts
              rows={[
                [t("Attachment"), <bdi key="name">{attachment.revision.name}</bdi>],
                [
                  t("File path"),
                  attachment.revision.path !== attachment.revision.name && (
                    <bdi>{attachment.revision.path}</bdi>
                  ),
                ],
                [t("File version"), attachment.revision.version],
                [t("File type"), attachment.mime],
                [t("Size"), bytes(attachment.size)],
              ]}
            />
          )}
          {selection.blocked && (
            <p role="status" className="text-fail">
              {selection.blocked}
            </p>
          )}
          <p className="text-sm text-fg2">
            {attachment
              ? t(
                  "Chausar checks this chat and file again before sending one WhatsApp document with your text.",
                )
              : t("Chausar checks this chat in WhatsApp before sending this one text.")}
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
          {picked ? (
            <FileList selection={selection} remove={() => pick(undefined)} disabled={busy} />
          ) : (
            <div>
              <Attach selection={selection} recipient={view.reply_to} disabled={busy || !online} add={pick} />
            </div>
          )}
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
        <Button
          kind="primary"
          busy={busy}
          disabled={!online || !text.trim() || !!selection.blocked}
          onClick={() => void submit()}
        >
          {review ? t("Send this WhatsApp reply") : t("Review WhatsApp reply")}
        </Button>
      </div>
    </div>
  );
}
