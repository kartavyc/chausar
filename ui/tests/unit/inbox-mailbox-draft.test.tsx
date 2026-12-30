import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MailboxDraft } from "@/features/inbox/mailbox-draft";
import { t } from "@/i18n";
import { dispatch, Document } from "./fake-dom";

const call = vi.fn(),
  reopen = vi.fn();
let page: Document, root: Root;
vi.mock("@/engine", () => ({
  useCall: () => call,
  useHasAll: () => true,
  asError: (e: unknown) => e,
}));
vi.mock("@/kit", () => ({
  Dialog: ({ title, children, actions }: { title: string; children: ReactNode; actions: ReactNode }) => (
    <div>
      {title}
      {children}
      {actions}
    </div>
  ),
  Button: ({ children, onClick, disabled }: ComponentProps<"button">) => (
    <button onClick={onClick} disabled={disabled}>
      {children}
    </button>
  ),
  ErrorNote: () => <span>error</span>,
}));

const reply = { text: "Local edit", subject: "Quote", cc: ["copy@example.test"], parent: "one" };
const previous = { ...reply, text: "Mailbox words" };
const request = {
  thread_id: "t",
  connection_id: "a",
  mail_edit: "mail",
  reply_revision: "r",
  source: "one",
  from: "shop@example.test",
  to: "buyer@example.test",
  reply,
};
const read = { ...request, reply: null };
const shown = { folder: "Brouillons", previous, review: "v1" };
const show = (occupied = true, key = "one") =>
  act(async () => {
    root.render(
      <MailboxDraft
        latest="one"
        key={key}
        request={occupied ? request : read}
        hasFiles={occupied}
        occupied={occupied}
        disabled={false}
        reopen={reopen}
      />,
    );
  });
const button = (text: string) =>
  page.body.find((el) => el.tagName === "BUTTON" && el.textContent === t(text))[0];
const click = (text: string) =>
  act(async () => {
    const target = button(text)!;
    expect(target.getAttribute("disabled")).toBeNull();
    dispatch(page.body, target, "click");
  });

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("keeps autosave local and shows both letters and the file warning before a mailbox replacement", async () => {
  call
    .mockResolvedValueOnce(shown)
    .mockResolvedValueOnce({ ...shown, review: "v2" })
    .mockResolvedValueOnce({});
  await show();
  expect(call).not.toHaveBeenCalled();
  await click("Mailbox draft");
  expect(call.mock.calls[0]!.slice(0, 2)).toEqual(["inbox.mailbox_draft_review", read]);
  expect(button("Copy to reply")).toBeUndefined();
  await click("Review mailbox save");
  expect(call.mock.calls[1]!.slice(0, 2)).toEqual(["inbox.mailbox_draft_review", request]);
  for (const text of [
    reply.text,
    previous.text,
    "copy@example.test",
    "Brouillons",
    "Files will not be uploaded.",
  ])
    expect(page.body.textContent).toContain(text);
  await click("Replace mailbox draft");
  expect(call.mock.calls[2]!.slice(0, 2)).toEqual(["inbox.mailbox_draft_save", { request, review: "v2" }]);
  expect(page.body.textContent).toContain("Nothing sent.");
  expect(reopen).not.toHaveBeenCalled();
});

it("copies only on request and confirms remote discard separately", async () => {
  call.mockResolvedValue(shown);
  await show(false);
  await click("Mailbox draft");
  expect(reopen).not.toHaveBeenCalled();
  await click("Copy to reply");
  expect(reopen).toHaveBeenCalledWith(previous);
  await click("Mailbox draft");
  await click("Discard from mailbox");
  expect(call).toHaveBeenCalledTimes(2);
  await click("Discard mailbox draft");
  expect(call.mock.calls[2]!.slice(0, 2)).toEqual([
    "inbox.mailbox_draft_discard",
    { request: read, review: "v1" },
  ]);
  expect(reopen).toHaveBeenCalledTimes(1);
});

it("drops a late review when the editor changes and never retries a lost answer", async () => {
  const delayed = Promise.withResolvers<typeof shown>();
  call
    .mockReturnValueOnce(delayed.promise)
    .mockResolvedValueOnce(shown)
    .mockResolvedValueOnce(shown)
    .mockRejectedValueOnce(Error());
  await show(false);
  await click("Mailbox draft");
  await show(true, "edited");
  await act(async () => delayed.resolve(shown));
  expect(button("Copy to reply")).toBeUndefined();
  await click("Mailbox draft");
  await click("Review mailbox save");
  await click("Replace mailbox draft");
  expect(button("Replace mailbox draft")).toBeUndefined();
  expect(page.body.textContent).toContain("Check Drafts in your email app");
  expect(call).toHaveBeenCalledTimes(4);
  expect(reopen).not.toHaveBeenCalled();
});

it("keeps an earlier reply visible without putting its recipients into a later reply", async () => {
  call.mockResolvedValueOnce({ ...shown, previous: { ...previous, parent: "earlier" } });
  await show(false);
  await click("Mailbox draft");
  expect(button("Copy to reply")).toBeUndefined();
  expect(page.body.textContent).toContain("This draft replies to an earlier email.");
  expect(reopen).not.toHaveBeenCalled();
});

it("requires explicit confirmation for a first mailbox save and never sends the letter", async () => {
  call.mockResolvedValue({ ...shown, previous: null });
  await show();
  await click("Mailbox draft");
  expect(button("Discard from mailbox")).toBeUndefined();
  expect(button("Save to mailbox")).toBeUndefined();
  await click("Review mailbox save");
  expect(call.mock.calls.map(([op]) => op)).toEqual([
    "inbox.mailbox_draft_review",
    "inbox.mailbox_draft_review",
  ]);
  await click("Save to mailbox");
  expect(call.mock.calls.at(-1)!.slice(0, 2)).toEqual([
    "inbox.mailbox_draft_save",
    { request, review: "v1" },
  ]);
  expect(call).toHaveBeenCalledTimes(3);
  expect(reopen).not.toHaveBeenCalled();
});
