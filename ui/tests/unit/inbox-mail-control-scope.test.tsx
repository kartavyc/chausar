import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Connection, InboxMessage, OpName, PhoneMediaReview, PhoneMediaTurn } from "@/contracts";
import { asError, EngineError } from "@/engine/client";
import { MailFolderManager } from "@/features/connections/mail-folder-management";
import { MailFiling } from "@/features/inbox/mail-filing";
import { MailAttachments } from "@/features/inbox/mail-attachments";
import { PhoneMediaEntry } from "@/features/inbox/phone-media";
import { dispatch, Document } from "./fake-dom";

const calls = { one: vi.fn(), two: vi.fn() };
const missing = new Set<OpName>();
let workspace: keyof typeof calls;
let changeName: ((value: string) => void) | undefined;
let root: Root;
let page: Document;
vi.mock("@/engine", () => ({
  asError,
  EngineError,
  useCall: () => calls[workspace],
  useHasAll: (ops: OpName[]) => ops.every((op) => !missing.has(op)),
  useOp: (op: string) => {
    if (op === "connections.mail_rules")
      return {
        data: { revision: "r1", rules: [{ sender: "@shop.test", destination: "Quotes" }] },
        refetch: vi.fn(),
      };
    if (op === "connections.mail_folders")
      return { data: [{ id: "Orders", path: ["Orders"] }], refetch: vi.fn() };
    return { data: true };
  },
  useWorkspace: () => ({ id: workspace }),
}));
vi.mock("@/shell/layout", () => ({ useNarrow: () => true }));
vi.mock("@/shell/role", () => ({ useOwner: () => true }));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: vi.fn() }));
vi.mock("@/kit", () => ({
  Button: ({
    children,
    onClick,
    disabled,
    busy,
    "aria-label": label,
  }: ComponentProps<"button"> & {
    busy?: boolean;
  }) => (
    <button onClick={onClick} disabled={disabled || busy} aria-label={label}>
      {children}
    </button>
  ),
  IconButton: ({ label, onClick }: { label: string; onClick: () => void }) => (
    <button aria-label={label} onClick={onClick} />
  ),
  Checkbox: ({ label, onChange }: { label: string; onChange: (checked: boolean) => void }) => (
    <button onClick={() => onChange(true)}>{label}</button>
  ),
  Dialog: ({
    title,
    children,
    actions,
    onOpenChange,
  }: {
    title: string;
    children: ReactNode;
    actions?: ReactNode;
    onOpenChange: (open: boolean) => void;
  }) => (
    <section aria-label={title}>
      <button onClick={() => onOpenChange(false)}>Dismiss dialog</button>
      {children}
      {actions}
    </section>
  ),
  ErrorNote: ({ error }: { error: EngineError }) => <p>{error.message}</p>,
  Facts: ({ rows }: { rows: [string, ReactNode][] }) => <div>{rows.map(([, value]) => value)}</div>,
  Field: ({ children }: { children: ReactNode }) => children,
  Input: ({ onChange }: { onChange: (event: { target: { value: string } }) => void }) => {
    changeName = (value) => onChange({ target: { value } });
    return null;
  },
  Load: ({ query, children }: { query: { data: boolean }; children: (supported: boolean) => ReactNode }) =>
    children(query.data),
  Select: ({
    options,
    onChange,
    disabled,
  }: {
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
    disabled: boolean;
  }) =>
    options.map((option) => (
      <button
        key={option.value}
        aria-label={`Select ${option.value}`}
        disabled={disabled}
        onClick={() => onChange(option.value)}
      >
        {option.label}
      </button>
    )),
}));

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  workspace = "one";
  changeName = undefined;
  missing.clear();
  for (const call of Object.values(calls)) call.mockReset().mockResolvedValue({});
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const show = (view: ReactNode) => act(() => root.render(view));
const button = (label: string) =>
  page.body.find(
    (element) =>
      element.tagName === "BUTTON" && (element.getAttribute("aria-label") ?? element.textContent) === label,
  )[0];
async function click(label: string, times = 1) {
  const target = button(label);
  if (!target || target.getAttribute("disabled") !== null) throw new Error(`No enabled button: ${label}`);
  await act(() => {
    for (let n = 0; n < times; n++) dispatch(page.body, target, "click");
  });
}

const telephone = "Two-way call test";
const lookup = "Look up downloadable attachments";
const manager = "Manage mailbox folders";
const folderReview = "Review folder change";

const phoneReview: PhoneMediaReview = {
  call: { transport: "loopback", line_id: "loopback", call_id: "call-one" },
  from: "+12025550102",
  to: "+12025550101",
  duration_ms: 60_000,
  exchanges: 2,
};
const phoneTurn: PhoneMediaTurn = {
  sequence: 1,
  caller: "ask_about_repair",
  assistant: "offer_repair_time",
  active: true,
};
const agree = "I agree to two-way test audio and a private transcript for this call.";
const start = "Approve and start test call";

const message: Pick<InboxMessage, "id" | "meta" | "attachments" | "external_id"> = {
  id: "message",
  meta: { approval_mailbox: "synthetic-mailbox", message_id: "<message@example.test>" },
  external_id: "42:10",
  attachments: [{ name: "plan.pdf", mime: "application/pdf", size: 20 }],
};
const choice = { section: "2", name: "plan.pdf", reference: "first", available: true };
const attachment = (shown = message) => <MailAttachments threadId="thread" message={shown} />;

const mailbox: Connection = {
  id: "connection",
  workspace_id: "one",
  connector: "mail",
  label: "Synthetic mail",
  account: { id: "account", name: "Example", email: "mailbox@example.test" },
  method: "password",
  state: "ready",
  scopes: [],
  config: {},
  orphaned: false,
  created_at: 1,
  updated_at: 1,
};
const change = { kind: "create", parent: null, name: "Plans" };
const reviewed = { destination: "Plans", seen: "a".repeat(64) };
const target = { connection_id: "connection", account_id: "account" };
const catalog = [
  { id: "Prior", path: ["Prior"], can_create_inside: true, can_rename: true, can_delete: true },
];

it("shows the controls only when the engine advertises every required operation", async () => {
  const controls = () => (
    <>
      <PhoneMediaEntry />
      {attachment()}
      <MailFolderManager account={mailbox} />
    </>
  );
  missing.add("phone.media_turn");
  missing.add("inbox.download_mail_attachment");
  missing.add("connections.mail_folder_change");
  await show(controls());
  for (const label of [telephone, lookup, manager]) expect(button(label)).toBeUndefined();
  missing.clear();
  await show(controls());
  for (const label of [telephone, lookup, manager]) expect(button(label)).toBeDefined();
  expect(calls.one).not.toHaveBeenCalled();
});

it("releases a late phone review in its original workspace and leaves the other dialog closed", async () => {
  const review = Promise.withResolvers<PhoneMediaReview>();
  calls.one.mockReturnValueOnce(review.promise);
  await show(<PhoneMediaEntry />);
  await click(telephone);
  await click("Review test call");
  expect(calls.one).toHaveBeenCalledWith("phone.media_review", { transport: "loopback" });
  workspace = "two";
  await show(<PhoneMediaEntry />);
  await act(() => review.resolve(phoneReview));
  expect(calls.one).toHaveBeenLastCalledWith("phone.media_stop", phoneReview.call);
  expect(calls.two).not.toHaveBeenCalled();
  workspace = "one";
  await show(<PhoneMediaEntry />);
  expect(button("Dismiss dialog")).toBeUndefined();
  expect(page.body.textContent).not.toContain(phoneReview.from);
});

it("times out a pending start and finishes a close through the same stop request", async () => {
  vi.useFakeTimers({ toFake: ["performance", "setTimeout", "clearTimeout"] });
  const started = Promise.withResolvers<object>();
  const stopped = Promise.withResolvers<object>();
  calls.one
    .mockResolvedValueOnce(phoneReview)
    .mockReturnValueOnce(started.promise)
    .mockReturnValueOnce(stopped.promise);
  await show(<PhoneMediaEntry />);
  await click(telephone);
  await click("Review test call");
  await click(agree);
  await click(start);
  const startSignal = calls.one.mock.calls[1]?.[2];
  await act(() => vi.advanceTimersByTimeAsync(phoneReview.duration_ms));
  expect(startSignal.aborted).toBe(true);
  expect(calls.one).toHaveBeenLastCalledWith("phone.media_stop", phoneReview.call, expect.any(AbortSignal));
  await click("Dismiss dialog", 2);
  expect(calls.one).toHaveBeenCalledTimes(3);
  await act(() => started.resolve({}));
  expect(page.body.textContent).not.toContain("Test call active");
  await act(() => stopped.resolve({}));
  expect(button("Dismiss dialog")).toBeUndefined();
});

it("cancels an audio exchange and clears the transcript when the owner leaves its workspace", async () => {
  const reply = Promise.withResolvers<PhoneMediaTurn>();
  calls.one
    .mockResolvedValueOnce(phoneReview)
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(phoneTurn)
    .mockReturnValueOnce(reply.promise);
  await show(<PhoneMediaEntry />);
  await click(telephone);
  await click("Review test call");
  await click(agree);
  await click(start);
  await click("Exchange audio");
  expect(page.body.textContent).toContain("Private test transcript");
  await click("Exchange audio");
  const signal = calls.one.mock.calls[3]?.[2];
  workspace = "two";
  await show(<PhoneMediaEntry />);
  expect(signal.aborted).toBe(true);
  expect(calls.one).toHaveBeenLastCalledWith("phone.media_stop", phoneReview.call);
  await act(() => reply.resolve({ ...phoneTurn, sequence: 2, active: false }));
  expect(page.body.textContent).not.toContain("Private test transcript");
  expect(calls.two).not.toHaveBeenCalled();
});

it("hides the transcript and prevents replay when the engine cannot confirm an exchange", async () => {
  calls.one
    .mockResolvedValueOnce(phoneReview)
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(phoneTurn)
    .mockRejectedValueOnce(new EngineError({ code: "timeout", message: "The exchange timed out." }));
  await show(<PhoneMediaEntry />);
  await click(telephone);
  await click("Review test call");
  await click(agree);
  await click(start);
  await click("Exchange audio");
  await click("Exchange audio");
  expect(page.body.textContent).toContain("The exchange timed out.");
  expect(page.body.textContent).not.toContain("Private test transcript");
  expect(button("Exchange audio")?.getAttribute("disabled")).not.toBeNull();
  await click("Stop");
  expect(page.body.textContent).toContain("Test call stopped. Transcript cleared.");
});

it("aborts a pending attachment lookup when the message changes and ignores the old list", async () => {
  const list = Promise.withResolvers<(typeof choice)[]>();
  calls.one.mockReturnValueOnce(list.promise);
  await show(attachment());
  await click(lookup);
  const signal = calls.one.mock.calls[0]?.[2];
  await show(attachment({ ...message, id: "next-message" }));
  expect(signal.aborted).toBe(true);
  await act(() => list.resolve([choice]));
  expect(page.body.textContent).not.toContain(choice.name);
  calls.one.mockResolvedValueOnce([]);
  await click(lookup);
  expect(calls.one).toHaveBeenLastCalledWith(
    "inbox.mail_attachments",
    { thread_id: "thread", message_id: "next-message" },
    expect.any(AbortSignal),
  );
});

it("cancels an attachment download at the workspace boundary even when both message IDs match", async () => {
  const file = Promise.withResolvers<object>();
  const makeUrl = vi.spyOn(URL, "createObjectURL");
  calls.one.mockResolvedValueOnce([choice]).mockReturnValueOnce(file.promise);
  await show(attachment());
  await click(lookup);
  await click("Download plan.pdf, MIME part 2");
  const signal = calls.one.mock.calls[1]?.[2];
  workspace = "two";
  await show(attachment());
  expect(signal.aborted).toBe(true);
  await act(() => file.resolve({ ...choice, base64: btoa("local fixture") }));
  expect(makeUrl).not.toHaveBeenCalled();
  expect(page.body.textContent).not.toContain(choice.name);
  expect(button(lookup)?.getAttribute("disabled")).toBeNull();
});

it("drops attachment choices when the engine rejects a stale MIME reference", async () => {
  calls.one
    .mockResolvedValueOnce([choice])
    .mockRejectedValueOnce(new EngineError({ code: "conflict", message: "Lookup needed." }));
  await show(attachment());
  await click(lookup);
  await click("Download plan.pdf, MIME part 2");
  expect(button("Download plan.pdf, MIME part 2")).toBeUndefined();
  expect(page.body.textContent).toContain("Lookup needed.");
});

it("aborts a folder catalog when the dialog closes and ignores a reply after reopening", async () => {
  const list = Promise.withResolvers<typeof catalog>();
  calls.one.mockReturnValueOnce(list.promise);
  await show(<MailFolderManager account={mailbox} />);
  await click(manager);
  await click("Load folders");
  const signal = calls.one.mock.calls[0]?.[2];
  await click("Dismiss dialog");
  expect(signal.aborted).toBe(true);
  await click(manager);
  await act(() => list.resolve(catalog));
  expect(button("Load folders")).toBeDefined();
  expect(button("Refresh folders")).toBeUndefined();
});

it("discards a pending folder review when the connected mailbox revision changes", async () => {
  const review = Promise.withResolvers<typeof reviewed>();
  calls.one.mockResolvedValueOnce(catalog).mockReturnValueOnce(review.promise);
  await show(<MailFolderManager account={mailbox} />);
  await click(manager);
  await click("Load folders");
  await act(() => changeName!("Plans"));
  await click(folderReview);
  const signal = calls.one.mock.calls[1]?.[2];
  await show(<MailFolderManager account={{ ...mailbox, updated_at: 2 }} />);
  expect(signal.aborted).toBe(true);
  await act(() => review.resolve(reviewed));
  expect(button("Dismiss dialog")).toBeUndefined();
  await click(manager);
  expect(button("Create folder")).toBeUndefined();
  expect(button("Load folders")).toBeDefined();
});

it("sends a reviewed folder change once and suppresses the result and refresh after a workspace switch", async () => {
  const applied = Promise.withResolvers<object>();
  calls.one
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(reviewed)
    .mockReturnValueOnce(applied.promise);
  await show(<MailFolderManager account={mailbox} />);
  await click(manager);
  await click("Load folders");
  await act(() => changeName!("Plans"));
  await click(folderReview);
  expect(calls.one).toHaveBeenLastCalledWith(
    "connections.mail_folder_review",
    { ...target, change },
    expect.any(AbortSignal),
  );
  await click("Create folder", 2);
  expect(calls.one).toHaveBeenCalledTimes(3);
  expect(calls.one).toHaveBeenLastCalledWith(
    "connections.mail_folder_change",
    { ...target, change, review: reviewed, key: expect.any(String) },
    expect.any(AbortSignal),
  );
  const signal = calls.one.mock.calls[2]?.[2];
  await click("Dismiss dialog");
  expect(signal.aborted).toBe(false);
  workspace = "two";
  await show(<MailFolderManager account={{ ...mailbox, workspace_id: "two" }} />);
  expect(signal.aborted).toBe(true);
  await click(manager);
  await act(() => applied.resolve({ destination: "Plans", receipt_id: "old-receipt" }));
  expect(button("View receipt")).toBeUndefined();
  expect(button("Load folders")).toBeDefined();
  expect(calls.one).toHaveBeenCalledTimes(3);
  expect(calls.two).not.toHaveBeenCalled();
});

it("requires a fresh catalog after a stale folder change while still showing its receipt", async () => {
  calls.one
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(reviewed)
    .mockRejectedValueOnce(
      new EngineError({ code: "conflict", message: "The mailbox changed.", data: { receipt_id: "receipt" } }),
    );
  await show(<MailFolderManager account={mailbox} />);
  await click(manager);
  await click("Load folders");
  await act(() => changeName!("Plans"));
  await click(folderReview);
  await click("Create folder");
  expect(button("Create folder")).toBeUndefined();
  expect(button("Refresh folders")).toBeUndefined();
  expect(button("Load folders")).toBeDefined();
  expect(button(folderReview)?.getAttribute("disabled")).not.toBeNull();
  expect(button("View receipt")).toBeDefined();
});

it("shows a confirmed folder change and allows closing while its catalog refresh is pending", async () => {
  const refresh = Promise.withResolvers<typeof catalog>();
  calls.one
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(reviewed)
    .mockResolvedValueOnce({ destination: "Plans", receipt_id: "confirmed-receipt" })
    .mockReturnValueOnce(refresh.promise);
  await show(<MailFolderManager account={mailbox} />);
  await click(manager);
  await click("Load folders");
  await act(() => changeName!("Plans"));
  await click(folderReview);
  await click("Create folder");
  expect(page.body.textContent).toContain("The mail server confirmed the folder change. Plans");
  expect(calls.one).toHaveBeenLastCalledWith(
    "connections.mail_folder_catalog",
    target,
    expect.any(AbortSignal),
  );
  const signal = calls.one.mock.calls[3]?.[2];
  await click("Dismiss dialog");
  expect(signal.aborted).toBe(true);
  await act(() => refresh.resolve(catalog));
  expect(button("View receipt")).toBeUndefined();
  expect(calls.one).toHaveBeenCalledTimes(4);
});

const deleteChoice = { kind: "delete", folder: "Prior" };
const deleteReview = { source: "Prior", destination: null, seen: "b".repeat(64) };

it("requires confirmation for one exact folder deletion and refreshes the chosen mailbox on success", async () => {
  const applied = Promise.withResolvers<object>();
  const protectedFolder = { ...catalog[0], id: "Inbox", can_delete: false };
  calls.one
    .mockResolvedValueOnce([...catalog, protectedFolder])
    .mockResolvedValueOnce(deleteReview)
    .mockReturnValueOnce(applied.promise)
    .mockResolvedValueOnce([protectedFolder]);
  await show(<MailFolderManager account={mailbox} />);
  await click(manager);
  await click("Load folders");
  await click("Select delete");
  expect(button("Select Inbox")).toBeUndefined();
  expect(button("Delete folder")).toBeUndefined();
  await click("Select Prior");
  await click(folderReview);
  expect(calls.one).toHaveBeenLastCalledWith(
    "connections.mail_folder_review",
    { ...target, change: deleteChoice },
    expect.any(AbortSignal),
  );
  expect(page.body.textContent).toContain("mailbox@example.test");
  expect(page.body.textContent).toContain("Prior");
  expect(page.body.textContent).toContain("This permanently deletes the folder from this mailbox.");
  expect(calls.one).toHaveBeenCalledTimes(2);
  await click("Delete folder", 2);
  expect(calls.one).toHaveBeenCalledTimes(3);
  expect(calls.one).toHaveBeenLastCalledWith(
    "connections.mail_folder_change",
    { ...target, change: deleteChoice, review: deleteReview, key: expect.any(String) },
    expect.any(AbortSignal),
  );
  await act(() => applied.resolve({ source: "Prior", destination: null, receipt_id: "delete-receipt" }));
  expect(calls.one).toHaveBeenLastCalledWith(
    "connections.mail_folder_catalog",
    target,
    expect.any(AbortSignal),
  );
  expect(page.body.textContent).toContain("The mail server confirmed the folder was deleted. Prior");
  expect(button("Select Prior")).toBeUndefined();
  expect(button("View receipt")).toBeDefined();
});

it("keeps an uncertain deletion receipt after a read-only folder refresh", async () => {
  calls.one
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(deleteReview)
    .mockRejectedValueOnce(
      new EngineError({
        code: "uncertain",
        message: "Check the original mailbox.",
        data: { receipt_id: "lost" },
      }),
    )
    .mockResolvedValueOnce([]);
  await show(<MailFolderManager account={mailbox} />);
  await click(manager);
  await click("Load folders");
  await click("Select delete");
  await click("Select Prior");
  await click(folderReview);
  await click("Delete folder");
  expect(page.body.textContent).toContain("Check the original mailbox.");
  expect(page.body.textContent).not.toContain("The mail server confirmed");
  expect(button("Delete folder")).toBeUndefined();
  await click("Load folders");
  expect(calls.one).toHaveBeenCalledTimes(4);
  expect(calls.one).toHaveBeenLastCalledWith(
    "connections.mail_folder_catalog",
    target,
    expect.any(AbortSignal),
  );
  expect(button("View receipt")).toBeDefined();
});

it("reviews an exact mailbox and destination before enabling a filing rule", async () => {
  await show(<MailFiling account={mailbox} />);
  await click("Email filing rules");
  await act(() => changeName!("pat@shop.test"));
  await click("Select Orders");
  calls.one.mockResolvedValueOnce({ sender: "pat@shop.test", destination: "Orders", review: "bound" });
  await click("Review filing rule", 2);
  const change = {
    connection_id: mailbox.id,
    account_id: "account",
    sender: "pat@shop.test",
    destination: "Orders",
    revision: "r1",
  };
  expect(calls.one).toHaveBeenCalledTimes(1);
  expect(calls.one.mock.calls[0]?.slice(0, 2)).toEqual(["connections.mail_rule_review", change]);
  await click("Save rule", 2);
  expect(calls.one).toHaveBeenCalledTimes(2);
  expect(calls.one.mock.calls[1]?.slice(0, 2)).toEqual([
    "connections.mail_rule_apply",
    { change, review: "bound" },
  ]);
});

it("drops the filing review when a mailbox changes and hides it on older engines", async () => {
  await show(<MailFiling account={mailbox} />);
  await click("Email filing rules");
  calls.one.mockResolvedValueOnce({
    sender: "@shop.test",
    previous: "Quotes",
    destination: null,
    review: "stop",
  });
  await click("Stop");
  expect(button("Stop filing rule")).toBeDefined();
  await show(<MailFiling account={{ ...mailbox, updated_at: 2 }} />);
  expect(button("Stop filing rule")).toBeUndefined();
  missing.add("connections.mail_rule_apply");
  await show(<MailFiling account={mailbox} />);
  expect(button("Email filing rules")).toBeUndefined();
  expect(calls.one).toHaveBeenCalledTimes(1);
});

it("retires a pending attachment preview on reconnect, even with the same address and message", async () => {
  const pending = Promise.withResolvers<object>();
  const text = { ...choice, name: "price.txt" };
  calls.one.mockResolvedValueOnce([text]).mockReturnValueOnce(pending.promise);
  const open = (version: string) =>
    show(
      <MailAttachments message={message} threadId="thread" version={version} account="shop@example.test" />,
    );
  await open("first");
  await click(lookup);
  await click("Preview price.txt, MIME part 2");
  const signal = calls.one.mock.calls[1]?.[2];
  await open("second");
  expect(signal.aborted).toBe(true);
  await act(() => pending.resolve({ ...text, base64: btoa("Private cost") }));
  expect(page.body.textContent).not.toContain("Private cost");
  expect(button("Dismiss dialog")).toBeUndefined();
  expect(button("Preview price.txt, MIME part 2")).toBeUndefined();
});
