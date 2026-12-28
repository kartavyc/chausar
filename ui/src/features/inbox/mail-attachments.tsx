import { Download } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { AttachmentMessage, DownloadedMailAttachment, InboxMessage, MailAttachment } from "@/contracts";
import { asError, useCall, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button } from "@/kit";

const listOp = "inbox.mail_attachments";
const downloadOp = "inbox.download_mail_attachment";
const maxBytes = 4 * 1024 * 1024;

export function mailAttachmentBlob(pick: MailAttachment, result: DownloadedMailAttachment): Blob {
  if (
    result.section !== pick.section ||
    result.reference !== pick.reference ||
    result.name !== pick.name ||
    typeof result.base64 !== "string" ||
    result.base64.length > 4 * Math.ceil(maxBytes / 3)
  ) {
    throw new Error(t("The selected attachment could not be verified."));
  }
  const bytes = Uint8Array.from(atob(result.base64), (c) => c.charCodeAt(0));
  if (bytes.length > maxBytes) throw new Error(t("The selected attachment could not be verified."));
  return new Blob([bytes], { type: "application/octet-stream" });
}

export function AttachmentChoices({
  choices,
  busy,
  choose,
}: {
  choices: MailAttachment[];
  busy?: string;
  choose: (choice: MailAttachment) => void;
}) {
  return (
    <ul aria-label={t("Downloadable email attachments")} className="flex flex-col gap-1">
      {choices.map((choice) => (
        <li key={choice.section} className="flex flex-wrap items-center gap-2">
          <bdi className="text-sm wrap-anywhere">{choice.name}</bdi>
          <span className="text-xs text-mute">{t("Part {part}", { part: choice.section })}</span>
          {choice.available ? (
            <Button
              size="sm"
              kind="ghost"
              icon={Download}
              disabled={busy !== undefined}
              aria-label={t("Download {file}, MIME part {part}", { file: choice.name, part: choice.section })}
              onClick={() => choose(choice)}
            >
              {busy === choice.section ? t("Downloading attachment") : t("Download")}
            </Button>
          ) : (
            <span className="text-xs text-mute">{t("Unavailable for download here")}</span>
          )}
        </li>
      ))}
    </ul>
  );
}

export function MailAttachments({
  threadId,
  message,
}: {
  threadId: string;
  message: Pick<InboxMessage, "id" | "meta" | "attachments" | "external_id">;
}) {
  const supported = useHasAll([listOp, downloadOp]);
  const ws = useWorkspace().id;
  const meta = message.meta;
  if (
    !supported ||
    !message.attachments.length ||
    !meta ||
    typeof meta !== "object" ||
    !("approval_mailbox" in meta) ||
    typeof meta.approval_mailbox !== "string" ||
    !("message_id" in meta) ||
    typeof meta.message_id !== "string"
  )
    return null;

  return (
    <MailAttachmentLookup
      key={JSON.stringify([
        ws,
        threadId,
        message.id,
        message.external_id,
        meta.approval_mailbox,
        meta.message_id,
      ])}
      target={{ thread_id: threadId, message_id: message.id }}
    />
  );
}

function MailAttachmentLookup({ target }: { target: AttachmentMessage }) {
  const call = useCall();
  const action = useRef<AbortController | undefined>(undefined);
  const [choices, setChoices] = useState<MailAttachment[]>();
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<string>();
  useLayoutEffect(
    () => () => {
      action.current?.abort();
      action.current = undefined;
    },
    [call],
  );

  const act = async (pick?: MailAttachment) => {
    if (action.current) return;
    const request = new AbortController();
    action.current = request;
    setBusy(pick?.section ?? "list");
    setError(undefined);
    try {
      if (!pick) {
        setChoices(undefined);
        const listed = await call(listOp, target, request.signal);
        if (!request.signal.aborted) setChoices(listed);
        return;
      }
      const input = { ...target, section: pick.section, reference: pick.reference };
      const file = await call(downloadOp, input, request.signal);
      if (request.signal.aborted) return;
      const url = URL.createObjectURL(mailAttachmentBlob(pick, file));
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
      Object.assign(document.createElement("a"), { href: url, download: pick.name }).click();
    } catch (err) {
      if (!request.signal.aborted) {
        const failure = asError(err);
        if (failure.code === "conflict") setChoices(undefined);
        setError([said(failure.message), said(failure.recovery)].filter(Boolean).join(" "));
      }
    } finally {
      if (action.current === request) {
        action.current = undefined;
        setBusy(undefined);
      }
    }
  };

  return (
    <div className="mt-2 flex flex-col items-start gap-1">
      <Button size="sm" kind="ghost" disabled={busy !== undefined} onClick={() => void act()}>
        {busy === "list" ? t("Looking up mail attachments") : t("Look up downloadable attachments")}
      </Button>
      {!!choices?.length && (
        <AttachmentChoices choices={choices} busy={busy} choose={(pick) => void act(pick)} />
      )}
      {choices?.length === 0 && <p role="status">{t("No downloadable attachments were found.")}</p>}
      {error && (
        <p role="alert" className="text-sm text-fail">
          {error}
        </p>
      )}
    </div>
  );
}
