import { Download } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { AttachmentMessage, DownloadedMailAttachment, InboxMessage, MailAttachment } from "@/contracts";
import { asError, useCall, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, bytes } from "@/kit";
import {
  attachmentBytes,
  mailContent,
  type MailContent,
  MailPreviewError,
  UnverifiedAttachment,
  previewKind,
} from "./mail-preview";
import { mailWorkbook } from "./mail-workbook";
import { MailPreviewImage, MailPreviewView } from "./mail-preview-view";

type Choice = MailAttachment & { pdf_preview?: boolean | null; wire_bytes?: number | null };
type Page = { page: number; pages: number; png: string };
type Download = DownloadedMailAttachment & { pdf_preview?: Page | null };
type Preview = { pick: Choice; file: Download; page: Page } | { pick: Choice; content: MailContent };

function previewLabel(choice: Choice) {
  switch (previewKind(choice)) {
    case "pdf":
      return t("Preview PDF");
    case "image":
      return t("Preview image");
    case "workbook":
      return t("Preview spreadsheet");
    case "table":
      return t("Preview table");
    case "text":
      return t("Preview text");
  }
}

export function mailPdfPage(pick: Choice, file: Download, requested: number, previous?: Download): Page {
  attachmentBytes(pick, file);
  const page = file.pdf_preview;
  if (
    !pick.available ||
    !pick.pdf_preview ||
    !page ||
    page.page !== requested ||
    !Number.isSafeInteger(page.page) ||
    page.page < 1 ||
    !Number.isSafeInteger(page.pages) ||
    page.page > page.pages ||
    typeof page.png !== "string" ||
    page.png.length > 6 * 1024 * 1024 ||
    !/^iVBORw0KGgo[A-Za-z0-9+/]+=*$/u.test(page.png) ||
    (previous && (previous.base64 !== file.base64 || previous.pdf_preview?.pages !== page.pages))
  ) {
    throw new UnverifiedAttachment(t("The selected attachment could not be verified."));
  }
  return page;
}

const listOp = "inbox.mail_attachments";
const downloadOp = "inbox.download_mail_attachment";
export function mailAttachmentBlob(pick: MailAttachment, result: DownloadedMailAttachment): Blob {
  return new Blob([attachmentBytes(pick, result)], { type: "application/octet-stream" });
}

export function AttachmentChoices({
  choices,
  busy,
  previewing,
  choose,
  preview,
}: {
  choices: Choice[];
  busy?: string;
  previewing?: boolean;
  choose: (choice: Choice) => void;
  preview?: (choice: Choice) => void;
}) {
  return (
    <ul aria-label={t("Downloadable email attachments")} className="flex flex-col gap-1">
      {choices.map((choice) => (
        <li key={choice.section} className="flex flex-wrap items-center gap-2">
          <bdi className="text-sm wrap-anywhere">{choice.name}</bdi>
          <span className="text-xs text-mute">{t("Part {part}", { part: choice.section })}</span>
          {choice.wire_bytes != null && (
            <span className="text-xs text-mute">
              {t("{size} encoded", { size: bytes(choice.wire_bytes) })}
            </span>
          )}
          {preview && previewKind(choice) && (
            <Button
              size="sm"
              kind="ghost"
              aria-label={t("Preview {file}, MIME part {part}", { file: choice.name, part: choice.section })}
              disabled={busy !== undefined}
              onClick={() => preview(choice)}
            >
              {previewLabel(choice)}
            </Button>
          )}
          {choice.available && !previewKind(choice) && (
            <span className="text-xs text-mute">{t("No preview for this file")}</span>
          )}
          {choice.available ? (
            <Button
              size="sm"
              kind="ghost"
              icon={Download}
              disabled={busy !== undefined}
              aria-label={t("Download {file}, MIME part {part}", { file: choice.name, part: choice.section })}
              onClick={() => choose(choice)}
            >
              {!previewing && busy === choice.section ? t("Downloading attachment") : t("Download")}
            </Button>
          ) : (
            <span className="text-xs text-mute">
              {(choice.wire_bytes ?? 0) > 6 * 1024 * 1024
                ? t("This attachment is too large. Ask the sender for a smaller copy.")
                : t("Unavailable for download here")}
            </span>
          )}
        </li>
      ))}
    </ul>
  );
}

export function MailAttachments({
  threadId,
  message,
  account,
  version,
}: {
  account?: string;
  version?: string;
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
        version,
        threadId,
        message.id,
        message.external_id,
        meta.approval_mailbox,
        meta.message_id,
      ])}
      account={account}
      target={{ thread_id: threadId, message_id: message.id }}
    />
  );
}

function MailAttachmentLookup({ target, account }: { target: AttachmentMessage; account?: string }) {
  const call = useCall();
  const action = useRef<AbortController | undefined>(undefined);
  const [choices, setChoices] = useState<MailAttachment[]>();
  const [busy, setBusy] = useState<string>();
  const [opening, setOpening] = useState<Choice>();
  const [error, setError] = useState<string>();
  const [preview, setPreview] = useState<Preview>();
  useLayoutEffect(
    () => () => {
      action.current?.abort();
      action.current = undefined;
    },
    [call],
  );

  const act = async (pick?: Choice, page?: number) => {
    if (action.current) return;
    const request = new AbortController();
    action.current = request;
    setBusy(pick?.section ?? "list");
    setError(undefined);
    if (page != null) setOpening(pick);
    try {
      if (!pick) {
        setChoices(undefined);
        const listed = await call(listOp, target, request.signal);
        if (!request.signal.aborted) setChoices(listed);
        return;
      }
      const input = {
        ...target,
        section: pick.section,
        reference: pick.reference,
        pdf_page: pick.pdf_preview ? page : undefined,
      };
      const file = await call(downloadOp, input, request.signal);
      if (request.signal.aborted) return;
      if (page != null) {
        if (pick.pdf_preview) {
          const previous = preview && "file" in preview ? preview.file : undefined;
          setPreview({ pick, file, page: mailPdfPage(pick, file, page, previous) });
        } else {
          const content =
            previewKind(pick) === "workbook"
              ? await mailWorkbook(pick, file, request.signal)
              : mailContent(pick, file);
          if (!request.signal.aborted) setPreview({ pick, content });
        }

        return;
      }
      const url = URL.createObjectURL(mailAttachmentBlob(pick, file));
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
      Object.assign(document.createElement("a"), { href: url, download: pick.name }).click();
    } catch (err) {
      if (!request.signal.aborted) {
        setPreview(undefined);
        if (err instanceof MailPreviewError) {
          if (err instanceof UnverifiedAttachment) setChoices(undefined);
          setError(err.message);
          return;
        }
        const failure = asError(err);
        if (
          failure.code === "conflict" ||
          failure.code === "auth_required" ||
          (page != null && failure.code !== "unavailable" && failure.code !== "timeout")
        )
          setChoices(undefined);
        setError([said(failure.message), said(failure.recovery)].filter(Boolean).join(" "));
      }
    } finally {
      if (action.current === request) {
        action.current = undefined;
        setBusy(undefined);
        setOpening(undefined);
      }
    }
  };

  return (
    <div className="mt-2 flex flex-col items-start gap-1">
      <Button size="sm" kind="ghost" disabled={busy !== undefined} onClick={() => void act()}>
        {busy === "list" ? t("Looking up mail attachments") : t("Look up downloadable attachments")}
      </Button>
      {!!choices?.length && (
        <>
          <p className="text-xs text-fg2">
            {t("The sender is unverified. Only open downloads you were expecting from someone you trust.")}
          </p>
          <AttachmentChoices
            choices={choices}
            busy={busy}
            previewing={!!opening}
            choose={(pick) => void act(pick)}
            preview={(pick) => void act(pick, 1)}
          />
        </>
      )}
      {choices?.length === 0 && <p role="status">{t("No downloadable attachments were found.")}</p>}
      {(opening || preview) && (
        <Dialog
          open
          width="lg"
          title={opening?.name ?? preview?.pick.name ?? ""}
          about={t("The sender is unverified. Check unexpected requests with them another way.")}
          onOpenChange={(open) => {
            if (!open) {
              action.current?.abort();
              action.current = undefined;
              setBusy(undefined);
              setOpening(undefined);
              setPreview(undefined);
            }
          }}
        >
          {account && (
            <p className="mb-2 text-sm text-fg2 wrap-anywhere">
              {t("Account")} · <bdi>{account}</bdi>
            </p>
          )}
          {!preview ? (
            <p role="status">{t("Reading attachment…")}</p>
          ) : "content" in preview ? (
            <MailPreviewView content={preview.content} name={preview.pick.name} />
          ) : (
            <>
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
                <Button
                  size="sm"
                  disabled={!!busy || preview.page.page <= 1}
                  onClick={() => void act(preview.pick, preview.page.page - 1)}
                >
                  {t("Previous")}
                </Button>
                <span role="status" className="text-sm">
                  {t("Page {page} of {pages}", { page: preview.page.page, pages: preview.page.pages })}
                </span>
                <Button
                  size="sm"
                  disabled={!!busy || preview.page.page >= preview.page.pages}
                  onClick={() => void act(preview.pick, preview.page.page + 1)}
                >
                  {t("Next")}
                </Button>
              </div>
              <MailPreviewImage
                key={preview.page.page}
                alt={t("Page {n}", { n: preview.page.page })}
                src={"data:image/png;base64," + preview.page.png}
              />
            </>
          )}
        </Dialog>
      )}
      {error && (
        <p role="alert" className="text-sm text-fail">
          {error}
        </p>
      )}
    </div>
  );
}
