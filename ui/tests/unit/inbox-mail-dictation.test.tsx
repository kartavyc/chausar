import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Connection, InboxMessage, ThreadView } from "@/contracts";
import { Ear, wav } from "@/features/chat/voice";
import { Composer } from "@/features/inbox/composer";
import { replySender, useReplyDrafts } from "@/features/inbox/drafts";
import { NewEmail } from "@/features/inbox/new-email";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const original = prefs.get();
const call = vi.fn();
const save = vi.fn();
const send = vi.fn();
const go = vi.fn();
const file = { id: "quote", name: "quote.txt", path: "work/quote.txt", version: 4, sha256: "a".repeat(64) };
const sender = "desk@example.test";
const recipient = "meera@example.test";
const subject = "Re: Updated quote for Friday";
const saved: InboxMessage = {
  id: "saved",
  thread_id: "order",
  direction: "out",
  author: "owner",
  text: "Dear Meera,",
  subject,
  delivery: "draft",
  attachments: [],
  meta: {
    reply_route: "desk-to-meera",
    reply_revision: "first",
    mail_reply: { message_id: "arrival" },
    files: [file.id],
    expect: [file],
    file_review: "bound",
  },
  received_at: 2,
  sent_at: 2,
};
const view = {
  thread: { id: "order", channel: "mail", connection_id: "desk", subject: "Quote", last_inbound_at: 1 },
  messages: [{ id: "arrival", thread_id: "order", direction: "in", text: "Can I see the quote?" }, saved],
  reply_revision: "first",
  can_attach_files: true,
} as ThreadView;

let root: Root;
let page: Document;
let allowed: boolean;
let supported: boolean;
let workspace: string;
let deskAvailable = true;
let changeCc: (value: string) => void;
let changeTo: (value: string) => void;
let changeBody: (value: string) => void;
let changeSubject: (value: string) => void;
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: workspace }),
  useHasAll: () => true,
  useCall: () => call,
  useAction: (op: string) => ({ mutate: op === "inbox.send" ? send : save }),
  useOp: (op: string) => {
    if (op === "voice.status")
      return { data: { ready: true, listen: "this_computer", keep: false, hindi: true } };
    if (op === "people.me") return { data: { host_owner: true } };
    if (op === "connections.list")
      return {
        data: (deskAvailable ? ["desk", "sales"] : ["sales"]).map((id) => ({
          id,
          workspace_id: workspace,
          connector: "mail",
          updated_at: 42,
          state: "ready",
          account: { id, email: id + "@example.test" },
        })),
      };
    return {};
  },
}));
vi.mock("@/shell/role", () => ({ useMay: (op: string) => op !== "voice.hear" || allowed }));
vi.mock("@/shell/router", () => ({ go: (url: string) => go(url) }));
vi.mock("@/shell/panel", () => ({ canOpen: () => false }));
vi.mock("@/features/settings/target", () => ({}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ lead: { id: "agent", state: "active", name: "Mira" } }),
}));
vi.mock("@/features/chat/voice", async (load) => ({
  ...(await load<typeof import("@/features/chat/voice")>()),
  get canRecord() {
    return supported;
  },
}));
vi.mock("@/features/chat/voice-input", () => ({
  selectedInput: () => "",
  inputError: () => "No microphone was found.",
}));
vi.mock("@/features/chat/voice-setup", () => ({}));
vi.mock("@/features/chat/workspace-context", () => ({}));
vi.mock("@/features/inbox/library", () => ({ SavedReplies: () => null }));
vi.mock("@/features/inbox/files", async (load) => ({
  ...(await load<typeof import("@/features/inbox/files")>()),
  useSelection: (files: unknown[]) => ({ rows: files.map((pin) => ({ pin })) }),
  Attach: () => null,
}));
vi.mock("@/kit", async () => ({
  ...(await import("@/kit/store")),
  prefs: (await import("@/kit/prefs")).prefs,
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
  IconButton: ({ label, onClick, disabled }: ComponentProps<"button"> & { label: string }) => (
    <button disabled={disabled} onClick={onClick}>
      {label}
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
  Field: ({ children }: { children: ReactNode }) => children,
  Textarea: ({ value, onChange, placeholder, required }: ComponentProps<"textarea">) => {
    if (required || placeholder === t("Write a reply"))
      changeBody = (next) => onChange!({ target: { value: next } } as React.ChangeEvent<HTMLTextAreaElement>);
    return <output>{value}</output>;
  },
  Input: ({ value, type, inputMode, onChange }: ComponentProps<"input">) => {
    const change = (next: string) =>
      onChange!({ target: { value: next } } as React.ChangeEvent<HTMLInputElement>);
    if (type === "email") changeTo = change;
    else if (inputMode === "email") changeCc = change;
    else changeSubject = change;
    return <output>{value}</output>;
  },
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (id: string) => void;
  }) =>
    options.map((o) => (
      <button key={o.value} onClick={() => onChange(o.value)}>
        {o.label}
      </button>
    )),
  Spinner: () => null,
}));

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  workspace = "shop";
  deskAvailable = true;
  allowed = supported = true;
  vi.spyOn(Ear.prototype, "start").mockResolvedValue(undefined);
  vi.spyOn(Ear.prototype, "stop").mockImplementation(() => {});
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  expect(send).not.toHaveBeenCalled();
  vi.clearAllMocks();
});

function Inbox({
  to = recipient,
  from = sender,
  revision = "first",
  closed = false,
  voicePaused = false,
  session,
}: {
  to?: string;
  from?: string;
  revision?: string;
  closed?: boolean;
  voicePaused?: boolean;
  session?: object;
}) {
  const editor = useReplyDrafts(session);
  if (closed) return null;
  return (
    <Composer
      {...editor}
      voicePaused={voicePaused}
      view={{ ...view, reply_revision: revision }}
      saved={[saved]}
      sender={from}
      recipient={to}
      thread="order"
      scope={JSON.stringify([workspace, from, to])}
      route="desk-to-meera"
      refresh={vi.fn()}
    />
  );
}
const show = (element: ReactNode) => act(() => root.render(element));
const button = (label: string) =>
  page.body.find((el) => el.tagName === "BUTTON" && el.textContent === t(label))[0];
async function click(label: string) {
  const target = button(label);
  if (!target || target.getAttribute("disabled") !== null) throw Error(label);
  await act(() => void dispatch(page.body, target, "click"));
}
const output = () => page.body.find((el) => el.tagName === "OUTPUT").map((el) => el.textContent);
async function dictate() {
  const pending = Promise.withResolvers<{ text: string }>();
  call.mockReturnValueOnce(pending.promise);
  await click("Dictate");
  const ear = vi.mocked(Ear.prototype.start).mock.contexts.at(-1) as Ear;
  await act(async () => {
    ear.onUtterance(wav([new Float32Array(4000)]), performance.now());
    await new Promise<void>((resolve) => setImmediate(resolve));
  });
  await click("Stop listening");
  expect(call).toHaveBeenLastCalledWith(
    "voice.hear",
    expect.objectContaining({
      language: prefs.get().language,
      expected_listen: "this_computer",
      expected_keep: false,
    }),
  );
  return (text: string) => act(async () => pending.resolve({ text }));
}

it.each(["en", "hi"] as const)(
  "reviews, dictates, replaces, undoes, edits and saves only a copy (%s)",
  async (language) => {
    prefs.set({ ...original, language });
    await show(<Inbox />);
    expect(page.body.textContent).toContain("Re: Quote");
    await click("Review files");
    await click("Edit a copy");
    function review(text: string) {
      for (const value of [sender, recipient, subject, file.name, file.path])
        expect(page.body.textContent).toContain(value);
      expect(output()).toContain(text);
      expect(send).not.toHaveBeenCalled();
    }
    review(saved.text);
    const finish = await dictate();
    for (const label of ["Send", "Save as draft", "Ask for a draft"])
      expect(button(label)?.getAttribute("disabled")).toBe("");
    await act(() => changeBody("Hello,"));
    const spoken = language === "hi" ? "कृपया देख लें।" : "Please check.";
    await finish(spoken);
    review("Hello, " + spoken);
    const suggestion = "Can you review the estimate?";
    call.mockResolvedValueOnce({ reply_revision: "first", reply: suggestion, summary: "A quote" });
    await click("Ask for a draft");
    await click("Suggest a reply");
    expect(call).toHaveBeenLastCalledWith(
      "inbox.suggest",
      { thread_id: "order", agent_id: "agent", reply_revision: "first", guidance: "" },
      expect.any(AbortSignal),
    );
    review("Hello, " + spoken);
    await click("Replace my draft");
    review(suggestion);
    await click("Undo suggestion");
    review("Hello, " + spoken);
    await act(() => changeBody("Final wording"));
    review("Final wording");
    expect(save).not.toHaveBeenCalled();
    await click("Save as draft");
    expect(save).toHaveBeenCalledExactlyOnceWith({
      thread_id: "order",
      route: "desk-to-meera",
      reply_to_message_id: "arrival",
      subject,
      text: "Final wording",
      reply_revision: "first",
      files: [file.id],
      expect: [file],
      key: expect.any(String),
    });
    expect(saved.text).toBe("Dear Meera,");
  },
);

it("keeps the reviewed subject and parent through a blank body without files", async () => {
  await show(<Inbox />);
  await click("Review files");
  await click("Edit a copy");
  await click("Remove quote.txt from reply");
  await act(() => changeBody(""));
  expect(page.body.textContent).toContain(subject);
  expect(button("Save as draft")?.getAttribute("disabled")).toBe("");
  const finish = await dictate();
  await finish("Replacement text");
  await click("Save as draft");
  expect(save).toHaveBeenCalledExactlyOnceWith({
    thread_id: "order",
    route: "desk-to-meera",
    reply_to_message_id: "arrival",
    subject,
    text: "Replacement text",
    reply_revision: "first",
    key: expect.any(String),
  });
});

it.each(["recipient", "sender", "workspace", "revision", "permission", "unmount", "overlay"])(
  "retires an unfinished recording after a change of %s even on return",
  async (change) => {
    await show(<Inbox />);
    await act(() => changeBody("Keep this"));
    const finish = await dictate();
    if (change === "workspace") workspace = "other";
    if (change === "permission") allowed = false;
    await show(
      <Inbox
        closed={change === "unmount"}
        voicePaused={change === "overlay"}
        to={change === "recipient" ? "asha@example.test" : recipient}
        from={change === "sender" ? "other@example.test" : sender}
        revision={change === "revision" ? "later" : "first"}
      />,
    );
    workspace = "shop";
    allowed = true;
    await show(<Inbox />);
    await finish("Private note");
    expect(output()).toEqual(["Keep this"]);
    expect(save).not.toHaveBeenCalled();
  },
);

it("retires a suggestion when the address changes, even if the earlier thread is reopened", async () => {
  await show(<Inbox />);
  const pending = Promise.withResolvers<{ reply_revision: string; reply: string }>();
  call.mockReturnValueOnce(pending.promise);
  await click("Ask for a draft");
  await click("Suggest a reply");
  await show(<Inbox to="asha@example.test" />);
  await show(<Inbox />);
  await act(async () => pending.resolve({ reply_revision: "first", reply: "Wrong address" }));
  expect(page.body.textContent).not.toContain("Wrong address");
  expect(button("Use and edit")).toBeUndefined();
  expect(save).not.toHaveBeenCalled();
});

it("keeps the new letter editable, cancels a late take and reviews only the chosen account", async () => {
  await show(<NewEmail />);
  await click("New email draft");
  await click(sender);
  await act(() => {
    changeTo(recipient);
    changeSubject(subject);
    changeBody("Hello");
  });
  const late = await dictate();
  expect(button("Save and review in Inbox")?.getAttribute("disabled")).toBe("");
  await act(() => changeTo("asha@example.test"));
  await act(() => changeTo(recipient));
  await late("Wrong person");
  expect(output()).toEqual([recipient, subject, "Hello"]);
  const other = await dictate();
  await click("sales@example.test");
  await other("Wrong account");
  const done = await dictate();
  await done("from Sales");
  expect(output()).toEqual([recipient, subject, "Hello from Sales"]);
  expect(call.mock.calls.map(([op]) => op)).toEqual(["voice.hear", "voice.hear", "voice.hear"]);
  call.mockResolvedValueOnce({ thread_id: "letter" });
  await act(() => void dispatch(page.body, page.body.find((el) => el.tagName === "FORM")[0]!, "submit"));
  expect(call).toHaveBeenLastCalledWith(
    "inbox.draft",
    {
      channel: "mail",
      from: { connection_id: "sales", account_id: "sales" },
      to: recipient,
      subject,
      text: "Hello from Sales",
      key: expect.any(String),
    },
    expect.any(AbortSignal),
  );
  expect(go).toHaveBeenCalledWith("/inbox?t=letter");
});

it("stops the reply mic before a different email can open over it", async () => {
  await show(<Inbox />);
  await click("Dictate");
  await show(<Inbox voicePaused />);
  expect(Ear.prototype.stop).toHaveBeenCalledOnce();
  expect(button("Stop listening")).toBeUndefined();
  await show(<Inbox />);
  expect(button("Dictate")).toBeDefined();
  expect(call).not.toHaveBeenCalled();
});

it("keeps a typed reply and lets the owner retry when the microphone fails", async () => {
  vi.stubGlobal("location", { search: "" });
  vi.mocked(Ear.prototype.start).mockRejectedValueOnce(new Error("Unavailable"));
  await show(<Inbox />);
  await act(() => changeBody("Typed before recording"));
  await click("Dictate");
  expect(page.body.textContent).toContain("No microphone was found.");
  expect(button("Check microphone")).toBeDefined();
  expect(output()).toContain("Typed before recording");
  const finish = await dictate();
  await finish("Retried");
  expect(output()).toContain("Typed before recording Retried");
  expect(page.body.textContent).not.toContain("No microphone was found.");
});

it("does not expose a recording control after permission is withdrawn", async () => {
  allowed = false;
  await show(<Inbox />);
  expect(button("Dictate")).toBeUndefined();
  await act(() => changeBody("Typing is still possible"));
  expect(button("Save as draft")?.getAttribute("disabled")).toBeNull();
  expect(Ear.prototype.start).not.toHaveBeenCalled();
});

it("explains missing capture in Hindi without offering a dead mic or blocking typing", async () => {
  supported = false;
  prefs.set({ ...original, language: "hi" });
  await show(<Inbox />);
  expect(page.body.textContent).toContain("आप अपना ईमेल टाइप कर सकते हैं");
  expect(button("Dictate")).toBeUndefined();
  await act(() => changeBody("शुक्रवार ठीक है।"));
  expect(button("Save as draft")?.getAttribute("disabled")).toBeNull();
  expect(call).not.toHaveBeenCalled();
});

it("adds Cc deliberately and drops a pending dictation when the copy list changes", async () => {
  await show(<NewEmail />);
  await click("New email draft");
  expect(button("Add Cc")).toBeUndefined();
  await click(sender);
  await click("Add Cc");
  await act(() => {
    changeTo(recipient);
    changeCc(recipient.toUpperCase());
    changeSubject("Quote");
    changeBody("Check the quote.");
  });
  expect(button("Save and review in Inbox")?.getAttribute("disabled")).toBe("");
  await act(() => changeCc("copy@example.test"));
  const finish = await dictate();
  await act(() => changeCc("buyer@example.test"));
  await finish("Only for the previous readers");
  call.mockResolvedValueOnce({ thread_id: "letter" });
  await act(() => void dispatch(page.body, page.body.find((el) => el.tagName === "FORM")[0]!, "submit"));
  expect(call).toHaveBeenLastCalledWith(
    "inbox.draft",
    expect.objectContaining({
      to: recipient,
      text: "Check the quote.",
      subject: "Quote",
      owner_cc: { addresses: "buyer@example.test", mailbox_updated_at: 42 },
    }),
    expect.any(AbortSignal),
  );
});

it("keeps a copy in one login across Inbox visits and requires review after a newer message", async () => {
  const login = {};
  await show(<Inbox session={login} />);
  await click("Review files");
  await click("Edit a copy");
  await act(() => changeBody("Private Friday price"));
  await show(null);
  await show(<Inbox session={{}} />);
  expect(output()).toEqual([""]);
  expect(page.body.textContent).not.toContain(file.path);
  await show(<Inbox session={login} to="different@example.test" />);
  expect(output()).toEqual([""]);
  await show(<Inbox session={login} revision="second" />);
  expect(output()).toEqual(["Private Friday price"]);
  for (const value of [subject, file.path]) expect(page.body.textContent).toContain(value);
  for (const action of ["Send", "Save as draft"]) expect(button(action)?.getAttribute("disabled")).toBe("");
  expect(save).not.toHaveBeenCalled();
});

it("only restores the sender from a matching connected account and current reply offer", () => {
  const mailbox = {
    id: "desk",
    connector: "mail",
    workspace_id: "shop",
    state: "ready",
    label: "Workshop",
    account: { email: sender },
  } as Connection;
  const current = { ...view, thread: { ...view.thread, workspace_id: "shop" } };
  expect(replySender(current, [mailbox])).toBe(sender);
  const bound = {
    ...current,
    mail_sender: { account_id: "shop-id", email: sender, updated_at: 42, binding: "mail" },
  };
  const exact = { ...mailbox, account: { ...mailbox.account!, id: "shop-id" }, updated_at: 42 };
  expect(replySender(bound, [exact])).toBe(sender);
  expect(replySender(bound, [{ ...exact, updated_at: 43 }])).toBeUndefined();
  expect(replySender(bound, [{ ...exact, account: { ...exact.account, id: "different" } }])).toBeUndefined();
  expect(
    replySender(bound, [{ ...exact, account: { ...exact.account, email: "alias@example.test" } }]),
  ).toBeUndefined();
  for (const change of [
    { id: "other" },
    { account: null },
    { workspace_id: "elsewhere" },
    { connector: "gmail" },
    { orphaned: true },
    { state: "needs_attention" as const },
  ])
    expect(replySender(current, [{ ...mailbox, ...change }])).toBeUndefined();
  expect(
    replySender(
      {
        ...current,
        reply_copies: { sender: "other@example.test" } as NonNullable<ThreadView["reply_copies"]>,
      },
      [mailbox],
    ),
  ).toBeUndefined();
});

it("keeps the words but requires a fresh choice when the same sending alias disappears and returns", async () => {
  await show(<NewEmail />);
  await click("New email draft");
  await click(sender);
  await act(() => {
    changeTo(recipient);
    changeSubject(subject);
    changeBody("Friday price");
  });
  const late = await dictate();
  deskAvailable = false;
  await show(<NewEmail />);
  deskAvailable = true;
  await show(<NewEmail />);
  await late("Old account");
  expect(output()).toEqual([recipient, subject, "Friday price"]);
  expect(page.body.textContent).toContain("The mailbox changed. Choose the sender again.");
  expect(button("Save and review in Inbox")?.getAttribute("disabled")).toBe("");
  expect(call.mock.calls.map(([op]) => op)).toEqual(["voice.hear"]);
  await click(sender);
  expect(button("Save and review in Inbox")?.getAttribute("disabled")).toBeNull();
  expect(send).not.toHaveBeenCalled();
});
