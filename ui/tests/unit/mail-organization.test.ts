import { describe, expect, it } from "vitest";
import type { Connection, InboxMessage, Receipt, Thread } from "@/contracts";
import {
  blocksMailboxChange,
  mailActivity,
  mailCall,
  mailFailure,
  mailFolders,
  mailLocation,
  mailProof,
  mailReceiptId,
  mailTarget,
  receiptChange,
  receiptProvesChange,
} from "@/features/inbox/mail-organization";

const address = "desk@example.invalid";
const account: Connection = {
  id: "con_desk",
  workspace_id: "desk",
  connector: "mail",
  label: "Orders",
  state: "ready",
  orphaned: false,
  method: "password",
  scopes: [],
  config: { address, imap_host: "localhost" },
  account: { id: address, name: "Orders", email: address },
  created_at: 10,
  updated_at: 10,
};
const thread: Thread = {
  id: "thread",
  workspace_id: "desk",
  channel: "mail",
  connection_id: account.id,
  external_thread: "<first@example.invalid>",
  group_chat: false,
  state: "open",
  last_message_at: 10,
  unread: 3,
  created_at: 10,
  updated_at: 10,
};
const message: InboxMessage = {
  id: "selected",
  thread_id: thread.id,
  direction: "in",
  author: "sender",
  text: "Contents",
  subject: "Order 42",
  external_id: "7:9",
  attachments: [],
  sent_at: 9,
  received_at: 10,
  meta: { message_id: "selected@example.invalid" },
};
const target = mailTarget(thread, message, account)!;
const folder = { id: "Orders/&AMk-", path: ["Orders", "É"] };

describe("the review target", () => {
  it("ties an incoming message to its exact IMAP account and accepts a filed Inbox reference", () => {
    expect(target).toMatchObject({
      account: "Orders (desk@example.invalid)",
      connection: account.id,
      message: message.id,
      messageId: "<selected@example.invalid>",
      folder: null,
      subject: "Order 42",
    });
    expect(mailTarget({ ...thread, unread: 0 }, message, account)?.version).toBe(target.version);
    expect(mailTarget(thread, message, { ...account, updated_at: 11 })?.version).not.toBe(target.version);
    expect(mailTarget(thread, { ...message, external_id: "8:9" }, account)?.version).not.toBe(target.version);
  });

  it("refuses unsupported channels, accounts and message coordinates", () => {
    for (const unsupported of [
      { ...account, orphaned: true },
      { ...account, workspace_id: "other" },
      { ...account, id: "other" },
      { ...account, state: "removed" as const },
      { ...account, config: { address: "wrong@example.invalid" } },
    ])
      expect(mailTarget(thread, message, unsupported)).toBeUndefined();
    expect(mailTarget({ ...thread, channel: "gmail" }, message, account)).toBeUndefined();
    for (const unsupported of [
      { ...message, direction: "out" as const },
      { ...message, thread_id: "other" },
      { ...message, external_id: "0:9" },
      { ...message, external_id: "7:4294967296" },
      { ...message, external_id: "7:09" },
      { ...message, external_id: "provider_id" },
      { ...message, meta: { message_id: "<bad @example.invalid>" } },
    ])
      expect(mailTarget(thread, unsupported, account)).toBeUndefined();
  });

  it("recognizes a verified-format watched-folder reference for marking", () => {
    const external_id = "folder:" + "a".repeat(64) + ":3:8";
    const meta = {
      message_id: "<matching@example.invalid>",
      folder_ids: [folder.id],
      approval_mailbox: "filed",
    };
    const watched = { ...message, external_id, meta };
    expect(mailTarget(thread, watched, account)?.folder).toBe(folder.id);
    expect(
      mailTarget(thread, { ...watched, meta: { ...meta, approval_mailbox: undefined } }, account),
    ).toBeUndefined();
    expect(
      mailTarget(thread, { ...watched, meta: { ...meta, folder_ids: [folder.id, "Other"] } }, account),
    ).toBeUndefined();
  });
});

describe("mailbox tool contracts", () => {
  it("keeps the exact wire identifier as a destination and rejects ambiguous or mismatched lists", () => {
    const list = { connection_id: account.id, folders: [{ ...folder, name: "É" }] };
    expect(mailFolders(list, account.id)).toEqual([folder]);
    expect(mailFolders(list, "other")).toBeUndefined();
    expect(mailFolders({ ...list, folders: [] }, account.id)).toEqual([]);
    for (const folders of [
      [folder, folder],
      [{ id: "Inbox", path: ["Inbox"] }],
      [{ id: "Bad\nFolder", path: ["Bad"] }],
      [{ id: "   ", path: ["Bad"] }],
      [{ id: "Other", path: [17] }],
    ])
      expect(mailFolders({ ...list, folders }, account.id)).toBeUndefined();
  });

  it("issues one exact message and uses a stable key supplied by the read-status review", () => {
    expect(mailCall(target, { kind: "mark", read: false, key: "attempt" })).toEqual({
      name: "mail.mark_read",
      input: { connection_id: account.id, message_id: message.id, read: false, key: "attempt" },
    });
    expect(mailCall(target, { kind: "move", folder })).toEqual({
      name: "mail.move",
      input: { connection_id: account.id, message_ids: [message.id], destination: folder.id },
    });
  });

  it("requires matching provider proof and treats a receipt without a provider response as unproven", () => {
    const change = { kind: "move", folder } as const;
    const proof = {
      receipt_id: "rct_exact",
      moved: [{ message_id: message.id, external_id: "18:21" }],
      destination: folder.id,
    };
    expect(mailReceiptId(proof)).toBe("rct_exact");
    expect(mailProof(proof, message.id, change)).toBe(true);
    expect(
      mailProof({ ...proof, moved: [{ message_id: "wrong", external_id: "18:21" }] }, message.id, change),
    ).toBe(false);
    expect(mailProof({ ...proof, destination: folder.id.toLowerCase() }, message.id, change)).toBe(false);
    expect(mailProof({ ...proof, moved: [] }, message.id, change)).toBe(false);
    const mark = { kind: "mark", read: false, key: "mark" } as const;
    expect(mailProof({ message_id: message.id, read: false }, message.id, mark)).toBe(true);
    expect(mailProof({ message_id: message.id, read: true }, message.id, mark)).toBe(false);

    const receipt: Receipt = {
      id: "rct_exact",
      tool: "mail.move",
      state: "confirmed",
      key: "move",
      attempts: 1,
      summary: "Move",
      request: { connection_id: account.id, message_ids: [message.id, "second"], destination: folder.id },
      created_at: 10,
      updated_at: 12,
    };
    expect(receiptChange(receipt, target)).toMatchObject({ kind: "move", folder: { id: folder.id } });
    expect(receiptChange(receipt, { ...target, connection: "other" })).toBeUndefined();
    expect(receiptProvesChange(receipt, target, change)).toBe(false);
    const batch = { ...proof, moved: [...proof.moved, { message_id: "second", external_id: "18:22" }] };
    expect(receiptProvesChange({ ...receipt, response: batch }, target, change)).toBe(true);
  });

  it("distinguishes a stale target from an unresolved change already recorded by the server", () => {
    expect(mailFailure("conflict")).toBe("stale");
    expect(mailFailure("not_found")).toBe("stale");
    expect(mailFailure("conflict", "rct_prior")).toBe("uncertain");
    expect(mailFailure("uncertain")).toBe("uncertain");
    expect(mailFailure("timeout")).toBe("uncertain");
    expect(mailFailure("approval_required")).toBe("approval");
    expect(mailFailure("denied")).toBe("rejected");
  });
});

it("uses unresolved receipts to block another change and recovers only the matching flag attempt", () => {
  const change = { kind: "mark", read: false, key: "local-attempt" } as const;
  const notice = { kind: "uncertain", change } as const;
  const response = { message_id: target.message, read: false };
  const row: Receipt = {
    id: "rct_flag",
    tool: "mail.mark_read",
    key: "mail.mark_read:local-attempt",
    state: "uncertain",
    attempts: 1,
    summary: "Mark unread",
    request: { ...response, connection_id: target.connection },
    created_at: 10,
    updated_at: 10,
  };
  expect(blocksMailboxChange(mailActivity(target, [row]))).toBe(true);
  const confirmed = { ...row, state: "confirmed" as const, response };
  expect(mailActivity(target, [confirmed], notice)).toMatchObject({ kind: "confirmed" });
  expect(mailActivity(target, [{ ...confirmed, key: "mail.mark_read:other-attempt" }], notice)).toEqual(
    notice,
  );
  expect(
    mailActivity(target, [], { ...notice, receipt: row.id }, { ...confirmed, response: undefined }),
  ).toMatchObject({ kind: "recorded", receipt: row.id });
  expect(blocksMailboxChange(mailActivity(target, [confirmed], notice))).toBe(false);
});

it("reopens read status after a proven move using the current folder and reference", () => {
  const location = {
    connection_id: target.connection,
    message_id: target.message,
    folder: "Reviewed orders",
    reference: "a".repeat(64),
    external_id: "18:21",
  };
  const moved = mailLocation(target, location)!;
  expect(moved.folder).toBe("Reviewed orders");
  expect(moved.version).not.toBe(target.version);
  expect(mailLocation(target, { ...location, connection_id: "another" })).toBeUndefined();
  expect(mailLocation(target, { ...location, external_id: "18:4294967296" })).toBeUndefined();
  expect(mailCall(moved, { kind: "mark", read: true, key: "after-move" }).input).toMatchObject({
    reference: location.reference,
  });
  const receipt: Receipt = {
    id: "rct_move",
    tool: "mail.move",
    key: "move",
    state: "confirmed",
    attempts: 1,
    summary: "Move",
    request: { connection_id: target.connection, message_ids: [target.message], destination: folder.id },
    response: { destination: folder.id, moved: [{ message_id: target.message, external_id: "18:21" }] },
    created_at: 10,
    updated_at: 10,
  };
  const confirmed = mailActivity(moved, [receipt]);
  expect(blocksMailboxChange(confirmed, "mark", moved)).toBe(false);
  expect(blocksMailboxChange(confirmed, "move", moved)).toBe(true);
  const manual = mailActivity(moved, [{ ...receipt, response: undefined }]);
  expect(blocksMailboxChange(manual, "mark", moved)).toBe(true);
});
