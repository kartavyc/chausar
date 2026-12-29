import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Conversation } from "@/contracts";
import { HistoryChat } from "@/features/agents/history-chat";
import { RemoveAgent } from "@/features/agents/remove-agent";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, engine, read } = vi.hoisted(() => ({
  call: vi.fn(),
  engine: { supported: true, owner: true },
  read: vi.fn(),
}));
vi.mock("@/engine", async (original) => {
  const { useMutation } = await import("@tanstack/react-query");
  return {
    ...(await original<typeof import("@/engine")>()),
    useHas: () => engine.supported,
    useOp: read,
    useAction: (op: string, options?: { onSuccess?: () => void }) =>
      useMutation({ mutationFn: (input: unknown) => call(op, input), onSuccess: options?.onSuccess }),
  };
});
vi.mock("@/features/chat/usage", () => ({
  ChatUsage: ({ actions }: { actions: ReactNode }) => <>{actions}</>,
}));
vi.mock("@/features/chat/review-learning", () => ({ useMayReview: () => false }));
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: () => engine.owner,
  useMay: () => true,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: () => null,
  Dialog: ({ children, actions, title }: { children: ReactNode; actions: ReactNode; title: string }) => (
    <div role="dialog" aria-label={title}>
      {children}
      {actions}
    </div>
  ),
}));

const agent = { id: "mira", name: "Mira" } as Agent;
const onRemoved = vi.fn();
const close = vi.fn();
const shown = [
  { label: "Goes", text: "Private notes" },
  { label: "Provider sessions", text: "Sample provider · 3 · 1 shared" },
  { label: "Chat kept", text: "Shared notes" },
  {
    label: "Stays",
    text: "Its folder of files, linked folders, shared memories, tasks, receipts and activity records.",
  },
  { label: "Work stopped", text: "npm run dev" },
  {
    label: "Temporary folders",
    text: "Only verified empty command folders can be removed. Files, links and saved output stay. Detached programs may keep running.",
  },
  {
    label: "Temporary AI folders",
    text: "After deletion, Chausar will recheck 2 folders and remove only empty ones. Files and local copies stay. If cleanup fails, retry from Home.",
  },
];
let host: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
const initialLanguage = prefs.get().language;

beforeEach(() => {
  vi.clearAllMocks();
  call.mockReset();
  read.mockReset();
  engine.supported = true;
  engine.owner = true;
  client = new QueryClient();
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.unstubAllGlobals();
});

const button = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
const click = (name: string) => act(async () => void dispatch(host, button(name), "click", { button: 0 }));
const render = () =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <RemoveAgent agent={agent} returnTo={{ current: null }} close={close} onRemoved={onRemoved} />
      </QueryClientProvider>,
    ),
  );
const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

it("requires a fresh owner review after a conflict, then sends the revision visibly reviewed", async () => {
  call
    .mockResolvedValueOnce({ revision: "before", shown })
    .mockRejectedValueOnce({ code: "conflict", message: "The agent removal review changed." })
    .mockResolvedValueOnce({ revision: "after", shown: [{ label: "Goes", text: "New private notes" }] })
    .mockResolvedValueOnce({ ok: true });
  await render();
  await settle();
  expect(host.textContent).toContain("Private notes");
  expect(host.textContent).toContain("Shared notes");
  expect(host.textContent).toContain("recheck 2 folders and remove only empty ones");
  await click("Delete");
  await settle();
  expect(call).toHaveBeenNthCalledWith(2, "agents.remove", { id: "mira", reviewed: "before" });
  expect(button("Delete")).toBeUndefined();
  await click("Review again");
  await settle();
  expect(host.textContent).toContain("New private notes");
  expect(host.textContent).not.toContain("recheck 2 folders");
  await click("Delete");
  await settle();
  expect(call).toHaveBeenNthCalledWith(4, "agents.remove", { id: "mira", reviewed: "after" });
  expect(onRemoved).toHaveBeenCalledOnce();
});

it("keeps the submitted review on an interrupted response and shows the review in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  call
    .mockResolvedValueOnce({ revision: "same", shown })
    .mockRejectedValueOnce({ code: "unavailable", message: "Synthetic interrupted response" })
    .mockResolvedValueOnce({ ok: true });
  await render();
  await settle();
  expect(host.textContent).toContain("चैट बनी रहेगी");
  expect(host.textContent).toContain("Shared notes");
  expect(host.textContent).toContain("3 सत्र · 1 साझा");
  expect(host.textContent).toContain("साझा यादें");
  expect(host.textContent).toContain("यह काम रुक जाएगा");
  expect(host.textContent).toContain("npm run dev");
  expect(host.textContent).toContain("फ़ाइलें, लिंक और सहेजे गए नतीजे बने रहते हैं");
  expect(host.textContent).toContain("अलग हुए प्रोग्राम चलते रह सकते हैं");
  expect(host.textContent).toContain("AI के अस्थायी फ़ोल्डर");
  expect(host.textContent).toContain("2 फ़ोल्डर फिर से जाँचेगा");
  expect(host.textContent).toContain("फ़ाइलें और स्थानीय कॉपियाँ बनी रहेंगी");
  expect(host.textContent).toContain("होम से फिर कोशिश करें");
  const actions = () => host.find((el) => el.tagName === "BUTTON");
  await act(async () => void dispatch(host, actions().at(-1)!, "click", { button: 0 }));
  await settle();
  expect(host.textContent).toContain("Synthetic interrupted response");
  engine.supported = false;
  await render();
  expect(onRemoved).not.toHaveBeenCalled();
  engine.supported = true;
  await render();
  expect(call).toHaveBeenCalledTimes(2);
  await act(async () => void dispatch(host, actions().at(-1)!, "click", { button: 0 }));
  await settle();
  expect(call).toHaveBeenNthCalledWith(2, "agents.remove", { id: "mira", reviewed: "same" });
  expect(call).toHaveBeenNthCalledWith(3, "agents.remove", { id: "mira", reviewed: "same" });
  expect(onRemoved).toHaveBeenCalledOnce();
});

it("names the agent in the fresh review and cancellation never sends a delete", async () => {
  call.mockResolvedValueOnce({ revision: "renamed", shown: [{ label: "Agent", text: "Ira" }, ...shown] });
  await render();
  await settle();
  expect(host.find((el) => el.getAttribute("role") === "dialog")[0]?.getAttribute("aria-label")).toBe(
    "Delete Ira?",
  );
  await click("Cancel");
  expect(close).toHaveBeenCalledOnce();
  expect(call).toHaveBeenCalledTimes(1);
  expect(onRemoved).not.toHaveBeenCalled();
});

const status = {
  before: null,
  chat_history: [],
  removed: [
    {
      seq: 42,
      at: 10,
      name: "Mira",
      stopping: true,
      deleted_chats: 2,
      kept_chats: 1,
      folders: { pending: 1, retained: 2, removed_or_absent: 1, failed: 1, retry: ["folder-job"] },
      history: ["archived", "retained", "deleted", "failed", "pending", "shared"].map((outcome, i) => ({
        provider: "Sample provider",
        provider_id: "p" + i,
        requests: 1,
        outcome,
      })),
    },
  ],
};

it("shows a committed timeout without offering deletion again and retries only the failed folder", async () => {
  const refetch = vi.fn();
  read.mockReturnValue({ data: status, refetch });
  call
    .mockResolvedValueOnce({ revision: "confirmed", shown })
    .mockRejectedValueOnce({
      code: "timeout",
      message: "The agent was deleted. Some work is still stopping.",
      data: { deleted: true },
    })
    .mockResolvedValueOnce("queued");
  await render();
  await settle();
  await click("Delete");
  await settle();
  expect(read).toHaveBeenCalledWith(
    "agents.removal_status",
    { id: "mira", reviewed: "confirmed" },
    expect.anything(),
  );
  expect(button("Delete")).toBeUndefined();
  expect(button("Try again")).toBeUndefined();
  for (const line of [
    "Chats deleted 2 · Chats kept 1",
    "Some tracked work is still stopping.",
    "Folders kept",
    "Archived, a copy remains",
    "Provider reported deletion",
    "Deletion unconfirmed",
    "Waiting for provider cleanup",
    "Kept because another chat or agent uses it",
  ])
    expect(host.textContent).toContain(line);
  await click("Retry folder cleanup");
  await settle();
  expect(call).toHaveBeenLastCalledWith("jobs.retry", { id: "folder-job" });
  expect(refetch).toHaveBeenCalledOnce();
  await click("Done");
  expect(onRemoved).toHaveBeenCalledOnce();
});

it("checks a lost response without another write and hides stale results on a read error", async () => {
  read.mockReturnValue({
    data: status,
    error: { code: "unavailable", message: "Status unavailable" },
    refetch: vi.fn(),
  });
  call
    .mockResolvedValueOnce({ revision: "lost", shown })
    .mockRejectedValueOnce({ code: "unavailable", message: "Lost response" });
  await render();
  await settle();
  await click("Delete");
  await settle();
  await click("Check deletion details");
  expect(read).toHaveBeenCalledWith(
    "agents.removal_status",
    { id: "mira", reviewed: "lost" },
    expect.anything(),
  );
  expect(button("Delete")).toBeUndefined();
  expect(host.textContent).toContain("Status unavailable");
  expect(host.textContent).not.toContain("Chats deleted 2");
  expect(call).toHaveBeenCalledTimes(2);
});

const chat = { id: "proofs", title: "Proofs", active: [], queued: 0 } as unknown as Conversation;
const renderHistory = () =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <HistoryChat agent={agent} chat={chat} back={close} />
      </QueryClientProvider>,
    ),
  );

it("requires a fresh chat-only decision if the transcript changes and preserves the agent", async () => {
  const review = {
    title: "Proofs",
    revision: "before",
    messages: 2,
    active: 1,
    queued: 1,
    provider_copies: 2,
  };
  call
    .mockResolvedValueOnce(review)
    .mockRejectedValueOnce({ code: "conflict", message: "Chat changed" })
    .mockResolvedValueOnce({ ...review, revision: "after", messages: 4 })
    .mockResolvedValueOnce({ ok: true });
  await renderHistory();
  await click("Delete chat");
  await settle();
  expect(host.textContent).toContain("Messages 2 · Queued 1 · Provider sessions 2");
  expect(host.textContent).toContain("Current replies will stop");
  await click("Delete chat");
  await settle();
  expect(button("Delete chat")).toBeUndefined();
  await click("Review again");
  await settle();
  expect(host.textContent).toContain("Messages 4");
  await click("Delete chat");
  await settle();
  expect(call.mock.calls).toEqual([
    ["conversations.remove_preview", { id: chat.id }],
    ["conversations.remove", { id: chat.id, reviewed: "before" }],
    ["conversations.remove_preview", { id: chat.id }],
    ["conversations.remove", { id: chat.id, reviewed: "after" }],
  ]);
  expect(close).toHaveBeenCalledOnce();
});

it("withdraws the chat confirmation on a role change and never deletes on an old engine", async () => {
  call.mockResolvedValueOnce({ revision: "first", messages: 2, active: 0, queued: 0, provider_copies: 1 });
  await renderHistory();
  await click("Delete chat");
  await settle();
  engine.owner = false;
  await renderHistory();
  expect(button("Delete chat")).toBeUndefined();
  expect(host.textContent).not.toContain("Messages 2");
  engine.owner = true;
  engine.supported = false;
  await renderHistory();
  expect(button("Delete chat")).toBeUndefined();
  expect(call).toHaveBeenCalledTimes(1);
});
