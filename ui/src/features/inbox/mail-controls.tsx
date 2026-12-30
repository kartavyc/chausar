import { FolderInput, MailOpen } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import type { Connection, InboxMessage, Thread } from "@/contracts";
import { asError, opQuery, useAction, useCall, useEngine, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Facts, Field, Select } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { MailFiling } from "./mail-filing";
import {
  type Folder,
  type MailChange,
  type MailTarget,
  type Notice,
  blockingMailReceipt,
  blocksMailboxChange,
  mailActivity,
  mailCall,
  mailFailure,
  mailFolders,
  mailLocation,
  mailLocationCall,
  mailProof,
  mailReceiptId,
  mailTarget,
  mailTools,
} from "./mail-organization";

type Review = { kind: MailChange["kind"]; target: MailTarget };
export function MailControls({
  owner,
  thread,
  message,
  account,
}: {
  owner: boolean;
  thread: Thread;
  message: InboxMessage;
  account?: Connection;
}) {
  const filed = mailTarget(thread, message, account);
  const enabled = owner && !!filed;
  const tool = (name: string) => ({ query: name, limit: 20 });
  const markTool = useOp("tools.search", tool(mailTools.mark), { enabled, topics: ["connections"] });
  const locationTool = useOp("tools.search", tool(mailTools.location), { enabled, topics: ["connections"] });
  const readLocation = locationTool.data?.some((x) => x.name === mailTools.location) ?? false;
  const folderTool = useOp("tools.search", tool(mailTools.folders), {
    enabled: enabled && filed.folder === null,
    topics: ["connections"],
  });
  const moveTool = useOp("tools.search", tool(mailTools.move), {
    enabled: enabled && filed.folder === null,
    topics: ["connections"],
  });
  const receipts = useOp("receipts.list", {}, { enabled });
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const location = useQuery({
    ...opQuery(
      engine,
      workspace,
      "tools.call",
      filed ? mailLocationCall(filed) : { name: mailTools.location, input: {} },
      ["connections", "inbox", "receipts"],
    ),
    enabled: enabled && readLocation,
  });
  const located = filed && readLocation ? mailLocation(filed, location.data) : undefined;
  const target = located ?? filed;
  const version = enabled ? target?.version : undefined;
  const client = useQueryClient();
  const call = useCall();
  const action = useAction("tools.call", { quiet: true });
  const [review, setReview] = useState<Review>();
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState(false);
  const inFlight = useRef(false);
  const current = useRef<string | undefined>(undefined);
  const opener = useRef<HTMLButtonElement>(null);
  const approval = useOp(
    "approvals.get",
    { id: notice?.approval ?? "" },
    {
      enabled: enabled && !!notice?.approval,
    },
  );
  const linkedReceipt = useOp(
    "receipts.get",
    { id: notice?.receipt ?? "" },
    {
      enabled: enabled && !!notice?.receipt,
    },
  );
  useLayoutEffect(() => {
    current.current = version;
    return () => {
      current.current = undefined;
    };
  }, [version]);

  if (!enabled || !target) return null;
  const canMark = !markTool.error && markTool.data?.some((x) => x.name === mailTools.mark);
  const canMove =
    filed?.folder === null &&
    !folderTool.error &&
    folderTool.data?.some((x) => x.name === mailTools.folders) &&
    !moveTool.error &&
    moveTool.data?.some((x) => x.name === mailTools.move);
  if (!canMark && !canMove) return null;

  const liveNotice = mailActivity(target, receipts.data ?? [], notice, linkedReceipt.data, approval.data);
  const receiptId =
    liveNotice?.receipt ?? (location.error ? asError(location.error).get("receipt_id") : undefined);
  const locationBlocked =
    !locationTool.data || !!locationTool.error || (readLocation && (!located || !!location.error));
  const blocked = (kind: Review["kind"]) =>
    locationBlocked ||
    (kind === "move" && target.folder !== null) ||
    !!receipts.error ||
    !receipts.data ||
    blocksMailboxChange(liveNotice, kind, target);
  const reviewChanged = review && review.target.version !== target.version;
  const start = (kind: Review["kind"], button: HTMLButtonElement) => {
    if (blocked(kind) || busy) return;
    opener.current = button;
    setReview({ kind, target });
    setNotice(undefined);
  };

  function refreshTarget() {
    void client.invalidateQueries({ queryKey: ["inbox.thread", workspace, { id: thread.id }] });
    void client.invalidateQueries({ queryKey: ["connections.list", workspace] });
    if (readLocation) void location.refetch();
  }

  async function apply({ target: proposed }: Review, change: MailChange) {
    if (inFlight.current || blocked(change.kind) || current.current !== proposed.version) return;
    inFlight.current = true;
    setBusy(true);
    let dispatched = false;
    try {
      const [connection, view, recent] = await Promise.all([
        call("connections.get", { id: proposed.connection }),
        call("inbox.thread", { id: thread.id }),
        call("receipts.list", {}),
      ]);
      if (!current.current) return;
      const message = view.messages.find((m) => m.id === proposed.message);
      const verified = message && mailTarget(view.thread, message, connection);
      const latest =
        verified &&
        (readLocation
          ? mailLocation(verified, await call("tools.call", mailLocationCall(verified)))
          : verified);
      if (latest?.version !== proposed.version || current.current !== proposed.version) {
        setNotice({ kind: "stale", change });
        refreshTarget();
        return;
      }
      if (blockingMailReceipt(recent, proposed, change.kind)) {
        // Let the receipt query display the original change, never the unsubmitted review.
        void receipts.refetch();
        return;
      }
      dispatched = true;
      const out = await action.mutateAsync(mailCall(proposed, change));
      const receipt = mailReceiptId(out);
      setNotice({
        kind: receipt && mailProof(out, proposed.message, change) ? "confirmed" : "uncertain",
        change,
        receipt,
      });
    } catch (err) {
      const error = asError(err);
      const receipt = error.get("receipt_id");
      const kind = dispatched ? mailFailure(error.code, receipt) : "stale";
      if (kind === "stale") refreshTarget();
      setNotice({
        kind,
        change,
        receipt,
        approval: error.get("approval_id"),
      });
    } finally {
      inFlight.current = false;
      setBusy(false);
      setReview(undefined);
      if (dispatched) {
        void receipts.refetch();
        if (readLocation) void location.refetch();
      }
    }
  }

  return (
    <div className="mt-2 space-y-2 text-sm text-fg2">
      <div className="flex flex-wrap items-center gap-2">
        {canMark && (
          <Button
            size="sm"
            icon={MailOpen}
            kind="ghost"
            aria-disabled={blocked("mark") || busy || undefined}
            onClick={(e) => start("mark", e.currentTarget)}
          >
            {t("Mark read or unread")}
          </Button>
        )}
        {canMove && (
          <Button
            size="sm"
            icon={FolderInput}
            kind="ghost"
            aria-disabled={blocked("move") || busy || undefined}
            onClick={(e) => start("move", e.currentTarget)}
          >
            {t("Move email")}
          </Button>
        )}
        {account && <MailFiling account={account} />}
      </div>
      <div role="status" className="space-y-1 wrap-anywhere">
        {receipts.error && <p>{t("Couldn’t check earlier mailbox changes.")}</p>}
        {location.error && <p>{t("Couldn’t verify the email’s current folder.")}</p>}
        {liveNotice && <p>{mailNotice(liveNotice)}</p>}
      </div>
      {receiptId && canOpen("receipt") && (
        <Button size="sm" kind="ghost" onClick={() => openPanel("receipt", receiptId)}>
          {t("View receipt")}
        </Button>
      )}
      {liveNotice?.approval && canOpen("approval") && (
        <Button size="sm" kind="ghost" onClick={() => openPanel("approval", liveNotice.approval!)}>
          {t("View approval")}
        </Button>
      )}
      {review && (
        <MailboxReview
          review={review}
          stale={!!reviewChanged || blocked(review.kind) || !(review.kind === "mark" ? canMark : canMove)}
          busy={busy}
          opener={opener}
          onClose={() => setReview(undefined)}
          apply={(change) => void apply(review, change)}
        />
      )}
    </div>
  );
}

function mailNotice(notice: Notice) {
  switch (notice.kind) {
    case "confirmed":
      return notice.change.kind === "move"
        ? t("The mail server confirmed the move to {folder}. The conversation copy stays here.", {
            folder: notice.change.folder.id,
          })
        : notice.change.read
          ? t("The mail server confirmed the email was marked read.")
          : t("The mail server confirmed the email was marked unread.");
    case "recorded":
      return t("The result was recorded in Activity.");
    case "sending":
      return t("Waiting for the mail server to confirm an earlier change.");
    case "uncertain":
      return notice.change.kind === "move"
        ? t(
            "The move to {folder} is unconfirmed. Check Inbox and the destination in your mailbox before recording the result in Activity.",
            {
              folder: notice.change.folder.id,
            },
          )
        : t(
            "The read status change is unconfirmed. Check this email in your mailbox before recording the result in Activity.",
          );
    case "stale":
      return t("The email, mailbox or folder could not be verified. Check them before opening a new review.");
    case "approval":
      return t("This mailbox change is waiting for approval.");
    default:
      return t("The mailbox change could not proceed. Check the original mailbox and its permissions.");
  }
}

function MailboxReview({
  review,
  stale,
  busy,
  opener,
  onClose,
  apply,
}: {
  review: Review;
  stale: boolean;
  busy: boolean;
  opener: React.RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  apply: (change: MailChange) => void;
}) {
  const { kind, target } = review;
  const move = kind === "move";
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const load = useQuery({
    ...opQuery(
      engine,
      workspace,
      "tools.call",
      {
        name: mailTools.folders,
        input: { connection_id: target.connection },
      },
      ["connections"],
    ),
    enabled: move && !stale,
    staleTime: 0,
  });
  const [chosen, choose] = useState<Folder>();
  const [status, setStatus] = useState<"read" | "unread">();
  const folders = load.data === undefined ? undefined : mailFolders(load.data, target.connection);
  const folder = folders?.find((f) => f.id === chosen?.id);
  const sameFolder = folder && JSON.stringify(folder.path) === JSON.stringify(chosen?.path);
  const useFolder = move && !load.isFetching && !load.error && sameFolder ? folder : undefined;
  const canApply = !stale && (move ? !!useFolder : !!status);
  const label = (f: Folder) => {
    const path = f.path.join(" / ");
    return path === f.id ? f.id : `${path} (${f.id})`;
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
      returnTo={opener}
      title={move ? t("Review email move") : t("Review mailbox read status")}
      about={
        move
          ? t("This moves one email on the mail server. Chausar keeps its conversation copy.")
          : t("This changes the email on the mail server. Chausar’s unread badge is separate.")
      }
      actions={
        <>
          <Button disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={busy}
            disabled={!canApply && !busy}
            onClick={() => {
              if (!canApply) return;
              if (useFolder) apply({ kind: "move", folder: useFolder });
              else if (status) apply({ kind: "mark", read: status === "read", key: crypto.randomUUID() });
            }}
          >
            {move
              ? t("Move this email")
              : status === "read"
                ? t("Mark email as read")
                : status === "unread"
                  ? t("Mark email as unread")
                  : t("Confirm read status")}
          </Button>
        </>
      }
    >
      <div className="space-y-4 wrap-anywhere">
        <Facts
          rows={[
            [t("Mailbox"), <bdi key="account">{target.account}</bdi>],
            [
              t("Source folder"),
              target.folder === null ? t("Inbox") : <bdi key="source">{target.folder}</bdi>,
            ],
            [t("Subject"), <bdi key="subject">{target.subject || t("No subject")}</bdi>],
            [t("Message-ID"), <bdi key="message">{target.messageId}</bdi>],
            [t("Exact destination"), useFolder && <bdi key="destination">{useFolder.id}</bdi>],
          ]}
        />
        {busy ? (
          <p role="status">{t("Checking this email and waiting for the mail server…")}</p>
        ) : stale ? (
          <p role="status">
            {t("This review is out of date. Close it and check the email before continuing.")}
          </p>
        ) : move ? (
          <>
            {load.isFetching ? (
              <p role="status">{t("Checking folders in this mailbox…")}</p>
            ) : load.error || !folders ? (
              <div role="status">
                <p>{t("Couldn’t verify folders in this mailbox.")}</p>
                <Button size="sm" onClick={() => void load.refetch()}>
                  {t("Check folders again")}
                </Button>
              </div>
            ) : folders.length === 0 ? (
              <p role="status">{t("This mailbox has no selectable destination folders.")}</p>
            ) : (
              <Field label={t("Destination folder")}>
                <Select
                  value={useFolder?.id}
                  options={folders.map((f) => ({ value: f.id, label: label(f) }))}
                  onChange={(id) => choose(folders.find((f) => f.id === id))}
                />
              </Field>
            )}
          </>
        ) : (
          <Field label={t("Set mailbox read status to")}>
            <Select
              value={status}
              onChange={setStatus}
              options={[
                { value: "read", label: t("Read on the server") },
                { value: "unread", label: t("Unread on the server") },
              ]}
            />
          </Field>
        )}
      </div>
    </Dialog>
  );
}
