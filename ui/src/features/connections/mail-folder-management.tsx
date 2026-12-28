import { useLayoutEffect, useRef, useState } from "react";
import type { Connection, FolderChoice, FolderResult, Input as OperationInput } from "@/contracts";
import { asError, type EngineError, useCall, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Facts, Field, Input, Select } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";

const ops = {
  catalog: "connections.mail_folder_catalog",
  review: "connections.mail_folder_review",
  apply: "connections.mail_folder_change",
} as const;

type Change = OperationInput<typeof ops.review>["change"];
type Request = keyof typeof ops;
type Pending = { request: Request; controller: AbortController };
const ROOT = "";

export function MailFolderManager({ account }: { account: Connection }) {
  const supported = useHasAll(Object.values(ops));
  const workspace = useWorkspace().id;
  const accountId = account.account?.id;
  if (!supported || !accountId || account.workspace_id !== workspace) return null;
  return (
    <FolderControl
      key={JSON.stringify([workspace, account.id, accountId, account.updated_at])}
      target={{ connection_id: account.id, account_id: accountId }}
      account={account}
    />
  );
}

function FolderControl({
  target,
  account,
}: {
  target: OperationInput<typeof ops.catalog>;
  account: Connection;
}) {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  return (
    <>
      <Button size="sm" ref={opener} onClick={() => setOpen(true)}>
        {t("Manage mailbox folders")}
      </Button>
      {open && <Manage target={target} account={account} opener={opener} close={() => setOpen(false)} />}
    </>
  );
}

function Manage({
  target,
  account,
  opener,
  close,
}: {
  target: OperationInput<typeof ops.catalog>;
  account: Connection;
  opener: React.RefObject<HTMLButtonElement | null>;
  close: () => void;
}) {
  const call = useCall();
  const [kind, setKind] = useState<Change["kind"]>("create");
  const [folder, setFolder] = useState(ROOT);
  const [name, setName] = useState("");
  const [catalog, setCatalog] = useState<FolderChoice[]>();
  const [review, setReview] = useState<OperationInput<typeof ops.apply>>();
  const [confirmed, setConfirmed] = useState<FolderResult>();
  const [pending, setPending] = useState<Request>();
  const [error, setError] = useState<EngineError>();
  const [receiptToCheck, setReceiptToCheck] = useState<string>();
  const active = useRef<Pending>(undefined);
  useLayoutEffect(
    () => () => {
      active.current?.controller.abort();
      active.current = undefined;
    },
    [call],
  );

  const busy = pending !== undefined;
  const deleting = kind === "delete";
  const choices = (catalog ?? [])
    .filter((f) => (kind === "create" ? f.can_create_inside : deleting ? f.can_delete : f.can_rename))
    .map((f) => ({ value: f.id, label: f.path.join(" / ") }));
  const validFolder = !folder && kind === "create" ? true : choices.some((choice) => choice.value === folder);
  const canReview = !!catalog && (deleting || !!name.trim()) && validFolder;
  const receipt = receiptToCheck ?? confirmed?.receipt_id;
  const address = account.account?.email ?? account.label;
  const deleteReview = review?.change.kind === "delete";

  async function run(request: Request, perform: (signal: AbortSignal, pending: Pending) => Promise<void>) {
    if (active.current) return;
    const controller = new AbortController();
    const pending = { request, controller };
    active.current = pending;
    setPending(request);
    setError(undefined);
    try {
      await perform(controller.signal, pending);
    } catch (reason) {
      if (controller.signal.aborted) return;
      const failure = asError(reason);
      if (pending.request === "apply" || failure.code === "conflict") {
        setCatalog(undefined);
        setFolder(ROOT);
      }
      setError(failure);
      const receiptId = failure.get("receipt_id");
      if (receiptId) setReceiptToCheck(receiptId);
    } finally {
      if (active.current === pending) {
        active.current = undefined;
        setPending(undefined);
        if (request === "apply") setReview(undefined);
      }
    }
  }

  async function loadFolders(signal: AbortSignal) {
    setCatalog(undefined);
    const next = await call(ops.catalog, target, signal);
    if (!signal.aborted) setCatalog(next);
  }

  function requestReview() {
    if (!canReview) return;
    const change: Change = deleting
      ? { kind, folder }
      : kind === "rename"
        ? { kind, folder, name: name.trim() }
        : { kind, parent: folder || null, name: name.trim() };
    void run("review", async (signal) => {
      setConfirmed(undefined);
      const reviewed = await call(ops.review, { ...target, change }, signal);
      if (!signal.aborted) setReview({ ...target, change, review: reviewed, key: crypto.randomUUID() });
    });
  }

  function applyReview() {
    if (!review) return;
    void run("apply", async (signal, pending) => {
      const done = await call(ops.apply, review, signal);
      if (signal.aborted) return;
      setName("");
      setFolder(ROOT);
      setReview(undefined);
      setReceiptToCheck(undefined);
      setConfirmed(done);
      pending.request = "catalog";
      setPending("catalog");
      await loadFolders(signal);
    });
  }

  function dismiss() {
    if (active.current?.request === "apply") return;
    close();
  }

  return (
    <Dialog
      open
      title={t("Manage mailbox folders")}
      returnTo={opener}
      onOpenChange={(open) => {
        if (!open) dismiss();
      }}
      actions={
        <>
          <Button
            disabled={pending === "apply"}
            onClick={review ? () => active.current?.request !== "apply" && setReview(undefined) : dismiss}
          >
            {review ? t("Back") : t("Close")}
          </Button>
          {review ? (
            <Button
              kind={deleteReview ? "danger" : "primary"}
              busy={pending === "apply"}
              onClick={applyReview}
            >
              {deleteReview
                ? t("Delete folder")
                : review.change.kind === "create"
                  ? t("Create folder")
                  : t("Rename folder")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={pending === "review"}
              disabled={busy || !canReview}
              onClick={requestReview}
            >
              {t("Review folder change")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-4 wrap-anywhere">
        <Facts
          rows={[
            [t("Mailbox"), <bdi key="account">{address}</bdi>],
            [t("Connection"), account.label !== address && <bdi key="connection">{account.label}</bdi>],
            [t("Current folder"), review?.review.source && <bdi key="from">{review.review.source}</bdi>],
            [
              t("New folder name"),
              review &&
                review.change.kind !== "delete" &&
                review.change.name !== review.review.destination && (
                  <bdi key="name">{review.change.name}</bdi>
                ),
            ],
            [
              t("Exact new folder"),
              review?.review.destination && <bdi key="to">{review.review.destination}</bdi>,
            ],
          ]}
        />
        {review ? (
          <p>
            {deleteReview
              ? t(
                  "This permanently deletes the folder from this mailbox. Mail added after the final check could be deleted too. Pause rules and other apps that can add mail to this folder.",
                )
              : t("This changes the folder on the mail server for this account.")}
          </p>
        ) : (
          <>
            <Button size="sm" disabled={busy} onClick={() => void run("catalog", loadFolders)}>
              {catalog ? t("Refresh folders") : t("Load folders")}
            </Button>
            {catalog && (
              <>
                <Field label={t("Folder change")}>
                  <Select
                    value={kind}
                    disabled={busy}
                    options={[
                      { value: "create", label: t("Create folder") },
                      { value: "rename", label: t("Rename folder") },
                      { value: "delete", label: t("Delete folder") },
                    ]}
                    onChange={(next) => {
                      setKind(next === "rename" || next === "delete" ? next : "create");
                      setFolder(ROOT);
                    }}
                  />
                </Field>
                {kind === "create" || choices.length > 0 ? (
                  <Field label={kind === "create" ? t("Parent folder") : t("Current folder")}>
                    <Select
                      value={kind === "create" ? (folder ? "folder:" + folder : "root") : folder || undefined}
                      placeholder={t("Choose a folder")}
                      disabled={busy}
                      options={
                        kind === "create"
                          ? [
                              { value: "root", label: t("Top level") },
                              ...choices.map((f) => ({ ...f, value: "folder:" + f.value })),
                            ]
                          : choices
                      }
                      onChange={(next) =>
                        setFolder(kind !== "create" ? next : next === "root" ? ROOT : next.slice(7))
                      }
                    />
                  </Field>
                ) : (
                  <p>
                    {deleting
                      ? t("There are no regular folders available to delete.")
                      : t("There are no regular folders available to rename.")}
                  </p>
                )}
                {!deleting && (
                  <Field label={t("New folder name")}>
                    <Input
                      disabled={busy}
                      value={name}
                      maxLength={512}
                      onChange={(e) => setName(e.target.value)}
                    />
                  </Field>
                )}
              </>
            )}
          </>
        )}
        {busy && <p role="status">{t("Checking folders in this mailbox…")}</p>}
        {confirmed && (
          <p role="status">
            {confirmed.destination
              ? t("The mail server confirmed the folder change.")
              : t("The mail server confirmed the folder was deleted.")}{" "}
            <bdi>{confirmed.destination ?? confirmed.source}</bdi>
          </p>
        )}
        {error && (
          <div role="alert">
            <p>{said(error.message)}</p>
            {error.recovery && <p>{said(error.recovery)}</p>}
          </div>
        )}
        {receipt && canOpen("receipt") && (
          <Button size="sm" kind="ghost" onClick={() => openPanel("receipt", receipt)}>
            {t("View receipt")}
          </Button>
        )}
      </div>
    </Dialog>
  );
}
