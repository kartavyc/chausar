import { useLayoutEffect, useRef, useState } from "react";
import type { MailboxDraftRequest, MailboxDraftReview, MailboxLetter } from "@/contracts";
import { asError, useCall, useHasAll, type EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";

const review = "inbox.mailbox_draft_review";
const save = "inbox.mailbox_draft_save";
const discard = "inbox.mailbox_draft_discard";

function Letter({ letter, title }: { letter: MailboxLetter; title: string }) {
  return (
    <section className="space-y-1 border-t border-line pt-3">
      <h3 className="font-medium">{title}</h3>
      <p>
        {t("Subject")} · <bdi>{letter.subject || t("No subject")}</bdi>
      </p>
      {!!letter.cc.length && (
        <p>
          {t("Cc")} · <bdi>{letter.cc.join(", ")}</bdi>
        </p>
      )}
      <p dir="auto" className="max-h-[24dvh] overflow-y-auto whitespace-pre-wrap">
        {letter.text}
      </p>
    </section>
  );
}

type Review = { request: MailboxDraftRequest; shown: MailboxDraftReview };

// All reads are explicit and kept outside the query cache. The caller keys
// this control to the editor and route so late responses cannot replace typing.
export function MailboxDraft({
  request,
  latest,
  disabled,
  occupied,
  hasFiles,
  reopen,
}: {
  request: MailboxDraftRequest;
  latest: string;
  disabled: boolean;
  occupied: boolean;
  hasFiles: boolean;
  reopen: (letter: MailboxLetter) => void;
}) {
  const available = useHasAll([review, save, discard]);
  const call = useCall();
  const opener = useRef<HTMLButtonElement>(null);
  const current = useRef<AbortController>(undefined);
  const [open, setOpen] = useState(false);
  const [reviewed, setReviewed] = useState<Review>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const [notice, setNotice] = useState("");
  const [removing, setRemoving] = useState(false);
  useLayoutEffect(
    () => () => {
      current.current?.abort();
      current.current = undefined;
    },
    [call],
  );
  if (!available) return null;
  const old = reviewed?.shown.previous;
  const proposed = reviewed?.request.reply;

  async function run(action: (signal: AbortSignal) => Promise<void>) {
    if (current.current || disabled) return;
    const controller = new AbortController();
    current.current = controller;
    setBusy(true);
    setNotice("");
    setError(undefined);
    try {
      await action(controller.signal);
    } catch (reason) {
      if (!controller.signal.aborted) {
        setReviewed(undefined);
        setRemoving(false);
        setError(asError(reason));
      }
    } finally {
      if (current.current === controller) {
        current.current = undefined;
        setBusy(false);
      }
    }
  }

  function inspect(next: MailboxDraftRequest) {
    setOpen(true);
    setRemoving(false);
    setReviewed(undefined);
    void run(async (signal) => {
      const shown = await call(review, next, signal);
      if (!signal.aborted) setReviewed({ request: next, shown });
    });
  }

  function apply() {
    if (!reviewed || (!proposed && !removing)) return;
    void run(async (signal) => {
      await call(
        proposed ? save : discard,
        { request: reviewed.request, review: reviewed.shown.review },
        signal,
      );
      if (signal.aborted) return;
      setReviewed(undefined);
      setRemoving(false);
      setNotice(
        proposed
          ? t("Saved in mailbox Drafts. Nothing sent. Open Drafts in your email app to continue there.")
          : t("Mailbox draft discarded. Your local reply is unchanged."),
      );
    });
  }

  return (
    <>
      <Button
        size="sm"
        kind="ghost"
        ref={opener}
        disabled={disabled}
        onClick={() => inspect({ ...request, reply: null })}
      >
        {t("Mailbox draft")}
      </Button>
      {open && (
        <Dialog
          open
          returnTo={opener}
          onOpenChange={(next) => {
            if (!busy) setOpen(next);
          }}
          title={
            removing
              ? t("Discard this mailbox draft?")
              : proposed
                ? t("Review mailbox save")
                : t("Mailbox draft")
          }
          about={t(
            "Saving here sends nothing. Your local reply and files stay here. Sending later leaves the mailbox draft in place.",
          )}
          actions={
            <>
              <Button disabled={busy} onClick={() => setOpen(false)}>
                {t("Close")}
              </Button>
              {reviewed && !removing && !proposed && old && (
                <>
                  <Button kind="danger" disabled={busy || disabled} onClick={() => setRemoving(true)}>
                    {t("Discard from mailbox")}
                  </Button>
                  {!occupied && old.parent === latest && (
                    <Button
                      disabled={busy || disabled}
                      onClick={() => {
                        setOpen(false);
                        reopen(old);
                      }}
                    >
                      {t("Copy to reply")}
                    </Button>
                  )}
                </>
              )}
              {reviewed && !removing && !proposed && request.reply && (
                <Button kind="primary" disabled={busy || disabled} onClick={() => inspect(request)}>
                  {t("Review mailbox save")}
                </Button>
              )}
              {(proposed || removing) && (
                <Button
                  kind={removing ? "danger" : "primary"}
                  busy={busy}
                  disabled={disabled}
                  onClick={apply}
                >
                  {removing
                    ? t("Discard mailbox draft")
                    : old
                      ? t("Replace mailbox draft")
                      : t("Save to mailbox")}
                </Button>
              )}
            </>
          }
        >
          <div className="space-y-3 text-sm wrap-anywhere">
            <p>{t("From {account} to {person}", { account: request.from, person: request.to })}</p>
            {busy && <p role="status">{t("Waiting for the mailbox…")}</p>}
            {notice && <p role="status">{notice}</p>}
            {error && (
              <>
                <ErrorNote error={error} />
                <p>{t("Check Drafts in your email app before making another change.")}</p>
              </>
            )}
            {reviewed && (
              <>
                <p>
                  {t("Folder")} · <bdi>{reviewed.shown.folder}</bdi>
                </p>
                {old ? (
                  <Letter letter={old} title={t("Current mailbox draft")} />
                ) : (
                  <p>{t("No mailbox draft saved by Chausar for this conversation.")}</p>
                )}
                {!removing && hasFiles && (
                  <p className="font-medium">
                    {t(
                      "Files will not be uploaded. Only the subject, visible addresses and plain text go to the mailbox.",
                    )}
                  </p>
                )}
                {proposed && <Letter letter={proposed} title={t("Reply to save")} />}
                {!removing && old && old.parent !== latest && (
                  <p>
                    {t(
                      "This draft replies to an earlier email. Check the latest message before replacing it.",
                    )}
                  </p>
                )}
                {!proposed && !removing && old?.parent === latest && occupied && (
                  <p>{t("Save or clear your local reply before copying this draft.")}</p>
                )}
                {!removing && !request.reply && (
                  <p>{t("Write a reply to the latest email to save a mailbox copy.")}</p>
                )}
              </>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}
