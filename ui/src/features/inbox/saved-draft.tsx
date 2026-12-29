import { useState } from "react";
import { mailChannel, repeatsPendingEmail } from "./check-sent";
import type { InboxMessage, ThreadView } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Row } from "@/kit";
import { FileList, savedFiles, useSelection, type Picked } from "./files";

export function SavedDraft({
  draft,
  view,
  route,
  recipient,
  sender,
  busy,
  occupied,
  send,
  reuse,
}: {
  draft: InboxMessage;
  view: ThreadView;
  route: string;
  recipient: string;
  sender?: string;
  busy: boolean;
  occupied: boolean;
  send: (files: Picked[]) => void;
  reuse: (revision?: string) => void;
}) {
  const [review, show] = useState(false);
  const m = (draft.meta ?? {}) as Record<string, unknown>;
  const files = savedFiles(draft);
  const revision = typeof m.reply_revision === "string" ? m.reply_revision : undefined;
  const current =
    m.reply_route === route && (m.reply_revision === undefined || revision === view.reply_revision);
  const by = draft.error
    ? said(draft.error)
    : draft.author === "owner"
      ? t("Your draft")
      : t("Draft by {who}", { who: draft.author });
  const copy = (
    <Button
      size="sm"
      disabled={busy}
      why={occupied ? t("Finish your reply first") : undefined}
      onClick={() => {
        reuse(revision);
        show(false);
      }}
    >
      {files ? t("Copy text only") : t("Use text in new reply")}
    </Button>
  );
  const rowAction = files ? (
    <Button size="sm" onClick={() => show(true)}>
      {t("Review files")}
    </Button>
  ) : current ? (
    <Button
      size="sm"
      disabled={busy}
      why={
        repeatsPendingEmail(view, draft.text) &&
        t("This matches the email above. Check Sent before repeating it.")
      }
      onClick={() => send([])}
    >
      {t("Send")}
    </Button>
  ) : (
    copy
  );
  return (
    <Row
      stack
      title={draft.text}
      sub={
        mailChannel(view.thread.channel) && sender ? (
          <span className="whitespace-normal wrap-anywhere">
            {by} · {t("From {account} to {person}", { account: sender, person: recipient })} ·{" "}
            {draft.subject || t("No subject")}
          </span>
        ) : (
          by
        )
      }
      showActions
      actions={rowAction}
    >
      {files && review && (
        <Dialog open onOpenChange={show} title={t("Review files")}>
          <div className="flex flex-col gap-3">
            <p className="text-sm text-fg2 wrap-anywhere">
              {sender
                ? t("From {account} to {person}", { account: sender, person: recipient })
                : t("Reply to {recipient}", { recipient })}
            </p>
            <p className="whitespace-pre-wrap wrap-anywhere">{draft.text}</p>
            {files === "review" || !revision || !current ? (
              <>
                <p role="status" className="text-sm text-fg2">
                  {t(
                    "This draft needs a fresh review. Copy the text, check the recipient and attach each file again.",
                  )}
                </p>
                {copy}
              </>
            ) : (
              <Review
                files={files}
                allowed={view.can_attach_files}
                busy={busy}
                send={() => send(files)}
                copy={copy}
              />
            )}
          </div>
        </Dialog>
      )}
    </Row>
  );
}

function Review({
  files,
  allowed,
  busy,
  send,
  copy,
}: {
  files: Picked[];
  allowed: boolean;
  busy: boolean;
  send: () => void;
  copy: React.ReactNode;
}) {
  const selection = useSelection(files, allowed, true);
  return (
    <>
      <FileList selection={selection} />
      <div className="flex flex-wrap items-center justify-end gap-2">
        {copy}
        <Button kind="primary" busy={busy} why={selection.blocked} onClick={send}>
          {t("Send with files")}
        </Button>
      </div>
    </>
  );
}
