import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Connection, ThreadView } from "@/contracts";
import { History } from "@/features/inbox/history";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const engine = { call: vi.fn(), owner: true, supported: true, workspace: "local" };
vi.mock("@/engine", () => ({
  useCall: () => engine.call,
  useWorkspace: () => ({ id: engine.workspace }),
  useHasAll: (ops: string[]) => engine.supported || !ops.includes("inbox.formatted_mail"),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => engine.owner, useMay: () => false }));
vi.mock("@/shell/panel", () => ({ canOpen: () => false }));
vi.mock("@/features/inbox/mail-controls", () => ({ MailControls: () => null }));
vi.mock("@/features/inbox/voice-note", () => ({ VoiceNote: () => null }));
vi.mock("@/kit", () => ({
  Time: () => null,
  Button: ({ children, onClick }: ComponentProps<"button">) => <button onClick={onClick}>{children}</button>,
  Dialog: ({
    title,
    about,
    children,
    onOpenChange,
  }: {
    title: string;
    about: string;
    children: ReactNode;
    onOpenChange: (open: boolean) => void;
  }) => (
    <section>
      {title}
      {about}
      <button onClick={() => onOpenChange(false)}>Dismiss</button>
      {children}
    </section>
  ),
}));

const address = "desk@example.test";
const account: Connection = {
  id: "desk",
  workspace_id: "local",
  connector: "mail",
  label: "Workshop",
  account: { id: address, name: "Desk", email: address },
  method: "password",
  state: "ready",
  scopes: [],
  config: { address },
  orphaned: false,
  created_at: 1,
  updated_at: 1,
};
const view: ThreadView = {
  thread: {
    id: "thread",
    workspace_id: "local",
    channel: "mail",
    connection_id: "desk",
    external_thread: "invoice",
    group_chat: false,
    state: "open",
    last_message_at: 1,
    unread: 1,
    created_at: 1,
    updated_at: 1,
  },
  messages: [
    {
      id: "letter",
      thread_id: "thread",
      direction: "in",
      author: "Shop",
      text: "Saved fallback",
      attachments: [],
      external_id: "81:9",
      sent_at: 1,
      received_at: 1,
      meta: { approval_mailbox: "original", message_id: "<letter@example.test>" },
    },
  ],
  follow_ups: [],
  untrusted: true,
  can_attach_files: true,
  reply_revision: "first",
};
const opener = "View formatted email";
const preview = [
  {
    heading: true,
    quote: false,
    spans: [
      { text: "<script>call()</script>", strong: true, emphasis: true },
      { text: "Shop", png: "iVBORw0KGgoAAAA=" },
      { text: "Ignored web address", png: "https://tracker.test/pixel" },
      { text: "Bad picture", png: "data:image/svg+xml,ignored" },
    ],
  },
];
let page: Document;
let root: Root;
const original = prefs.get();
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  Object.assign(engine, { owner: true, supported: true, workspace: "local" });
  engine.call.mockReset();
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.unstubAllGlobals();
});
const show = (connection = account) =>
  act(() => root.render(<History view={view} connection={connection} refresh={async () => {}} />));
const elements = (name: string) => page.body.find((e) => e.tagName === name);
async function click(label: string) {
  const button = elements("BUTTON").find((e) => e.textContent === label);
  if (!button) throw new Error(label);
  await act(() => void dispatch(page.body, button, "click"));
}

it("keeps plain text and requests only the selected email, rendering fixed elements and PNG data", async () => {
  engine.call.mockResolvedValueOnce(preview).mockResolvedValueOnce([]);
  await show();
  expect(engine.call).not.toHaveBeenCalled();
  expect(page.body.textContent).toContain("Saved fallback");
  await click(opener);
  expect(engine.call).toHaveBeenCalledWith(
    "inbox.formatted_mail",
    { thread_id: "thread", message_id: "letter" },
    expect.any(AbortSignal),
  );
  expect(elements("H3")[0]?.textContent).toContain("<script>call()</script>");
  expect(elements("STRONG")[0]?.textContent).toContain("call()");
  expect(elements("EM")).toHaveLength(1);
  for (const tag of ["SCRIPT", "A", "FORM", "IFRAME", "SVG"]) expect(elements(tag)).toHaveLength(0);
  expect(elements("IMG")).toHaveLength(1);
  expect(elements("IMG")[0]?.getAttribute("src")).toBe("data:image/png;base64,iVBORw0KGgoAAAA=");
  await click("Dismiss");
  expect(elements("IMG")).toHaveLength(0);
  await click(opener);
  expect(page.body.textContent).toContain("No formatted view is available");
  expect(page.body.textContent).toContain("Saved fallback");
});

it("drops late results on account change and withdraws private previews when access ends", async () => {
  const pending = Promise.withResolvers<typeof preview>();
  engine.call.mockReturnValueOnce(pending.promise).mockResolvedValueOnce(preview);
  await show();
  await click(opener);
  await show({ ...account, updated_at: 2 });
  expect(engine.call.mock.calls[0]?.[2].aborted).toBe(true);
  await act(() => pending.resolve(preview));
  expect(elements("IMG")).toHaveLength(0);
  await click(opener);
  expect(elements("IMG")).toHaveLength(1);
  engine.owner = false;
  await show({ ...account, updated_at: 2 });
  expect(elements("IMG")).toHaveLength(0);
  expect(page.body.textContent).toBe("Saved fallback");
  engine.owner = true;
  await show({ ...account, id: "other" });
  expect(page.body.textContent).toBe("Saved fallback");
  engine.supported = false;
  await show();
  expect(page.body.textContent).toBe("Saved fallback");
});

it("explains a failed lookup in Hindi without replacing the saved message", async () => {
  prefs.set({ ...original, language: "hi" });
  engine.call.mockRejectedValueOnce(new Error("private error"));
  await show();
  await click("ईमेल फ़ॉर्मैट के साथ देखें");
  expect(page.body.textContent).toContain("लिंक नहीं खुलेंगे");
  expect(page.body.textContent).toContain("मूल ईमेल नहीं पढ़ सके");
  expect(page.body.textContent).not.toContain("private error");
  expect(page.body.textContent).toContain("Saved fallback");
});
