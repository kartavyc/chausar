import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MailboxDraft } from "@/features/inbox/mailbox-draft";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const original = prefs.get();
const call = vi.fn(),
  copyText = vi.fn(),
  reopen = vi.fn();
let page: Document, root: Root;
vi.mock("@/engine", () => ({
  useCall: () => call,
  useHasAll: () => true,
  asError: (e: unknown) => e,
}));
vi.mock("@/features/inbox/files", () => ({
  useSelection: (files: (typeof pin)[]) => makeSelection(files),
  FileList: ({ selection, review }: { selection: ReturnType<typeof makeSelection>; review: boolean }) =>
    selection.rows.map(({ pin }) => (
      <p key={pin.id}>
        {review && "Preview "}
        {pin.name} v{pin.version}
      </p>
    )),
}));
vi.mock("@/kit", () => ({
  bytes: (size: number) => size + " B",
  Dialog: ({
    title,
    about,
    children,
    actions,
  }: {
    title: string;
    about: string;
    children: ReactNode;
    actions: ReactNode;
  }) => (
    <div>
      {title}
      {about}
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

const pin = { id: "file", version: 3, name: "अप्रैल.txt", path: "Private/अप्रैल.txt", sha256: "a".repeat(64) };
function makeSelection(files: (typeof pin)[], blocked?: string) {
  return {
    enabled: true,
    blocked,
    full: undefined,
    why: () => undefined,
    rows: files.map((pin) => ({ pin, warning: blocked, size: 6, refresh: undefined })),
  };
}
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
  mail_recovery: { login: "a".repeat(64), local_id: "b".repeat(32), version: "local" },
  reply,
};
const read = { ...request, reply: null };
const shown = { folder: "Brouillons", previous, review: "v1" };
const show = (occupied = true, key = "one", files: (typeof pin)[] = [], blocked?: string) =>
  act(async () => {
    root.render(
      <MailboxDraft
        latest="one"
        key={key}
        request={occupied ? request : read}
        selection={makeSelection(files, blocked)}
        occupied={occupied}
        disabled={false}
        copyText={copyText}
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
  prefs.set(original);
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("keeps autosave local and shows both letters and the file warning before a mailbox replacement", async () => {
  call.mockResolvedValueOnce(shown).mockResolvedValueOnce({});
  await show(true, "one", [pin]);
  expect(call).not.toHaveBeenCalled();
  await click("Mailbox draft");
  const selected = { ...request, files: [pin] };
  expect(call).toHaveBeenCalledTimes(1);
  expect(call.mock.calls[0]!.slice(0, 2)).toEqual(["inbox.mailbox_draft_review", selected]);
  expect(button("Copy to reply")).toBeUndefined();
  for (const text of [
    reply.text,
    previous.text,
    "copy@example.test",
    "Brouillons",
    "Saving will copy these files to this mailbox. No email will be sent.",
    "Preview अप्रैल.txt v3",
  ])
    expect(page.body.textContent).toContain(text);
  await click("Replace mailbox draft");
  expect(call.mock.calls[1]!.slice(0, 2)).toEqual([
    "inbox.mailbox_draft_save",
    { request: selected, review: "v1" },
  ]);
  expect(page.body.textContent).toContain("Nothing sent.");
  expect(reopen).not.toHaveBeenCalled();
});

it("copies only on request and confirms remote discard separately", async () => {
  call.mockResolvedValue({
    ...shown,
    previous_files: [{ name: pin.name, size: 6, mime: "text/plain", pin }],
  });
  await show(false);
  await click("Mailbox draft");
  expect(reopen).not.toHaveBeenCalled();
  await click("Copy to reply");
  expect(reopen).toHaveBeenCalledWith(previous, [pin]);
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
  call.mockReturnValueOnce(delayed.promise).mockResolvedValueOnce(shown).mockRejectedValueOnce(Error());
  await show(false);
  await click("Mailbox draft");
  await show(true, "edited");
  await act(async () => delayed.resolve(shown));
  expect(button("Copy to reply")).toBeUndefined();
  await click("Mailbox draft");
  await click("Replace mailbox draft");
  expect(button("Replace mailbox draft")).toBeUndefined();
  expect(page.body.textContent).toContain("Check Drafts in your email app");
  expect(call).toHaveBeenCalledTimes(3);
  expect(reopen).not.toHaveBeenCalled();
});

it("keeps an earlier reply visible without putting its recipients into a later reply", async () => {
  call.mockResolvedValueOnce({ ...shown, previous: { ...previous, parent: "earlier" } });
  await show(false);
  await click("Mailbox draft");
  expect(button("Copy to reply")).toBeUndefined();
  expect(page.body.textContent).toContain("This draft replies to an earlier email.");
  await click("Copy text only");
  expect(copyText).toHaveBeenCalledWith(previous.text);
  expect(call).toHaveBeenCalledTimes(1);
  expect(reopen).not.toHaveBeenCalled();
});

it("requires explicit confirmation for a first mailbox save and never sends the letter", async () => {
  call.mockResolvedValue({ ...shown, previous: null });
  await show();
  await click("Mailbox draft");
  expect(button("Discard from mailbox")).toBeUndefined();
  expect(call.mock.calls.map(([op]) => op)).toEqual(["inbox.mailbox_draft_review"]);
  await click("Save to mailbox");
  expect(call.mock.calls.at(-1)!.slice(0, 2)).toEqual([
    "inbox.mailbox_draft_save",
    { request, review: "v1" },
  ]);
  expect(call).toHaveBeenCalledTimes(2);
  expect(reopen).not.toHaveBeenCalled();
});

it("blocks a changed file during review and never falls back to saving just text", async () => {
  call.mockResolvedValue(shown);
  await show(true, "one", [pin]);
  await click("Mailbox draft");
  await show(true, "one", [pin], "File changed");
  expect(button("Replace mailbox draft")!.getAttribute("disabled")).not.toBeNull();
  await click("Close");
  await click("Mailbox draft");
  expect(button("Replace mailbox draft")).toBeUndefined();
  expect(page.body.textContent).toContain("File changed");
  expect(call.mock.calls.at(-1)!.slice(0, 2)).toEqual(["inbox.mailbox_draft_review", read]);
});

it("keeps missing originals visible without copying an incomplete reply", async () => {
  call.mockResolvedValue({ ...shown, previous_files: [{ name: pin.name, size: 6, mime: "text/plain" }] });
  await show(false);
  await click("Mailbox draft");
  expect(page.body.textContent).toContain(pin.name);
  expect(page.body.textContent).toContain("Some original files are unavailable");
  expect(button("Copy to reply")).toBeUndefined();
  expect(button("Discard from mailbox")).toBeDefined();
  expect(page.body.textContent).toContain("The original draft stays unchanged.");
  await click("Copy text only");
  expect(copyText).toHaveBeenCalledWith(previous.text);
  expect(call).toHaveBeenCalledTimes(1);
  expect(reopen).not.toHaveBeenCalled();
});

it("offers a Hindi text handoff only into an empty editor and retires it on a mailbox switch", async () => {
  prefs.set({ ...original, language: "hi" });
  call.mockResolvedValue({ ...shown, previous_files: [{ name: pin.name, size: 6, mime: "text/plain" }] });
  await show(true);
  await click("Mailbox draft");
  expect(button("Copy text only")).toBeUndefined();
  await show(false, "empty");
  await click("Mailbox draft");
  expect(page.body.textContent).toContain("मूल ड्राफ़्ट वैसा ही रहेगा।");
  expect(button("Copy text only")).toBeDefined();
  await show(false, "other-mailbox");
  expect(button("Copy text only")).toBeUndefined();
  expect(page.body.textContent).not.toContain(previous.text);
  expect(copyText).not.toHaveBeenCalled();
  expect(reopen).not.toHaveBeenCalled();
  expect(call.mock.calls.map(([op]) => op)).toEqual([
    "inbox.mailbox_draft_review",
    "inbox.mailbox_draft_review",
  ]);
});

it("separates a discard from a pending replacement and shows when files would be removed", async () => {
  call
    .mockResolvedValueOnce({
      ...shown,
      previous_files: [{ name: pin.name, size: 6, mime: "text/plain", pin }],
    })
    .mockResolvedValueOnce({ ...shown, review: "discard-only" })
    .mockResolvedValueOnce({});
  await show();
  await click("Mailbox draft");
  expect(page.body.textContent).toContain("Replacing this draft will remove its attachments.");
  await click("Discard from mailbox");
  expect(call.mock.calls[1]!.slice(0, 2)).toEqual(["inbox.mailbox_draft_review", read]);
  expect(button("Replace mailbox draft")).toBeUndefined();
  await click("Discard mailbox draft");
  expect(call.mock.calls[2]!.slice(0, 2)).toEqual([
    "inbox.mailbox_draft_discard",
    { request: read, review: "discard-only" },
  ]);
});

it("explains the mailbox file copy and no delivery in Hindi before confirmation", async () => {
  prefs.set({ ...original, language: "hi" });
  call.mockResolvedValueOnce({ ...shown, previous: null });
  await show(true, "hi", [pin]);
  await click("Mailbox draft");
  expect(page.body.textContent).toContain("सहेजने पर ये फ़ाइलें इस मेलबॉक्स में कॉपी होंगी। कोई ईमेल नहीं भेजा जाएगा।");
  expect(page.body.textContent).toContain("मेलबॉक्स में सहेजें");
  expect(call).toHaveBeenCalledTimes(1);
  await click("Close");
  expect(call).toHaveBeenCalledTimes(1);
});

it("distinguishes matching, newer and unknown edits in Hindi without granting another save", async () => {
  prefs.set({ ...original, language: "hi" });
  call
    .mockResolvedValueOnce({ ...shown, previous: reply, comparison: "same" })
    .mockResolvedValueOnce({ ...shown, comparison: "local_newer" })
    .mockResolvedValueOnce({ ...shown, comparison: "unknown" })
    .mockRejectedValueOnce(Error());
  await show();
  await click("Mailbox draft");
  expect(page.body.textContent).toContain("सहेजने के लिए कोई बदलाव नहीं है।");
  expect(button("Replace mailbox draft")).toBeUndefined();
  expect(button("Discard from mailbox")).toBeDefined();
  await click("Close");
  await click("Mailbox draft");
  expect(page.body.textContent).toContain("इस कंप्यूटर पर आपका जवाब मेलबॉक्स के ड्राफ़्ट से नया है।");
  await click("Close");
  await click("Mailbox draft");
  expect(page.body.textContent).toContain("दोनों ड्राफ़्ट अलग हैं। पता नहीं चल पाया कि कौन सा संस्करण नया है।");
  await click("Close");
  await click("Mailbox draft");
  expect(page.body.textContent).toContain("भेजने से पहले पाने वालों और फ़ाइलों की जाँच करें।");
  expect(page.body.textContent).toContain(reply.text);
  expect(page.body.textContent).not.toContain(previous.text);
  expect(button("Discard from mailbox")).toBeUndefined();
  expect(button("Replace mailbox draft")).toBeUndefined();
  expect(call.mock.calls.map(([op]) => op)).toEqual(Array(4).fill("inbox.mailbox_draft_review"));
});
