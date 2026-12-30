import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { MailboxDraftRequest, MailboxDraftReview, MailboxLetter } from "@/contracts";
import { asError, useCall, useHasAll, type EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, bytes } from "@/kit";
import { FileList, useSelection, type Picked } from "./files";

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

type Review = {
  request: MailboxDraftRequest;
  shown: MailboxDraftReview;
};

// All reads are explicit and kept outside the query cache. The caller keys
// this control to the editor and route so late responses cannot replace typing.
export function MailboxDraft({
  request,
  latest,
  disabled,
  occupied,
  selection,
  copyText,
  reopen,
}: {
  request: MailboxDraftRequest;
  latest: string;
  disabled: boolean;
  occupied: boolean;
  selection: ReturnType<typeof useSelection>;
  copyText: (words: string) => void;
  reopen: (letter: MailboxLetter, files: Picked[]) => void;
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
  const previous = reviewed?.shown.previous_files ?? [];
  const restored = useMemo(
    () =>
      (reviewed?.shown.previous_files ?? []).flatMap(({ pin }) =>
        pin?.path && pin.version ? [{ ...pin, path: pin.path, version: pin.version }] : [],
      ),
    [reviewed],
  );
  const complete = restored.length === previous.length;
  const oldSelection = useSelection(complete ? restored : [], selection.enabled, true);
  if (!available) return null;
  const old = reviewed?.shown.previous;
  const wordsOnly = !occupied && !!old && (old.parent !== latest || previous.length > 0);
  // An older engine can return both letters without an ordering.
  const comparison = reviewed && "comparison" in reviewed.shown ? reviewed.shown.comparison : undefined;
  const same = comparison === "same";
  const proposed = reviewed?.request.reply;
  const selected = selection.rows.map(({ pin }) => pin);
  const read = { ...request, reply: null };
  const blocked = !!selection.blocked && !!proposed;
  const withFiles = !!reviewed?.request.files?.length;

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

  function close() {
    if (busy) return;
    setOpen(false);
    setReviewed(undefined);
    setRemoving(false);
  }

  function inspect(next: MailboxDraftRequest, discardReview = false) {
    setOpen(true);
    setRemoving(false);
    setReviewed(undefined);
    void run(async (signal) => {
      const shown = await call(review, next, signal);
      if (!signal.aborted) {
        setReviewed({ request: next, shown });
        setRemoving(discardReview && !!shown.previous);
      }
    });
  }

  function apply() {
    if (!reviewed || same || blocked || (!proposed && !removing)) return;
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
        onClick={() =>
          inspect(
            !request.reply || selection.blocked
              ? read
              : selected.length
                ? { ...request, files: selected }
                : request,
          )
        }
      >
        {t("Mailbox draft")}
      </Button>
      {open && (
        <Dialog
          open
          returnTo={opener}
          onOpenChange={(next) => {
            if (!next) close();
          }}
          title={
            removing
              ? t("Discard this mailbox draft?")
              : proposed && !same
                ? t("Review mailbox save")
                : t("Mailbox draft")
          }
          about={
            withFiles && !same
              ? t("Saving will copy these files to this mailbox. No email will be sent.")
              : t("Your local reply stays here. Sending later leaves the mailbox draft in place.")
          }
          actions={
            <>
              <Button disabled={busy} onClick={close}>
                {t("Close")}
              </Button>
              {reviewed && !removing && old && (
                <>
                  <Button
                    kind="danger"
                    disabled={busy || disabled}
                    onClick={() => (proposed ? inspect(read, true) : setRemoving(true))}
                  >
                    {t("Discard from mailbox")}
                  </Button>
                  {wordsOnly && (
                    <Button
                      disabled={busy || disabled}
                      onClick={() => {
                        close();
                        copyText(old.text);
                      }}
                    >
                      {t("Copy text only")}
                    </Button>
                  )}
                  {!occupied && old.parent === latest && complete && (
                    <Button
                      disabled={busy || disabled || !!oldSelection.blocked}
                      onClick={() => {
                        close();
                        reopen(old, restored);
                      }}
                    >
                      {t("Copy to reply")}
                    </Button>
                  )}
                </>
              )}
              {((proposed && !same) || removing) && (
                <Button
                  kind={removing ? "danger" : "primary"}
                  busy={busy}
                  disabled={disabled || blocked}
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
                {request.reply && (
                  <>
                    <p>
                      {t(
                        "We can’t tell which version is newer. Check the recipients and files before sending.",
                      )}
                    </p>
                    <Letter letter={request.reply} title={t("Your local reply")} />
                    <FileList selection={selection} review disabled={busy} />
                    {!!(request.reply.cc.length || selected.length) && (
                      <p>
                        {t(
                          "To keep just the words, open Local drafts, enter a new name and choose Copy text only.",
                        )}
                      </p>
                    )}
                  </>
                )}
              </>
            )}
            {reviewed && (
              <>
                <p>
                  {t("Folder")} · <bdi>{reviewed.shown.folder}</bdi>
                </p>
                {old && proposed && comparison != null && (
                  <p className="font-medium">
                    {same
                      ? t("Your local reply matches the mailbox draft. There’s nothing to save.")
                      : comparison === "local_newer"
                        ? t("Your local reply is newer than the mailbox draft.")
                        : t("These drafts differ. We can’t tell which version is newer.")}
                  </p>
                )}
                {old ? (
                  <>
                    <Letter letter={old} title={t("Current mailbox draft")} />
                    {complete ? (
                      <FileList selection={oldSelection} review disabled={busy} />
                    ) : (
                      <>
                        {previous.map((file) => (
                          <p key={file.name}>
                            <bdi>{file.name}</bdi> · {bytes(file.size)}
                          </p>
                        ))}
                        <p>
                          {t(
                            "Some original files are unavailable here. Open this draft in your email app to keep all attachments.",
                          )}
                        </p>
                      </>
                    )}
                  </>
                ) : (
                  <p>{t("No mailbox draft saved by Chausar for this conversation.")}</p>
                )}
                {proposed && !same && (
                  <>
                    <Letter letter={proposed} title={t("Reply to save")} />
                    {withFiles && <FileList selection={selection} review disabled={busy} />}
                    <p className="font-medium">
                      {withFiles
                        ? t("Your local reply stays here. Sending later leaves the mailbox draft in place.")
                        : previous.length
                          ? t("Replacing this draft will remove its attachments. No email will be sent.")
                          : t("No email will be sent.")}
                    </p>
                  </>
                )}
                {!proposed && !removing && selection.blocked && <p role="status">{selection.blocked}</p>}
                {!removing && wordsOnly && (old.parent !== latest || !complete || oldSelection.blocked) && (
                  <p>
                    {t(
                      "Only the message text will be copied. Check the subject, Cc and files again. The original draft stays unchanged.",
                    )}
                  </p>
                )}
                {!removing && old && old.parent !== latest && (
                  <p>
                    {t(
                      "This draft replies to an earlier email. Check the latest message before replacing it.",
                    )}
                  </p>
                )}
                {!proposed && !removing && old && occupied && (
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
