import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";
import type { Connection, OpName } from "@/contracts";
import { asError, useCall, useOperations } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Facts, Field, Input, Select } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";

const ops = {
  catalog: "connections.mail_folder_catalog",
  review: "connections.mail_folder_review",
  apply: "connections.mail_folder_change",
} as const;

type Change =
  { kind: "create"; parent: string | null; name: string } | { kind: "rename"; folder: string; name: string };
type Folder = { id: string; path: string[]; can_create_inside: boolean; can_rename: boolean };
type Review = { source: string | null; destination: string; seen: string };
type Done = { source: string | null; destination: string; receipt_id: string };
const ROOT = "";
const label = (f: Folder) => f.path.join(" / ");

export function MailFolderManager({ account }: { account: Connection }) {
  const { data } = useOperations();
  const supported = Object.values(ops).every((op) => data?.has(op));
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  if (!supported || !account.account?.id) return null;
  return (
    <>
      <Button size="sm" ref={opener} onClick={() => setOpen(true)}>
        {t("Manage mailbox folders")}
      </Button>
      {open && <Manage account={account} opener={opener} close={() => setOpen(false)} />}
    </>
  );
}

function Manage({
  account,
  opener,
  close,
}: {
  account: Connection;
  opener: React.RefObject<HTMLButtonElement | null>;
  close: () => void;
}) {
  const call = useCall();
  const target = { connection_id: account.id, account_id: account.account!.id };
  // These calls are typed here until the shared engine contract is regenerated.
  const send = <T,>(op: (typeof ops)[keyof typeof ops], input: object) =>
    call(op as OpName, { ...target, ...input } as never) as Promise<T>;
  const [kind, setKind] = useState<Change["kind"]>("create");
  const [folder, setFolder] = useState(ROOT);
  const [name, setName] = useState("");
  const [review, setReview] = useState<{ change: Change; review: Review; key: string }>();
  const [confirmed, setConfirmed] = useState<Done>();
  const submit = useRef(false);
  const list = useMutation({ mutationFn: () => send<Folder[]>(ops.catalog, {}) });
  const check = useMutation({
    mutationFn: (change: Change) => send<Review>(ops.review, { change }),
    onSuccess: (review, change) => setReview({ change, review, key: crypto.randomUUID() }),
  });
  const apply = useMutation({
    mutationFn: (input: NonNullable<typeof review>) => send<Done>(ops.apply, input),
    onSuccess: (done) => {
      setName("");
      setFolder(ROOT);
      setConfirmed(done);
      list.mutate();
    },
    onSettled: () => {
      setReview(undefined);
      submit.current = false;
    },
  });
  const busy = list.isPending || check.isPending || apply.isPending;
  const choices = (list.data ?? [])
    .filter((f) => (kind === "create" ? f.can_create_inside : f.can_rename))
    .map((f) => ({ value: f.id, label: label(f) }));
  const validFolder = !folder && kind === "create" ? true : choices.some((choice) => choice.value === folder);
  const canReview = !!list.data && !list.isError && !!name.trim() && validFolder;
  const failure = apply.error ?? check.error ?? list.error;
  const error = failure && asError(failure);
  const receipt = error?.get("receipt_id") ?? confirmed?.receipt_id;
  const address = account.account?.email ?? account.label;

  function requestReview() {
    if (!canReview || busy) return;
    apply.reset();
    setConfirmed(undefined);
    check.mutate(
      kind === "rename"
        ? { kind, folder, name: name.trim() }
        : { kind, parent: folder || null, name: name.trim() },
    );
  }

  return (
    <Dialog
      open
      title={t("Manage mailbox folders")}
      returnTo={opener}
      onOpenChange={(open) => {
        if (!open && !apply.isPending) close();
      }}
      actions={
        <>
          <Button disabled={apply.isPending} onClick={review ? () => setReview(undefined) : close}>
            {review ? t("Back") : t("Close")}
          </Button>
          {review ? (
            <Button
              kind="primary"
              busy={apply.isPending}
              onClick={() => {
                if (submit.current) return;
                submit.current = true;
                apply.mutate(review);
              }}
            >
              {review.change.kind === "create" ? t("Create folder") : t("Rename folder")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={check.isPending}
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
              review && review.change.name !== review.review.destination && (
                <bdi key="name">{review.change.name}</bdi>
              ),
            ],
            [t("Exact new folder"), review && <bdi key="to">{review.review.destination}</bdi>],
          ]}
        />
        {review ? (
          <p>{t("This changes the folder on the mail server for this account.")}</p>
        ) : (
          <>
            <Button size="sm" disabled={busy} onClick={() => list.mutate()}>
              {list.data ? t("Refresh folders") : t("Load folders")}
            </Button>
            {list.data && (
              <>
                <Field label={t("Folder change")}>
                  <Select
                    value={kind}
                    disabled={busy}
                    options={[
                      { value: "create", label: t("Create folder") },
                      { value: "rename", label: t("Rename folder") },
                    ]}
                    onChange={(next) => {
                      setKind(next === "rename" ? "rename" : "create");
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
                        setFolder(kind === "rename" ? next : next === "root" ? ROOT : next.slice(7))
                      }
                    />
                  </Field>
                ) : (
                  <p>{t("There are no regular folders available to rename.")}</p>
                )}
                <Field label={t("New folder name")}>
                  <Input
                    disabled={busy}
                    value={name}
                    maxLength={512}
                    onChange={(e) => setName(e.target.value)}
                  />
                </Field>
              </>
            )}
            <p className="text-sm text-mute">
              {t(
                "Use your mail app to delete a folder. IMAP cannot guarantee it will stay empty during deletion.",
              )}
            </p>
          </>
        )}
        {busy && <p role="status">{t("Checking folders in this mailbox…")}</p>}
        {confirmed && (
          <p role="status">
            {t("The mail server confirmed the folder change.")} <bdi>{confirmed.destination}</bdi>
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
