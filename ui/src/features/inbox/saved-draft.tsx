import { useRef, useState } from "react";
import type { InboxMessage, ThreadView } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Facts, confirm } from "@/kit";
import { savedCopies } from "./copies";
import { mailChannel } from "./check-sent";
import { channelName } from "./channel";
import { FileList, savedFiles, useSelection, type Picked } from "./files";

export function SavedDraft({
  draft,
  view,
  route,
  recipient,
  sender,
  busy,
  occupied,
  primary,
  blocked,
  send,
  reuse,
  focusEditor,
  startReview,
  discard,
}: {
  draft: InboxMessage;
  view: ThreadView;
  route: string;
  recipient: string;
  sender?: string;
  busy: boolean;
  occupied: boolean;
  primary?: boolean;
  blocked?: string;
  send: (files: Picked[], copies?: ReturnType<typeof savedCopies>) => void;
  reuse: (
    revision: string,
    files: Picked[] | undefined,
    keepSubject: boolean,
    parent?: string,
    addresses?: string,
  ) => void;
  focusEditor?: () => void;
  startReview?: boolean;
  discard?: () => void;
}) {
  const editing = useRef(false);
  const m = (draft.meta ?? {}) as Record<string, unknown>;
  const mailReply = m.mail_reply as { message_id?: unknown } | undefined;
  const parent = typeof mailReply?.message_id === "string" ? mailReply.message_id : undefined;
  const files = savedFiles(draft);
  const copies = savedCopies(draft);
  const original =
    copies?.reply_source && parent
      ? view.messages.find(
          (message) =>
            message.id === parent && message.thread_id === draft.thread_id && message.direction === "in",
        )
      : undefined;
  const hasCopies = !!copies || draft.id.startsWith("msg_cc_") || m.owner_cc != null || m.cc_review != null;
  const revision = typeof m.reply_revision === "string" ? m.reply_revision : undefined;
  const team = draft.id.startsWith("msg_team_");
  const email = mailChannel(view.thread.channel);
  const mailbox = view.mail_sender;
  const sameMailbox =
    !email ||
    (!!sender &&
      (!mailbox ||
        (mailbox.email === sender &&
          (view.thread.channel !== "mail" || m.mail_binding === mailbox.binding) &&
          (!copies || copies.mailbox_updated_at === mailbox.updated_at))));
  const current =
    sameMailbox &&
    (!team || m.team_current === true) &&
    (!hasCopies ||
      (!!copies &&
        !!sender &&
        sender === m.sending_account_id &&
        (!copies.reply_source ||
          (!!original &&
            copies.reply_source === view.reply_copies?.source &&
            parent === view.reply_copies.message_id &&
            copies.mailbox_updated_at === view.reply_copies.mailbox_updated_at)) &&
        !!revision &&
        view.thread.channel === "mail")) &&
    m.reply_route === route &&
    (m.reply_revision === undefined || revision === view.reply_revision);
  const recover = email && !team && !current;
  const by = team
    ? t("Reply from the team")
    : draft.author === "owner"
      ? t("Your draft")
      : t("Draft by {who}", { who: draft.author });
  // A live refresh must never replace the decision under the owner's pointer.
  const snapshot = () =>
    JSON.stringify([
      route,
      sender,
      recipient,
      view.reply_revision,
      view.mail_edit,
      mailbox,
      current,
      m.mail_binding,
      view.thread.connection_id,
      view.thread.channel,
      draft.id,
      draft.text,
      draft.subject,
      draft.author,
      draft.error,
      copies,
      m.sending_account_id,
      m.reply_route,
      m.reply_revision,
      m.team_current,
      parent,
      original?.text,
      files,
    ]);
  const [review, show] = useState<string | undefined>(() => (startReview ? snapshot() : undefined));
  const changed = review !== undefined && review !== snapshot();
  const label = files ? t("Review files") : t("Review draft");
  const copy = (withFiles?: Picked[]) => {
    if (team) return null;
    const wordsOnly = recover || (!!files && !withFiles);
    const separateLetter = hasCopies && !copies?.reply_source;
    if (separateLetter && withFiles) return null;
    const cancel = separateLetter && (
      <Button size="sm" onClick={() => show(undefined)}>
        {t("Cancel")}
      </Button>
    );
    if (separateLetter && !wordsOnly) return cancel;
    return (
      <>
        {cancel}
        <Button
          size="sm"
          disabled={busy || (email && !sender)}
          why={occupied ? t("Finish your reply first") : undefined}
          onClick={() => {
            reuse(
              revision ?? view.reply_revision,
              wordsOnly ? undefined : withFiles,
              current && !wordsOnly,
              wordsOnly ? undefined : parent,
              wordsOnly ? undefined : copies?.addresses,
            );
            editing.current = true;
            show(undefined);
            if (review === undefined) focusEditor?.();
          }}
        >
          {wordsOnly ? t("Copy text only") : current ? t("Edit a copy") : t("Use text in new reply")}
        </Button>
      </>
    );
  };
  return (
    <li className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-2 py-2">
      <div className="min-w-0 flex-1 basis-40">
        <p className="text-xs font-medium text-fg2 wrap-anywhere">{by}</p>
        <p className="line-clamp-2 whitespace-pre-wrap wrap-anywhere" dir="auto">
          {draft.text}
        </p>
        {draft.error && <p className="text-sm text-fail wrap-anywhere">{said(draft.error)}</p>}
        {!current && (
          <p className="text-sm text-fg2">
            {team
              ? t("This team reply is out of date. Check the conversation and the team link.")
              : t("Check the recipient and account before replying.")}
          </p>
        )}
      </div>
      {!current && !recover && !files && !hasCopies ? (
        copy()
      ) : (
        <Button
          size="sm"
          kind={primary && current ? "primary" : "plain"}
          aria-haspopup="dialog"
          onClick={() => {
            editing.current = false;
            show(snapshot());
          }}
        >
          {label}
        </Button>
      )}
      {(copies?.reply_source || team) && discard && (
        <Button
          size="sm"
          disabled={busy}
          onClick={async () => {
            if (await confirm({ title: t("Discard this reply?"), action: t("Discard draft"), danger: true }))
              discard();
          }}
        >
          {t("Discard draft")}
        </Button>
      )}
      {review !== undefined && (
        <Dialog
          open
          onOpenChange={() => show(undefined)}
          title={label}
          onCloseAutoFocus={(event) => {
            if (editing.current && focusEditor) {
              event.preventDefault();
              focusEditor();
            }
          }}
        >
          {changed || (team && !current) ? (
            <p role="status">{t("The conversation changed. Check it and review the reply again.")}</p>
          ) : recover ? (
            <div className="space-y-3 wrap-anywhere">
              <p role="status">
                {t("The mailbox, recipients or conversation changed. This draft cannot be sent as it is.")}
              </p>
              <p className="whitespace-pre-wrap" dir="auto">
                {draft.text}
              </p>
              <p className="font-medium">
                {t("New reply from {account} to {person}", {
                  account: sender ?? t("Account unavailable"),
                  person: recipient,
                })}
              </p>
              <p>
                {t(
                  "Only the message text will be copied. Check the subject, Cc and files again. The original draft stays unchanged.",
                )}
              </p>
              {copy()}
            </div>
          ) : (
            <div className="flex min-w-0 flex-col gap-3">
              {original?.text && (
                <details className="text-sm text-fg2">
                  <summary>{t("Original email (not included in your reply)")}</summary>
                  <blockquote
                    className="mt-1 max-h-32 overflow-y-auto whitespace-pre-wrap border-l-2 border-field pl-2 wrap-anywhere"
                    dir="auto"
                  >
                    {original.text}
                  </blockquote>
                </details>
              )}
              <Facts
                className="text-sm"
                rows={[
                  [t("Channel"), channelName(view.thread.channel)],
                  [t("From"), sender ?? view.thread.connection_id ?? t("Account unavailable")],
                  [t("To"), <bdi key="recipient">{recipient}</bdi>],
                  [t("Cc"), copies ? <bdi key="copies">{copies.addresses}</bdi> : null],
                  [t("Subject"), mailChannel(view.thread.channel) ? draft.subject || t("No subject") : null],
                ]}
              />
              <p className="whitespace-pre-wrap wrap-anywhere" dir="auto">
                {draft.text}
              </p>
              {team && view.thread.group_chat && (
                <p className="font-medium">{t("Everyone in this group can read the reply.")}</p>
              )}
              {draft.error && <p className="text-sm text-fail wrap-anywhere">{said(draft.error)}</p>}
              {files && (files === "review" || !revision || !current) ? (
                <>
                  <p role="status" className="text-sm text-fg2">
                    {t(
                      "This draft needs a fresh review. Copy the text, check the recipient and attach each file again.",
                    )}
                  </p>
                  {copy()}
                </>
              ) : files ? (
                <ReviewFiles
                  email={mailChannel(view.thread.channel)}
                  files={files}
                  allowed={view.can_attach_files}
                  copy={copy}
                  sendButton={(why) => sendButton(files, why)}
                />
              ) : (
                <>
                  <p className="text-sm text-mute">{t("No attachments")}</p>
                  <div className="flex flex-wrap justify-end gap-2">
                    {copy()}
                    {sendButton([])}
                  </div>
                </>
              )}
            </div>
          )}
        </Dialog>
      )}
    </li>
  );

  function sendButton(picked: Picked[], warning?: string) {
    if (blocked)
      return (
        <p role="status" className="text-sm text-fg2">
          {blocked}
        </p>
      );
    return (
      <Button
        kind="primary"
        busy={busy}
        why={warning}
        disabled={!current || (!sender && !view.thread.connection_id)}
        onClick={() => {
          send(picked, copies);
          show(undefined);
        }}
      >
        {copies ? t("Send email with Cc") : picked.length ? t("Send with files") : t("Send this reply")}
      </Button>
    );
  }
}

function ReviewFiles({
  email,
  files,
  allowed,
  sendButton,
  copy,
}: {
  email: boolean;
  files: Picked[];
  allowed: boolean;
  sendButton: (warning?: string) => React.ReactNode;
  copy: (files?: Picked[]) => React.ReactNode;
}) {
  const selection = useSelection(files, allowed, true);
  return (
    <>
      <FileList review={email} selection={selection} />
      <div className="flex flex-wrap items-center justify-end gap-2">
        {copy()}
        {!selection.blocked && copy(files)}
        {sendButton(selection.blocked)}
      </div>
    </>
  );
}
