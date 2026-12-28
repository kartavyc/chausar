import type { Approval, Code, Connection, InboxMessage, Receipt, Thread } from "@/contracts";

export const mailTools = {
  folders: "mail.folders",
  location: "mail.location",
  mark: "mail.mark_read",
  move: "mail.move",
} as const;

export type MailTarget = {
  connection: string;
  message: string;
  account: string;
  folder: string | null;
  messageId: string;
  subject?: string | null;
  reference?: string;
  version: string;
};
export type Folder = { id: string; path: string[] };
export type MailChange = { kind: "mark"; read: boolean; key: string } | { kind: "move"; folder: Folder };

const record = (value: unknown): Record<string, unknown> | undefined =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : undefined;

function folderId(value: unknown): value is string {
  return typeof value === "string" && /^[ -~]{1,512}$/.test(value) && value.trim() === value;
}

function messageId(value: unknown): string | undefined {
  if (typeof value !== "string") return;
  const trimmed = value.trim();
  const id = trimmed.replace(/^<(.+)>$/, "$1");
  if (id.length <= 998 && /^[!-~]+$/.test(id) && /^[^@"<>\\]+@[^@"<>\\]+$/.test(id)) return `<${id}>`;
}

export function mailTarget(
  thread: Thread,
  message: InboxMessage,
  account?: Connection,
): MailTarget | undefined {
  const config = record(account?.config);
  const address = account?.account?.email;
  if (
    thread.channel !== "mail" ||
    thread.id !== message.thread_id ||
    message.direction !== "in" ||
    !account ||
    account.connector !== "mail" ||
    account.workspace_id !== thread.workspace_id ||
    thread.connection_id !== account.id ||
    account.orphaned ||
    (account.state !== "ready" && account.state !== "needs_attention") ||
    !address ||
    account.account?.id.toLowerCase() !== address.toLowerCase() ||
    typeof config?.address !== "string" ||
    config.address.toLowerCase() !== address.toLowerCase()
  )
    return;

  const meta = record(message.meta);
  const rfc = messageId(meta?.message_id);
  const external = message.external_id ?? "";
  const named = /^folder:[a-f0-9]{64}:(.+)$/.exec(external);
  const coordinates = /^([1-9][0-9]*):([1-9][0-9]*)$/.exec(named?.[1] ?? external);
  if (!rfc || !coordinates || coordinates.slice(1).some((n) => Number(n) > 0xffffffff)) return;

  let folder: string | null = null;
  if (named) {
    const ids = meta?.folder_ids;
    if (
      !Array.isArray(ids) ||
      ids.length !== 1 ||
      !folderId(ids[0]) ||
      ids[0].toUpperCase() === "INBOX" ||
      typeof meta?.approval_mailbox !== "string" ||
      !meta.approval_mailbox
    )
      return;
    folder = ids[0];
  }
  return {
    connection: account.id,
    message: message.id,
    account: account.label && account.label !== address ? `${account.label} (${address})` : address,
    folder,
    messageId: rfc,
    subject: message.subject,
    // Invalidation only. The connector validates the account binding and exact IMAP UID again.
    version: JSON.stringify([
      thread.workspace_id,
      thread.id,
      account.id,
      account.updated_at,
      account.label,
      account.account,
      account.config,
      account.belongs_to,
      message.id,
      message.subject,
      external,
      rfc,
      folder,
      meta?.approval_mailbox,
    ]),
  };
}

export function mailFolders(output: unknown, connection: string): Folder[] | undefined {
  const payload = record(output);
  if (payload?.connection_id !== connection || !Array.isArray(payload.folders)) return;
  const ids = new Set<string>();
  const folders: Folder[] = [];
  for (const row of payload.folders) {
    const { id, path } = record(row) ?? {};
    if (
      !folderId(id) ||
      id.toUpperCase() === "INBOX" ||
      ids.has(id) ||
      !Array.isArray(path) ||
      !path.length ||
      !path.every((p) => typeof p === "string")
    )
      return;
    ids.add(id);
    folders.push({ id, path });
  }
  return folders;
}

export function mailLocation(target: MailTarget, output: unknown): MailTarget | undefined {
  const location = record(output);
  if (
    location?.connection_id !== target.connection ||
    location.message_id !== target.message ||
    (location.folder !== null && (!folderId(location.folder) || location.folder.toUpperCase() === "INBOX")) ||
    typeof location.reference !== "string" ||
    !/^[a-f0-9]{64}$/.test(location.reference) ||
    typeof location.external_id !== "string" ||
    !/^[1-9][0-9]*:[1-9][0-9]*$/.test(location.external_id) ||
    location.external_id.split(":").some((n) => Number(n) > 0xffffffff)
  )
    return;
  return {
    ...target,
    folder: location.folder,
    reference: location.reference,
    version: JSON.stringify([target.version, location.folder, location.external_id, location.reference]),
  };
}

export function mailLocationCall(target: MailTarget) {
  return {
    name: mailTools.location,
    input: { connection_id: target.connection, message_id: target.message },
  };
}

export function mailCall(target: MailTarget, change: MailChange) {
  const connection_id = target.connection;
  return change.kind === "mark"
    ? {
        name: mailTools.mark,
        input: {
          connection_id,
          message_id: target.message,
          read: change.read,
          key: change.key,
          ...(target.reference && { reference: target.reference }),
        },
      }
    : {
        name: mailTools.move,
        input: { connection_id, message_ids: [target.message], destination: change.folder.id },
      };
}

function moved(value: unknown, id: string) {
  if (!Array.isArray(value)) return false;
  const item = record(value[0]);
  return (
    value.length === 1 &&
    item?.message_id === id &&
    typeof item.external_id === "string" &&
    /^[1-9][0-9]*:[1-9][0-9]*$/.test(item.external_id)
  );
}

export function mailProof(output: unknown, id: string, change: MailChange) {
  const payload = record(output);
  if (!payload) return false;
  return change.kind === "mark"
    ? payload.message_id === id && payload.read === change.read
    : payload.destination === change.folder.id && moved(payload.moved, id);
}

export function mailReceiptId(output: unknown) {
  const id = record(output)?.receipt_id;
  return typeof id === "string" && id ? id : undefined;
}

export function receiptChange(receipt: Receipt, target: MailTarget): MailChange | undefined {
  const request = record(receipt.request);
  if (request?.connection_id !== target.connection) return;
  if (
    receipt.tool === mailTools.mark &&
    request.message_id === target.message &&
    typeof request.read === "boolean"
  )
    return { kind: "mark", read: request.read, key: receipt.key };
  if (
    receipt.tool === mailTools.move &&
    Array.isArray(request.message_ids) &&
    request.message_ids.includes(target.message) &&
    folderId(request.destination)
  ) {
    return { kind: "move", folder: { id: request.destination, path: [request.destination] } };
  }
}

export function receiptProvesChange(receipt: Receipt, target: MailTarget, change: MailChange) {
  if (receipt.state !== "confirmed") return false;
  if (change.kind === "mark") return mailProof(receipt.response, target.message, change);
  const payload = record(receipt.response);
  return (
    payload?.destination === change.folder.id &&
    Array.isArray(payload.moved) &&
    moved(
      payload.moved.filter((item: unknown) => record(item)?.message_id === target.message),
      target.message,
    )
  );
}

export function mailFailure(code: Code, receipt?: string) {
  if (code === "approval_required") return "approval";
  if (receipt || ["uncertain", "timeout", "internal", "cancelled"].includes(code)) return "uncertain";
  if (["conflict", "auth_required", "not_found"].includes(code)) return "stale";
  return "rejected";
}

export type Notice = {
  kind: ReturnType<typeof mailFailure> | "confirmed" | "recorded" | "sending";
  change: MailChange;
  receipt?: string;
  approval?: string;
};

export function blockingMailReceipt(receipts: Receipt[], target: MailTarget, kind?: MailChange["kind"]) {
  let moved: { receipt: Receipt; change: MailChange } | undefined;
  for (const receipt of receipts) {
    const change = receiptChange(receipt, target);
    if (!change) continue;
    if (receipt.state === "sending" || receipt.state === "uncertain") return { receipt, change };
    if (
      !moved &&
      change.kind === "move" &&
      receipt.state === "confirmed" &&
      !(kind === "mark" && target.reference && target.folder && receiptProvesChange(receipt, target, change))
    )
      moved = { receipt, change };
  }
  return moved;
}

function receiptNotice(receipt: Receipt, target: MailTarget, change: MailChange): Notice {
  let kind: Notice["kind"];
  switch (receipt.state) {
    case "sending":
    case "uncertain":
      kind = receipt.state;
      break;
    case "confirmed":
      kind = receiptProvesChange(receipt, target, change) ? "confirmed" : "recorded";
      break;
    default:
      kind = "rejected";
  }
  return { kind, change, receipt: receipt.id };
}

export function mailActivity(
  target: MailTarget,
  receipts: Receipt[],
  notice?: Notice,
  linked?: Receipt,
  approval?: Approval,
): Notice | undefined {
  const blocked = blockingMailReceipt(receipts, target);
  if (blocked && (blocked.receipt.state !== "confirmed" || !notice || notice.change.kind === "move"))
    return receiptNotice(blocked.receipt, target, blocked.change);
  if (notice?.kind === "approval") {
    if (!approval || approval.state === "pending" || approval.state === "approved") return notice;
    if (approval.state !== "done") return { ...notice, kind: "rejected" };
    const receipt = mailReceiptId(approval.result);
    const verified = receipt && mailProof(approval.result, target.message, notice.change);
    return { ...notice, kind: verified ? "confirmed" : "uncertain", receipt };
  }
  if (notice?.kind === "uncertain") {
    // When the connection dropped before a reply, match the durable receipt to this exact attempt.
    const change = notice.change;
    const receipt =
      linked ??
      (change.kind === "mark"
        ? receipts.find(
            (row) =>
              receiptChange(row, target)?.kind === "mark" && row.key === `${mailTools.mark}:${change.key}`,
          )
        : undefined);
    const originalChange = receipt && receiptChange(receipt, target);
    // A manual decision has no provider response. Describe only what Activity recorded.
    if (receipt && originalChange) return receiptNotice(receipt, target, originalChange);
  }
  return notice;
}

export function blocksMailboxChange(
  notice: Notice | undefined,
  kind?: MailChange["kind"],
  target?: MailTarget,
): boolean {
  return (
    !!notice &&
    (["uncertain", "sending", "approval"].includes(notice.kind) ||
      (notice.change.kind === "move" &&
        (notice.kind === "recorded" ||
          (notice.kind === "confirmed" && !(kind === "mark" && target?.reference && target.folder)))))
  );
}
