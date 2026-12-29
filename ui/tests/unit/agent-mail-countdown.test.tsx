import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AgentMailCard, Message } from "@/contracts";
import { AgentMailPlacement } from "@/features/chat/agent-mail";
import { Parts } from "@/features/chat/parts";
import { isAgentMail } from "@/features/inbox/agent-mail";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const { owner, read, discard } = vi.hoisted(() => ({ owner: vi.fn(), read: vi.fn(), discard: vi.fn() }));
let cards: AgentMailCard[];
let page: Document;
let root: Root;
const start = Date.UTC(2026, 11, 28, 6);
const refresh = vi.fn(async () => {});

vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: owner,
  useMay: () => true,
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: (op: string, input: unknown, options: unknown) => {
    if (op !== "inbox.agent_mail") return {};
    read(op, input, options);
    return { data: cards, refetch: refresh };
  },
  useAction: (op: string, options: { onSuccess: () => void }) => ({
    mutate: (input: unknown) => {
      discard(op, input);
      options.onSuccess();
    },
  }),
}));

const send = { type: "tool", call: "send", name: "inbox.send", title: "Send email", state: "done" } as const;
const message: Message = {
  id: "reply",
  seq: 1,
  workspace_id: "test-workspace",
  conversation_id: "test-chat",
  sender: { kind: "agent", agent_id: "test-agent" },
  run_id: "test-run",
  state: "complete",
  parts: [send, { type: "text", text: "Queued the email." }, { ...send, call: "retry" }],
  pinned: false,
  reactions: [],
  created_at: start,
  updated_at: start,
};
const letter: AgentMailCard = {
  id: "test-message",
  thread_id: "test-thread",
  recipient: "a@example.test",
  subject: "Local example",
  text: "First line\n[Literal text](https://example.test)",
  state: "queued",
  scheduled_for: start + 10_000,
};

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
  vi.setSystemTime(start);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  cards = [letter];
  owner.mockReset().mockReturnValue(true);
  read.mockClear();
  refresh.mockClear();
  discard.mockClear();
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set({ ...prefs.get(), language: "en" });
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const show = (view: ReactNode) => act(() => root.render(view));
const reply = (m = message) => show(<Parts parts={m.parts} activityMessage={m} />);
const advance = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const stopButtons = () => page.body.find((e) => e.tagName === "BUTTON" && e.textContent === "Don’t send");

it("reads relevant agent runs once with steps collapsed and shows exact plain text", async () => {
  cards = [letter, letter];
  await reply();
  expect(read).toHaveBeenCalledExactlyOnceWith(
    "inbox.agent_mail",
    { id: "test-run" },
    { topics: ["inbox_outbox"] },
  );
  expect(page.body.find((e) => e.getAttribute("aria-expanded") === "false")).toHaveLength(1);
  expect(stopButtons()).toHaveLength(1);
  expect(page.body.textContent).toContain(letter.recipient);
  expect(page.body.textContent).toContain(letter.subject);
  expect(page.body.textContent).toContain(letter.text);
  expect(page.body.find((e) => e.tagName === "A")).toHaveLength(0);
  expect(page.body.textContent).toContain("Sending in 10 seconds");
  await advance(9_000);
  expect(page.body.textContent).toContain("Sending in 1 second");
  await advance(1_000);
  expect(page.body.textContent).toContain("Waiting to send");
  expect(page.body.textContent).not.toMatch(/\bSent\b|Sending in 0 seconds/);
  expect(refresh).toHaveBeenCalledTimes(1);
  await advance(30_000);
  expect(refresh).toHaveBeenCalledTimes(1);
  cards = [{ ...letter, state: "delivered" }];
  await reply();
  expect(page.body.textContent).toContain("Email delivered");
  expect(stopButtons()).toHaveLength(0);
});

it("shows the longer scheduled time, stops the exact message and follows confirmed status", async () => {
  cards = [{ ...letter, scheduled_for: start + 60_000 }];
  await reply();
  expect(page.body.textContent).toContain("Scheduled to send at");
  expect(page.body.find((e) => e.getAttribute("role") === "timer")).toHaveLength(0);
  await advance(50_000);
  expect(page.body.textContent).toContain("Sending in 10 seconds");
  await act(() => dispatch(page.body, stopButtons()[0]!, "click"));
  expect(discard).toHaveBeenCalledExactlyOnceWith("inbox.discard", { id: letter.id });
  expect(refresh).toHaveBeenCalledTimes(1);
  cards = [{ ...letter, state: "discarded" }];
  await reply();
  expect(page.body.textContent).toContain("Email stopped");
  expect(stopButtons()).toHaveLength(0);
  await advance(10_000);
  expect(refresh).toHaveBeenCalledTimes(1);
});

it("keeps one card for a run split across visible rows, including when a row scrolls out", async () => {
  const next = { ...message, id: "next-reply", seq: 2 };
  const visible = (rows: Message[]) => (
    <AgentMailPlacement>
      {rows.map((m) => (
        <Parts key={m.id} parts={m.parts} activityMessage={m} />
      ))}
    </AgentMailPlacement>
  );
  await show(visible([message, next]));
  expect(stopButtons()).toHaveLength(1);
  expect(read).toHaveBeenCalledTimes(1);
  await show(visible([next]));
  expect(stopButtons()).toHaveLength(1);
});

it("never reads mail for unrelated rows or when owner access is absent or revoked", async () => {
  await reply({ ...message, run_id: null });
  await reply({ ...message, parts: [{ ...send, name: "inbox.draft" }] });
  owner.mockReturnValue(undefined);
  await reply();
  owner.mockReturnValue(false);
  await reply();
  expect(read).not.toHaveBeenCalled();
  owner.mockReturnValue(true);
  await reply();
  expect(stopButtons()).toHaveLength(1);
  owner.mockReturnValue(false);
  await reply();
  expect(stopButtons()).toHaveLength(0);
  expect(page.body.textContent).not.toContain(letter.recipient);
  await advance(10_000);
  expect(refresh).not.toHaveBeenCalled();
});

it("localizes the countdown, stop control and failed delivery in Hindi", async () => {
  prefs.set({ ...prefs.get(), language: "hi" });
  await reply();
  expect(page.body.textContent).toContain("10 सेकंड में भेजा जाएगा");
  expect(page.body.textContent).toContain("न भेजें");
  cards = [{ ...letter, state: "failed", error: "Test permission changed." }];
  await reply();
  expect(page.body.textContent).toContain("ईमेल भेजा नहीं जा सका");
  expect(page.body.textContent).toContain("Test permission changed.");
});

it("recognizes only tagged outgoing emails for the Inbox control", () => {
  expect(isAgentMail("mail", { direction: "out", meta: { agent_mail_run: "test-run" } })).toBe(true);
  expect(isAgentMail("outlook", { direction: "out", meta: { agent_mail_run: true } })).toBe(false);
  expect(isAgentMail("gmail", { direction: "out", meta: null })).toBe(false);
  expect(isAgentMail("mail", { direction: "in", meta: { agent_mail_run: "test-run" } })).toBe(false);
  expect(isAgentMail("teams", { direction: "out", meta: { agent_mail_run: "test-run" } })).toBe(false);
});

it("shows the original sender and file sizes, and links an uncertain send to its original thread", async () => {
  const saved = {
    ...letter,
    sender: "studio@example.test",
    attachments: [{ name: "quote.pdf", size: 42, mime: "application/pdf" }],
  };
  cards = [saved];
  await reply();
  expect(page.body.textContent).toContain(saved.sender);
  expect(page.body.textContent).toContain("quote.pdf");
  expect(page.body.textContent).toContain("42");
  cards = [{ ...saved, state: "uncertain", thread_id: "proof?two" }];
  await reply();
  expect(stopButtons()).toHaveLength(0);
  expect(page.body.find((e) => e.tagName === "A")[0]?.getAttribute("href")).toBe("/inbox?t=proof%3Ftwo");
  prefs.set({ ...prefs.get(), language: "hi" });
  await reply();
  expect(page.body.textContent).toContain("दोबारा भेजने से पहले इनबॉक्स में जाँचें");
});
