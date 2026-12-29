import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Approval } from "@/contracts";
import { ApprovalCard } from "@/features/approvals/card";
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
vi.mock("@/shell/role", () => ({ useOwner: () => access.host, useCan: () => () => false }));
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

const request: Approval = {
  id: "ask",
  workspace_id: "workspace",
  tool: "inbox.propose_reply_change",
  title: "Review a shared email reply or signature",
  summary: "Review a shared email reply or signature",
  effect: "write",
  state: "pending",
  because: "",
  input: { conversation: { thread_id: "mail", route: "route" } },
  facts: {
    account: "desk@example.test",
    connector: "mail",
    content: "snapshot",
    bound: "version",
    shown: [
      { label: "Reply title", text: "Dates" },
      { label: "Proposed reply", text: "<script>New dates</script>" },
    ],
  },
  actor: { kind: "agent", agent_id: "agent", run_id: "run" },
  agents: [],
  created_at: 1,
  updated_at: 2,
  expires_at: Number.MAX_SAFE_INTEGER,
};
const library = {
  account: "desk@example.test",
  revision: "snapshot",
  signature: "Private signature",
  replies: [
    { title: "Dates", body: "Previous dates" },
    { title: "Other", body: "Unrelated reply" },
  ],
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
  "shows only the matching change and approves it once in %s",
  async (language) => {
    prefs.set({ ...initial, language });
    call.mockResolvedValue(library);
    await render();
    expect(call).toHaveBeenCalledExactlyOnceWith(
      "inbox.reply_library",
      { thread_id: "mail", route: "route" },
      expect.any(AbortSignal),
    );
    expect(host.textContent).toContain("Previous dates");
    expect(host.textContent).toContain("<script>New dates</script>");
    expect(host.find((el) => el.tagName === "SCRIPT")).toHaveLength(0);
    expect(host.textContent).not.toMatch(/Private signature|Unrelated reply|Edit first|Send it/);
    expect(JSON.stringify(request)).not.toContain("Previous dates");
    await click(language === "en" ? "Save changes" : "बदलाव सहेजें");
    expect(answer).toHaveBeenCalledExactlyOnceWith(
      "approvals.answer",
      expect.objectContaining({
        approve: true,
        id: "ask",
        seen: "version",
        remember: "no",
        input: undefined,
      }),
    );
  },
);

it("keeps a stale or mismatched signature closed and never loads a member's copy", async () => {
  const signature = {
    ...request,
    facts: { ...request.facts, shown: [{ label: "Proposed signature", text: "New signature" }] },
  };
  access.host = false;
  await render(signature);
  expect(call).not.toHaveBeenCalled();
  access.host = true;
  call.mockResolvedValue({ ...library, revision: "changed" });
  await render(signature);
  expect(host.textContent).not.toContain("Private signature");
  await click("Save changes");
  expect(answer).not.toHaveBeenCalled();
  call.mockResolvedValue(library);
  await render({ ...signature, facts: { ...signature.facts, bound: "fresh" } });
  expect(host.textContent).toContain("Private signature");
  expect(host.textContent).not.toContain("Previous dates");
});
