import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Approval } from "@/contracts";
import { ApprovalCard } from "@/features/approvals/card";
import { executorPaths } from "@/features/approvals/executor";
import { TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const { call, answer, access } = vi.hoisted(() => ({
  call: vi.fn(),
  answer: vi.fn(),
  access: { host: true },
}));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "workspace", currency: "INR" }),
  useAction: (op: string) => ({ mutate: (input: unknown) => answer(op, input) }),
  useOp: (op: string) => (op === "people.me" ? { data: { host_owner: access.host } } : {}),
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  useCall: () => call,
  useEvents: () => {},
  useFileUrl: () => ({}),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => true, useCan: () => () => false }));
vi.mock("@/features/agents/use-agents", () => ({
  Face: () => null,
  useWho: () => ({ actor: () => "Sample agent", agentOf: () => undefined }),
}));
vi.mock("@/features/permissions/grant", () => ({ useWideAsk: () => false, GrantAsked: () => null }));
vi.mock("@/kit/time", async (load) => ({
  ...(await load<typeof import("@/kit/time")>()),
  useNow: Date.now,
  Time: () => null,
}));

const path = "tools.demo.renameNote";
const shown = [
  { label: "Server", text: "Studio" },
  { label: "MCP action", text: "call", digest: "installation" },
  { label: "Batch action", text: path, digest: "reader" },
  { label: "Calls", text: "Original private input", written: true },
];
const request: Approval = {
  id: "ask",
  workspace_id: "workspace",
  tool: "mcp.desk.call",
  title: "Use a connected tool",
  summary: "Use mcp.desk.call",
  effect: "admin",
  state: "pending",
  because: "",
  input: { calls: { path, input: { text: "Original private input" } } },
  facts: { connector: "mcp", object_id: "access", bound: "version", effect: "admin", shown },
  actor: { kind: "agent", agent_id: "agent", run_id: "run" },
  agents: [],
  created_at: 1,
  updated_at: 2,
  expires_at: Number.MAX_SAFE_INTEGER,
};

let root: ReturnType<typeof createRoot>;
let host: Element;
const initial = prefs.get();
beforeEach(() => {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    setTimeout,
    clearTimeout,
    HTMLIFrameElement: class {},
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("requestAnimationFrame", setTimeout);
  vi.stubGlobal("cancelAnimationFrame", clearTimeout);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  access.host = true;
  prefs.set({ ...initial, language: "en" });
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(initial);
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});
const render = (a = request) =>
  act(() =>
    root.render(
      <TipProvider>
        <ApprovalCard approval={a} said />
      </TipProvider>,
    ),
  );
const click = (label: string) =>
  act(async () => {
    const target = host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
    expect(target, host.textContent).toBeDefined();
    dispatch(host, target!, "click", { button: 0 });
  });

it.each(["en", "hi"] as const)(
  "keeps the real one-time answer separate from the explicit lookup in %s",
  async (language) => {
    prefs.set({ ...initial, language });
    call.mockResolvedValue([{ path, description: "<script>untrusted</script>" }]);
    await render();
    expect(call).not.toHaveBeenCalled();
    await click(language === "hi" ? "Executor की कार्रवाइयाँ देखें" : "Look up Executor actions");
    expect(call).toHaveBeenCalledExactlyOnceWith(
      "mcp.executor_describe",
      { id: "ask", seen: "version" },
      expect.any(AbortSignal),
    );
    expect(answer).not.toHaveBeenCalled();
    expect(host.textContent).toContain("<script>untrusted</script>");
    expect(host.find((el) => el.tagName === "SCRIPT")).toHaveLength(0);
    expect(host.textContent).toContain("Original private input");
    await click(language === "hi" ? "एक बार अनुमति दें" : "Allow once");
    expect(answer).toHaveBeenCalledExactlyOnceWith(
      "approvals.answer",
      expect.objectContaining({
        id: "ask",
        approve: true,
        remember: "no",
        input: undefined,
        seen: "version",
      }),
    );
  },
);

it("drops stale replies, wrong paths, and requester-supplied labels", async () => {
  let finish!: (value: unknown) => void;
  call.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  await render();
  await click("Look up Executor actions");
  const next = { ...request, facts: { ...request.facts, bound: "changed" } };
  await render(next);
  expect(call.mock.calls[0]?.[2].aborted).toBe(true);
  await act(async () => finish([{ path, description: "old description" }]));
  expect(host.textContent).not.toContain("old description");
  call.mockResolvedValueOnce([{ path: "tools.demo.other", description: "wrong description" }]);
  await click("Look up Executor actions");
  expect(host.textContent).toContain("Could not check every path");
  expect(host.textContent).not.toContain("wrong description");
  expect(answer).not.toHaveBeenCalled();
  access.host = false;
  await render(next);
  expect(host.textContent).not.toContain("Look up Executor actions");
  expect(
    executorPaths({
      ...request,
      facts: { ...request.facts, shown: shown.map((line) => ({ ...line, written: true })) },
    }),
  ).toBeUndefined();
});
