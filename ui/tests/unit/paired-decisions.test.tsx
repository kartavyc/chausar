import {
  notifyManager,
  QueryClient,
  QueryClientProvider,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Approval, Message, Run, Wait } from "@/contracts";
import { EngineError } from "@/engine";
import { ApprovalCard } from "@/features/approvals/card";
import { useWaiting } from "@/features/approvals/waiting";
import { Question } from "@/features/chat/message-question";
import { questionScope } from "@/features/chat/question-draft";
import { HeldQuestion } from "@/features/home/held-question";
import { TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const { send, read } = vi.hoisted(() => ({ send: vi.fn(), read: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "shop", currency: "INR" }),
  useCurrentServer: () => ({ id: "fixture" }),
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  useCall: () => read,
  useFileUrl: () => ({}),
  useAction: (op: string, options: { onSuccess?: () => void }) =>
    useMutation({
      mutationKey: [op],
      mutationFn: (input: unknown) => send(op, input),
      onSuccess: options.onSuccess,
    }),
  useOp: (op: string, input: object, options?: { enabled?: boolean }) =>
    useQuery({
      queryKey: [op, input],
      queryFn: () => read(op, input),
      enabled: options?.enabled ?? true,
    }),
  usePatch: () => {
    const client = useQueryClient();
    return (op: string, input: object, update: (old: unknown) => unknown) =>
      client.setQueryData([op, input], update);
  },
}));
vi.mock("@/features/agents/use-agents", () => ({
  useWho: () => ({ actor: () => "Sample agent", mine: () => false }),
}));
vi.mock("@/features/permissions/grant", () => ({ useWideAsk: () => false, GrantAsked: () => null }));
vi.mock("@/kit/time", async (load) => ({
  ...(await load<typeof import("@/kit/time")>()),
  useNow: Date.now,
  Time: () => null,
}));

const wait: Wait = { id: "wait", key: "question:qst_pack", kind: "owner", title: "Which…", created_at: 1 };
const run = {
  id: "run",
  workspace_id: "shop",
  conversation_id: "chat",
  agent_id: "agent",
  kind: "chat",
  state: "waiting",
  turn: 1,
} as Run;
const question = {
  type: "question" as const,
  id: "qst_pack",
  text: "Which box?",
  options: ["Small", "Large"],
};
const message: Message = {
  id: "msg",
  seq: 1,
  workspace_id: "shop",
  conversation_id: "chat",
  run_id: run.id,
  sender: { kind: "agent", agent_id: run.agent_id },
  state: "complete",
  parts: [question],
  pinned: false,
  reactions: [],
  created_at: 1,
  updated_at: 1,
};
const chat = {
  id: "chat",
  workspace_id: "shop",
  state: "open",
  agent_ids: ["agent"],
  agent_access: "chat",
  active: [run],
};
const page = ["messages.list", { conversation_id: "chat", limit: 40 }];
const approval: Approval = {
  id: "apr_file",
  workspace_id: "shop",
  state: "pending",
  effect: "write",
  actor: { kind: "agent", agent_id: "agent", run_id: "run" },
  agents: ["agent"],
  created_at: 1,
  updated_at: 1,
  expires_at: Number.MAX_SAFE_INTEGER,
  because: "",
  title: "Packing",
  summary: "Write sample.txt",
  tool: "files.write",
  facts: { bound: "first" },
  input: { path: "sample.txt", text: "Sample order" },
};
let dom: Document;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), { setTimeout, clearTimeout, HTMLIFrameElement: class {} }),
  );
  vi.stubGlobal("getComputedStyle", () => ({ animationName: "none", display: "block" }));
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  notifyManager.setScheduler(queueMicrotask);
  client.setQueryData(["people.me", {}], { role: "owner", host_owner: false });
  client.setQueryData(["conversations.get", { id: "chat" }], chat);
  client.setQueryData(["runs.get", { id: "run" }], run);
  client.setQueryData(page, [message]);
  client.setQueryData(["approvals.list", { state: "pending" }], [approval]);
});
afterEach(async () => {
  await act(async () => root.unmount());
  client.clear();
  notifyManager.setScheduler((callback) => setTimeout(callback, 0));
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});
const render = (children: ReactNode) =>
  act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <TipProvider>{children}</TipProvider>
      </QueryClientProvider>,
    ),
  );
const home = () => render(<HeldQuestion run={run} wait={wait} />);
const buttons = (label: string) => dom.body.find((e) => e.tagName === "BUTTON" && e.textContent === label);
const links = () => dom.body.find((e) => e.tagName === "A").map((e) => e.getAttribute("href"));
const click = (label: string) => act(async () => dispatch(dom.body, buttons(label)[0]!, "click"));

it("shares a pending answer with the original chat, including a return before confirmation", async () => {
  read.mockResolvedValueOnce(message);
  const pending = Promise.withResolvers<void>();
  send.mockReturnValueOnce(pending.promise);
  await home();
  expect(dom.body.textContent).toContain(question.text);
  expect(dom.body.textContent).toContain("It does not approve any action");
  expect(links()).toEqual(["/chat/chat?message=msg"]);
  await click("Small");
  await render(
    <Question part={question} message={message} reactionScope={questionScope("owner", message)} />,
  );
  expect(buttons("Large")[0]?.getAttribute("disabled")).not.toBeNull();
  await home();
  await click("Large");
  await act(async () => pending.resolve());
  expect(send).toHaveBeenCalledExactlyOnceWith("messages.answer", { id: question.id, answer: "Small" });
  expect(buttons("Large")).toHaveLength(0);
});

it("keeps a lost answer closed through a wrong-agent read and shows the competing Hindi decision", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  send.mockRejectedValueOnce(new EngineError({ code: "uncertain", message: "Lost reply" }));
  read
    .mockResolvedValueOnce(message)
    .mockResolvedValueOnce({ ...message, sender: { kind: "agent", agent_id: "other" } })
    .mockResolvedValueOnce({
      ...message,
      parts: [{ ...question, answer: "बड़ा डिब्बा", answered_by: { kind: "owner" } }],
    });
  await home();
  await click("Small");
  expect(buttons("Large")).toHaveLength(0);
  const check = dom.body.find((el) => el.getAttribute("role") === "status")[0]!;
  expect(check.textContent).toContain("इस सवाल की स्थिति जाँची नहीं जा सकी");
  await click("देखें कि जवाब मिला या नहीं");
  expect(dom.body.textContent).toContain("बड़ा डिब्बा");
  expect(dom.body.textContent).not.toContain("Small");
  expect(buttons("Large")).toHaveLength(0);
  expect(send).toHaveBeenCalledTimes(1);
  expect(read.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["messages.get", { id: "msg" }],
    ["messages.get", { id: "msg" }],
    ["messages.get", { id: "msg" }],
  ]);
});

it.each([
  { agent_access: "view" },
  { active: [] },
  { state: "archived" },
  { channel_state: "archived" },
  { workspace_id: "other" },
  { origin: "history_import" },
])("offers no Home answer after a change to the chat %o", async (change) => {
  client.setQueryData(["conversations.get", { id: "chat" }], { ...chat, ...change });
  await home();
  expect(buttons("Small")).toHaveLength(0);
  expect(dom.body.find((e) => e.tagName === "INPUT")).toHaveLength(0);
  expect(send).not.toHaveBeenCalled();
});

it.each([{ workspace_id: "other" }, { run_id: "other" }, { sender: { kind: "owner" } }, { parts: [] }])(
  "never turns a shortened title or an unrelated message into an answer form %o",
  async (change) => {
    client.setQueryData(page, [{ ...message, ...change }]);
    await home();
    expect(links()).toEqual(["/chat/chat"]);
    expect(dom.body.textContent).not.toContain(question.text);
    expect(dom.body.find((e) => e.tagName === "INPUT")).toHaveLength(0);
  },
);

function Queue({ history }: { history?: Approval[] }) {
  const { list, count, pending } = useWaiting(history);
  return (
    <>
      <p>
        {count} waiting, {pending.length} available
      </p>
      {list.map((a) => (
        <ApprovalCard key={a.id} approval={a} />
      ))}
    </>
  );
}

it("blocks an overlapping panel refusal and removes a settled request from stale queue and batch counts", async () => {
  const pending = Promise.withResolvers<Approval>();
  send.mockReturnValueOnce(pending.promise);
  const settled = { ...approval, state: "done" as const };
  read.mockResolvedValue(settled);
  await render(
    <>
      <Queue />
      <ApprovalCard approval={approval} all />
    </>,
  );
  const approve = buttons("Yes, do it")[1]!;
  const decline = buttons("No")[0]!;
  expect(approve && decline).toBeDefined();
  await act(async () => {
    dispatch(dom.body, approve, "click");
    dispatch(dom.body, decline, "click");
  });
  expect(send).toHaveBeenCalledTimes(1);
  expect(send.mock.calls[0]?.[1]).toMatchObject({
    id: approval.id,
    approve: true,
    seen: "first",
    remember: "no",
  });
  await act(async () => pending.resolve(settled));
  expect(dom.body.textContent).toContain("0 waiting, 0 available");
  expect(dom.body.textContent).toContain("Done");
  expect(buttons("No")).toHaveLength(0);
});

it("checks an approved command without replaying it and links the verified result to work", async () => {
  const command = {
    ...approval,
    tool: "terminals.run",
    input: { command: "sample" },
    state: "approved" as const,
  };
  read.mockResolvedValueOnce({ ...command, state: "done", result: { id: "term_sample" } });
  await render(<ApprovalCard approval={command} all />);
  expect(dom.body.textContent).toContain("Approved, awaiting result");
  expect(links()).toEqual(["/chat/chat"]);
  await click("Check the result");
  expect(dom.body.textContent).toContain("Command started");
  expect(links()).toEqual(["/files?terminal=term_sample", "/chat/chat"]);
  expect(read).toHaveBeenCalledExactlyOnceWith("approvals.get", { id: command.id });
  expect(send).not.toHaveBeenCalled();
});

it("retains the server's expiry in Hindi and hides an unrelated run", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  client.setQueryData(["runs.get", { id: "run" }], { ...run, agent_id: "other" });
  client.setQueryData(["approvals.get", { id: approval.id }], { ...approval, state: "expired" });
  await render(<Queue />);
  expect(dom.body.textContent).toContain("इस अनुरोध का समय खत्म हो गया है");
  expect(dom.body.textContent).toContain("0 waiting, 0 available");
  expect(links()).toEqual([]);
  expect(send).not.toHaveBeenCalled();
});

it("drops both the answer and reaction controls when a paired device loses chat access", async () => {
  await home();
  expect(buttons("Small")).toHaveLength(1);
  await act(async () => {
    client.setQueryData(["people.me", {}], {
      role: "member",
      device_id: "sample",
      agents: { agent: "view" },
      may: ["messages.get", "messages.list", "messages.answer", "conversations.get"],
    });
  });
  expect(buttons("Small")).toHaveLength(0);
  expect(dom.body.textContent).not.toContain("Answer with a reaction");
  await render(<ApprovalCard approval={approval} all />);
  expect(buttons("Yes, do it")).toHaveLength(0);
  expect(buttons("No")).toHaveLength(0);
  expect(links()).toEqual([]);
  expect(send).not.toHaveBeenCalled();
});

it("uses matching history ahead of a delayed pending list without importing other requests", async () => {
  const declined = { ...approval, state: "declined" as const, answer_note: "Keep the first draft" };
  await render(
    <Queue
      history={[
        declined,
        { ...declined, workspace_id: "other", answer_note: "Foreign decline" },
        { ...declined, id: "other", answer_note: "Another decline" },
      ]}
    />,
  );
  expect(dom.body.textContent).toContain("0 waiting, 0 available");
  expect(dom.body.textContent).toContain("Keep the first draft");
  expect(dom.body.textContent).not.toMatch(/Foreign decline|Another decline/);
  expect(links()).toEqual(["/chat/chat"]);
  expect(buttons("No")).toHaveLength(0);
  expect(send).not.toHaveBeenCalled();
});

it("checks a lost refusal once and keeps the server decision after the panel closes", async () => {
  send.mockRejectedValueOnce(new EngineError({ code: "uncertain", message: "Lost reply" }));
  read.mockResolvedValue({ ...approval, state: "withdrawn" });
  await render(
    <>
      <Queue />
      <ApprovalCard approval={approval} all />
    </>,
  );
  await click("No");
  await render(<Queue />);
  expect(dom.body.textContent).toContain("No longer needed");
  expect(buttons("Yes, do it")).toHaveLength(0);
  expect(send).toHaveBeenCalledExactlyOnceWith(
    "approvals.answer",
    expect.objectContaining({ id: approval.id, approve: false }),
  );
  expect(read).toHaveBeenCalledExactlyOnceWith("approvals.get", { id: approval.id });
});

it("checks a lost panel answer even if the owner already returned to the queue", async () => {
  const pending = Promise.withResolvers<Approval>();
  send.mockReturnValueOnce(pending.promise);
  const check = Promise.withResolvers<Approval>();
  read.mockReturnValueOnce(check.promise);
  await render(
    <>
      <Queue />
      <ApprovalCard approval={approval} all />
    </>,
  );
  await act(async () => dispatch(dom.body, buttons("No")[1]!, "click"));
  await render(<Queue />);
  await act(async () => pending.reject(new EngineError({ code: "uncertain", message: "Lost reply" })));
  expect(buttons("Yes, do it")).toHaveLength(0);
  await act(async () => check.resolve({ ...approval, state: "declined" }));
  expect(dom.body.textContent).toContain("You said no");
  expect(read).toHaveBeenCalledExactlyOnceWith("approvals.get", { id: approval.id });
  expect(send).toHaveBeenCalledTimes(1);
});

it("leaves a timed-out question open for review only after reading the exact message", async () => {
  send.mockRejectedValueOnce(new EngineError({ code: "timeout", message: "No reply" }));
  const check = Promise.withResolvers<Message>();
  read.mockResolvedValueOnce(message).mockReturnValueOnce(check.promise);
  await home();
  await click("Large");
  expect(buttons("Small")).toHaveLength(0);
  expect(read.mock.calls[1]?.slice(0, 2)).toEqual(["messages.get", { id: message.id }]);
  await act(async () => check.resolve(message));
  expect(dom.body.textContent).toContain("This question is still open");
  expect(buttons("Small")).toHaveLength(1);
  expect(send).toHaveBeenCalledTimes(1);
});

it("checks a stale option against the exact message before sending and shows the other answer", async () => {
  read.mockResolvedValue({ ...message, parts: [{ ...question, answer: "Medium" }] });
  await home();
  await click("Small");
  expect(dom.body.textContent).toContain("Medium");
  expect(buttons("Large")).toHaveLength(0);
  expect(send).not.toHaveBeenCalled();
});

it("shows changed options for a fresh choice without submitting the old one", async () => {
  read.mockResolvedValue({ ...message, parts: [{ ...question, options: ["Red", "Blue"] }] });
  await home();
  await click("Small");
  expect(buttons("Small")).toHaveLength(0);
  expect(buttons("Red")).toHaveLength(1);
  expect(send).not.toHaveBeenCalled();
});

it("ignores an open read after the owner left that question", async () => {
  const slow = Promise.withResolvers<Message>();
  read.mockReturnValueOnce(slow.promise);
  await home();
  await click("Large");
  await render(null);
  await act(async () => slow.resolve(message));
  expect(send).not.toHaveBeenCalled();
});

it("names the same side chat on the question and the file review without visiting it", async () => {
  client.setQueryData(["conversations.get", { id: "chat" }], {
    ...chat,
    kind: "side",
    title: "Labels",
    parent_id: "main",
  });
  await home();
  expect(dom.body.textContent).toContain("Side chat · Labels");
  await render(<ApprovalCard approval={approval} all />);
  expect(dom.body.textContent).toContain("Side chat · Labels");
  expect(dom.body.textContent).toContain("sample.txt");
  expect(links()).toEqual(["/chat/chat"]);
  expect(send).not.toHaveBeenCalled();
});
