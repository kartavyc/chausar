import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { InboxMessage, ThreadView } from "@/contracts";
import { EngineError } from "@/engine/client";
import { Composer } from "@/features/inbox/composer";
import { deliveryReview } from "@/features/inbox/delivery";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const send = vi.fn();
const save = vi.fn();
let mayDraft = false;
const put = vi.fn();
const refresh = vi.fn();
const original = prefs.get();
let root: Root;
let page: Document;
let error: EngineError | undefined;
const draft: InboxMessage = {
  id: "reply",
  thread_id: "booking",
  direction: "out",
  author: "owner",
  text: "Shall we meet at eleven?",
  subject: "Friday appointment",
  delivery: "draft",
  meta: { reply_route: "office-to-meera", reply_revision: "first" },
  attachments: [],
  received_at: 1,
  sent_at: 1,
};
const view = {
  thread: { id: "booking", channel: "gmail", connection_id: "office" },
  messages: [draft],
  reply_revision: "first",
} as ThreadView;
vi.mock("@/engine", () => ({
  useAction: (name: string) =>
    name === "inbox.send"
      ? {
          mutate: send,
          error,
          variables: error && { text: draft.text, key: "attempt" },
        }
      : name === "inbox.draft"
        ? { mutate: save }
        : {},
}));
vi.mock("@/shell/role", () => ({ useMay: (op: string) => op === "inbox.draft" && mayDraft }));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: vi.fn() }));
vi.mock("@/features/chat/voice", () => ({ canRecord: false }));
vi.mock("@/features/chat/talk", () => ({ useVoice: () => ({}) }));
vi.mock("@/features/inbox/suggest", () => ({ Suggest: () => null }));
vi.mock("@/features/inbox/library", () => ({ SavedReplies: () => null }));
vi.mock("@/features/chat/workspace-context", () => ({}));
vi.mock("@/features/inbox/files", async (load) => ({
  ...(await load<typeof import("@/features/inbox/files")>()),
  useSelection: () => ({ rows: [] }),
  Attach: () => null,
}));
vi.mock("@/kit", () => ({
  Button: ({
    children,
    onClick,
    disabled,
    why,
    busy,
  }: ComponentProps<"button"> & { why?: string; busy?: boolean }) => (
    <button disabled={disabled || !!why || busy} onClick={onClick}>
      {children}
    </button>
  ),
  List: ({ children }: { children: ReactNode }) => <ul>{children}</ul>,
  Dialog: ({ children }: { children: ReactNode }) => <section>{children}</section>,
  Facts: ({ rows }: { rows: [string, ReactNode][] }) => (
    <dl>
      {rows.map(([k, v]) => (
        <dd key={k}>{v}</dd>
      ))}
    </dl>
  ),
  Field: () => null,
  Input: () => null,
  Textarea: () => null,
}));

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
  error = undefined;
  mayDraft = false;
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});
const show = (overrides: Partial<ComponentProps<typeof Composer>> = {}) =>
  act(() =>
    root.render(
      <Composer
        view={view}
        thread="booking"
        scope="one"
        saved={[draft]}
        drafts={{}}
        sender="office@example.test"
        recipient="meera@example.test"
        route="office-to-meera"
        append={vi.fn()}
        put={put}
        clear={vi.fn()}
        refresh={refresh}
        {...overrides}
      />,
    ),
  );
const button = (label: string) =>
  page.body.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
async function click(label: string) {
  const target = button(label);
  if (!target || target.getAttribute("disabled") !== null) throw Error(label);
  await act(() => void dispatch(page.body, target, "click"));
}
const local = { one: { text: draft.text, key: "local" } };
it("reviews the full destination and exact words before one explicit draft send", async () => {
  await show();
  expect(button("Send this reply")).toBeUndefined();
  await click("Review draft");
  const review = page.body.find((el) => el.tagName === "SECTION")[0]!;
  for (const word of [
    "Gmail",
    "office@example.test",
    "meera@example.test",
    draft.subject!,
    draft.text,
    "No attachments",
  ])
    expect(review.textContent).toContain(word);
  expect(send).not.toHaveBeenCalled();
  await click("Send this reply");
  expect(send).toHaveBeenCalledOnce();
  expect(send.mock.calls[0]![0]).toEqual({
    thread_id: "booking",
    draft_id: "reply",
    key: "draft:reply",
    route: "office-to-meera",
    text: draft.text,
    subject: draft.subject,
    reply_revision: "first",
  });
  expect(put).not.toHaveBeenCalled();
});
it.each([
  { sender: "other@example.test" },
  { recipient: "asha@example.test" },
  { route: "other-route" },
  { view: { ...view, reply_revision: "later" } },
  { saved: [{ ...draft, text: "Changed after review" }] },
])("withdraws send when the reviewed decision changes (%#)", async (change) => {
  await show();
  await click("Review draft");
  await show(change);
  expect(page.body.textContent).toContain("The conversation changed");
  expect(button("Send this reply")).toBeUndefined();
  expect(send).not.toHaveBeenCalled();
});
it("lets the owner edit a copy in Hindi but never replaces an occupied reply", async () => {
  prefs.set({ ...original, language: "hi" });
  await show({ drafts: local });
  await click("मसौदा देखें");
  expect(button("कॉपी में बदलाव करें")?.getAttribute("disabled")).toBe("");
  await show();
  await click("कॉपी में बदलाव करें");
  expect(put).toHaveBeenCalledWith(
    "one",
    expect.objectContaining({ text: draft.text, subject: draft.subject, revision: "first" }),
  );
  expect(send).not.toHaveBeenCalled();
});
it("blocks repeating an uncertain attachment message from both an editor and a saved draft", async () => {
  const prior = {
    ...draft,
    id: "earlier",
    delivery: "uncertain" as const,
    attachments: [{ name: "leaflet.pdf", size: 7, mime: "application/pdf" }],
  };
  await show({ drafts: local, view: { ...view, messages: [prior, draft] } });
  expect(button("Send new reply")?.getAttribute("disabled")).toBe("");
  await click("Review draft");
  expect(button("Send this reply")).toBeUndefined();
  expect(page.body.textContent).toContain("Check Sent before repeating it");
  expect(send).not.toHaveBeenCalled();
});
it("offers refresh after a missing acknowledgement without dispatching another request", async () => {
  error = new EngineError({ code: "timeout", message: "No response", data: { receipt_id: "attempt-2" } });
  await show({ drafts: local });
  expect(button("Send new reply")?.getAttribute("disabled")).toBe("");
  await click("Refresh conversation");
  expect(refresh).toHaveBeenCalledOnce();
  expect(send).not.toHaveBeenCalled();
  const prior = { ...draft, delivery: "sent" as const, receipt_id: "attempt-1" };
  const input = { key: "key", text: draft.text };
  expect(deliveryReview([prior], input, undefined, error).missing).toBe(true);
  expect(deliveryReview([{ ...prior, receipt_id: "attempt-2" }], input, undefined, error).uncertain).toBe(
    false,
  );
});

it("preserves reviewed file versions when editing, and offers only the words of a legacy upload", async () => {
  const file = {
    id: "estimate",
    name: "estimate.pdf",
    path: "work/estimate.pdf",
    version: 3,
    sha256: "b".repeat(64),
  };
  const saved = {
    ...draft,
    meta: { ...(draft.meta as object), files: [file.id], expect: [file], file_review: "bound" },
  };
  await show({ saved: [saved] });
  await click("Review files");
  await click("Edit a copy");
  expect(put).toHaveBeenCalledWith(
    "one",
    expect.objectContaining({ files: [file], subject: draft.subject, revision: "first" }),
  );
  await show({ saved: [{ ...draft, meta: { ...(draft.meta as object), files: [file.id] } }] });
  await click("Review files");
  expect(button("Send with files")).toBeUndefined();
  expect(button("Edit a copy")).toBeUndefined();
  await click("Copy text only");
  expect(put).toHaveBeenLastCalledWith(
    "one",
    expect.objectContaining({ files: undefined, subject: undefined, text: draft.text }),
  );
  expect(send).not.toHaveBeenCalled();
});
it("keeps an uncertain Slack reply blocked after reopening and allows different words", async () => {
  const prior = { ...draft, delivery: "uncertain" as const };
  const slack = { ...view, thread: { ...view.thread, channel: "slack" }, messages: [prior] };
  await show({ drafts: local, view: slack, saved: [] });
  expect(button("Send new reply")?.getAttribute("disabled")).toBe("");
  expect(page.body.textContent).toContain("Check the original conversation");
  await show({ view: slack, saved: [], drafts: { one: { text: "A different reply", key: "other" } } });
  expect(button("Send new reply")?.getAttribute("disabled")).toBeNull();
  expect(send).not.toHaveBeenCalled();
});

it("reviews Cc in Hindi, cancels, and withdraws a stale decision before a send", async () => {
  prefs.set({ ...original, language: "hi" });
  const letter = (address: string) => ({
    ...draft,
    id: "msg_cc_1",
    meta: {
      ...(draft.meta as object),
      owner_cc: { addresses: address, mailbox_updated_at: 42 },
      cc_review: "saved",
      sending_account_id: "office@example.test",
    },
  });
  const inbox = { ...view, thread: { ...view.thread, channel: "mail" } };
  const showLetter = (cc: string) => show({ view: inbox, saved: [letter(cc)] });
  await showLetter("copy@example.test");
  await click("मसौदा देखें");
  expect(page.body.textContent).toContain("copy@example.test");
  await click("रद्द करें");
  expect(send).not.toHaveBeenCalled();
  await click("मसौदा देखें");
  await showLetter("changed@example.test");
  expect(button("प्रतिलिपि (Cc) के साथ ईमेल भेजें")).toBeUndefined();
  expect(send).not.toHaveBeenCalled();
  await showLetter("copy@example.test");
  await click("प्रतिलिपि (Cc) के साथ ईमेल भेजें");
  expect(send).toHaveBeenCalledOnce();
  expect(send.mock.calls[0]![0]).toMatchObject({
    draft_id: "msg_cc_1",
    owner_cc: { addresses: "copy@example.test", mailbox_updated_at: 42, review: "saved" },
  });
});

const originalEmail: InboxMessage = {
  ...draft,
  id: "arrival",
  direction: "in",
  author: "Meera",
  text: "बिल मिल गया?",
  delivery: undefined,
};

it("saves a Reply all selection for review and refuses a changed source before confirmation", async () => {
  mayDraft = true;
  const offer = {
    sender: "office@example.test",
    message_id: "arrival",
    subject: "Re: Booking",
    mailbox_updated_at: 42,
    source: "source",
    addresses: ["peer@example.test"],
  };
  const mail = {
    ...view,
    thread: { ...view.thread, channel: "mail" },
    messages: [originalEmail],
    reply_copies: offer,
  };
  const typed = { value: "clerk@example.test", added: [], updated: 42, source: offer.source };
  await show({ view: mail, saved: [], drafts: { one: { ...local.one, cc: typed } } });
  await click("Reply all");
  const composed = put.mock.calls[0]![1];
  const addresses = "clerk@example.test, peer@example.test";
  expect(composed.cc.value).toBe(addresses);
  await show({ view: mail, saved: [], drafts: { one: composed } });
  await click("Review email with Cc");
  const owner_cc = { addresses, mailbox_updated_at: 42, reply_source: offer.source };
  expect(save.mock.calls[0]![0]).toMatchObject({
    thread_id: "booking",
    to: "meera@example.test",
    route: "office-to-meera",
    reply_revision: "first",
    from: { connection_id: "office", account_id: offer.sender },
    reply_to_message_id: "arrival",
    subject: offer.subject,
    owner_cc,
  });
  expect(send).not.toHaveBeenCalled();
  const saved = [
    {
      ...draft,
      id: "msg_cc_reply",
      subject: offer.subject,
      meta: {
        ...(draft.meta as object),
        owner_cc,
        cc_review: "review",
        sending_account_id: offer.sender,
        mail_reply: { message_id: offer.message_id },
      },
    },
  ];
  await show({ view: mail, saved });
  await click("Review draft");
  expect(page.body.textContent).toContain(addresses);
  expect(page.body.textContent).toContain(originalEmail.text);
  expect(button("Send email with Cc")).toBeDefined();
  prefs.set({ ...original, language: "hi" });
  await show({ view: mail, saved });
  expect(page.body.textContent).toContain("मूल ईमेल (आपके जवाब में शामिल नहीं होगा)");
  expect(button("प्रतिलिपि (Cc) के साथ ईमेल भेजें")).toBeDefined();
  prefs.set(original);
  await show({ view: { ...mail, messages: [{ ...originalEmail, text: "Another invoice" }] }, saved });
  expect(button("Send email with Cc")).toBeUndefined();
  await show({ view: { ...mail, reply_copies: { ...offer, message_id: "other" } }, saved });
  expect(button("Send email with Cc")).toBeUndefined();
  await show({ view: { ...mail, reply_copies: { ...offer, source: "changed" } }, saved });
  expect(button("Send email with Cc")).toBeUndefined();
  expect(send).not.toHaveBeenCalled();
});

it("recovers only the words of a Cc reply whose reviewed files are no longer available", async () => {
  mayDraft = true;
  const offer = {
    sender: "office@example.test",
    message_id: "arrival",
    subject: "Re: Booking",
    mailbox_updated_at: 42,
    source: "source",
    addresses: ["peer@example.test"],
  };
  const mail = {
    ...view,
    thread: { ...view.thread, channel: "mail" },
    messages: [originalEmail],
    reply_copies: offer,
  };
  const saved = [
    {
      ...draft,
      id: "msg_cc_with_files",
      meta: {
        ...(draft.meta as object),
        files: ["missing"],
        cc_review: "review",
        sending_account_id: offer.sender,
        mail_reply: { message_id: offer.message_id },
        owner_cc: { addresses: "peer@example.test", mailbox_updated_at: 42, reply_source: offer.source },
      },
    },
  ];
  await show({ view: mail, saved });
  await click("Review files");
  expect(button("Send email with Cc")).toBeUndefined();
  await click("Copy text only");
  expect(put).toHaveBeenCalledWith(
    "one",
    expect.objectContaining({
      text: draft.text,
      cc: undefined,
      files: undefined,
      parent: undefined,
      subject: undefined,
    }),
  );
  expect(send).not.toHaveBeenCalled();
});

it("keeps a team draft tied to its group and withdraws review when the link expires", async () => {
  const team = {
    ...draft,
    id: "msg_team_1",
    meta: { ...(draft.meta as object), team_current: true },
  };
  const props = {
    view: { ...view, thread: { ...view.thread, channel: "discord", group_chat: true } },
    recipient: "401",
    sender: "Store (900)",
  };
  await show({ ...props, saved: [team] });
  expect(page.body.textContent).toContain("Reply from the team");
  await click("Review draft");
  expect(page.body.textContent).toContain("Everyone in this group can read the reply.");
  expect(button("Edit a copy")).toBeUndefined();
  expect(button("Send this reply")).toBeDefined();
  await show({ ...props, saved: [{ ...team, meta: { ...team.meta, team_current: false } }] });
  expect(page.body.textContent).toContain("This team reply is out of date");
  expect(button("Use text in new reply")).toBeUndefined();
  expect(button("Send this reply")).toBeUndefined();
  expect(send).not.toHaveBeenCalled();
});

const mailbox = {
  account_id: "office@example.test",
  email: "office@example.test",
  updated_at: 42,
  binding: "original-login",
};
const imap = { ...view, thread: { ...view.thread, channel: "mail" }, mail_sender: mailbox };

it("withdraws an open review when the underlying mailbox changes behind the same address", async () => {
  const saved = [{ ...draft, meta: { ...(draft.meta as object), mail_binding: mailbox.binding } }];
  await show({ view: imap, saved });
  await click("Review draft");
  expect(button("Send this reply")).toBeDefined();
  await show({ view: { ...imap, mail_sender: { ...mailbox, binding: "another-login" } }, saved });
  expect(button("Send this reply")).toBeUndefined();
  expect(button("Copy text only")).toBeUndefined();
  expect(page.body.textContent).toContain("The conversation changed");
  expect(send).not.toHaveBeenCalled();
  expect(put).not.toHaveBeenCalled();
});

it.each(["mailbox", "alias", "recipient", "copies"])(
  "recovers only the words after a change of %s",
  async (change) => {
    const saved = [
      {
        ...draft,
        id: "msg_cc_old",
        meta: {
          ...(draft.meta as object),
          mail_binding: mailbox.binding,
          sending_account_id: mailbox.email,
          files: ["original"],
          cc_review: "approved-before",
          owner_cc: { addresses: "old@example.test", mailbox_updated_at: 42 },
        },
      },
    ];
    const sender = change === "alias" ? "new@example.test" : mailbox.email;
    const recipient = change === "recipient" ? "buyer@example.test" : "meera@example.test";
    const mail_sender = {
      ...mailbox,
      email: sender,
      binding: change === "mailbox" ? "new-login" : mailbox.binding,
      updated_at: change === "copies" ? 43 : 42,
    };
    const props = {
      view: { ...imap, mail_sender },
      sender,
      recipient,
      saved,
      route: change === "recipient" ? "changed" : "office-to-meera",
    };
    await show({ ...props, drafts: local });
    await click("Review files");
    expect(button("Copy text only")?.getAttribute("disabled")).toBe("");
    await show(props);
    expect(page.body.textContent).toContain("New reply from " + sender + " to " + recipient);
    expect(page.body.textContent).not.toContain("old@example.test");
    expect(button("Send email with Cc")).toBeUndefined();
    expect(button("Edit a copy")).toBeUndefined();
    await click("Copy text only");
    expect(put).toHaveBeenCalledWith("one", {
      key: expect.any(String),
      text: draft.text,
      source_draft: saved[0]!.id,
      revision: "first",
      files: undefined,
      subject: undefined,
      cc: undefined,
      parent: undefined,
      before: undefined,
    });
    expect(send).not.toHaveBeenCalled();
    expect(save).not.toHaveBeenCalled();
  },
);

it("retains Cancel and exact Cc approval for a new letter while offering a separate plain text copy", async () => {
  const pin = { id: "price", name: "price.txt", path: "price.txt", version: 3, sha256: "d".repeat(64) };
  const owner_cc = { addresses: "office-copy@example.test", mailbox_updated_at: 42 };
  const letter = {
    ...draft,
    id: "msg_cc_letter",
    meta: {
      ...(draft.meta as object),
      files: [pin.id],
      expect: [pin],
      file_review: "original",
      owner_cc,
      cc_review: "letters",
      sending_account_id: mailbox.email,
      mail_binding: mailbox.binding,
    },
  };
  await show({ view: imap, saved: [letter] });
  await click("Review files");
  await click("Cancel");
  expect(put).not.toHaveBeenCalled();
  expect(send).not.toHaveBeenCalled();
  await click("Review files");
  expect(button("Copy text only")).toBeDefined();
  expect(button("Edit a copy")).toBeUndefined();
  await click("Send email with Cc");
  expect(send.mock.calls[0]![0]).toMatchObject({
    owner_cc: { ...owner_cc, review: "letters" },
    files: [pin.id],
    expect: [pin],
    draft_id: letter.id,
  });
});

it("asks for a fresh review of a saved IMAP letter with no original mailbox identity in Hindi", async () => {
  prefs.set({ ...original, language: "hi" });
  await show({ view: imap });
  await click("मसौदा देखें");
  expect(page.body.textContent).toContain("यह ड्राफ़्ट ऐसे नहीं भेजा जा सकता।");
  expect(page.body.textContent).toContain("नया जवाब office@example.test से meera@example.test को");
  await click("सिर्फ़ लिखे शब्द कॉपी करें");
  expect(put).toHaveBeenCalledWith(
    "one",
    expect.objectContaining({ text: draft.text, subject: undefined, files: undefined, cc: undefined }),
  );
  expect(send).not.toHaveBeenCalled();
});
