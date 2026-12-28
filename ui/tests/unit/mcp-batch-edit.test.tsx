import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Approval, Facts, Shown } from "@/contracts";
import { ApprovalCard } from "@/features/approvals/card";
import { batchChoices, sameBatchReview, withoutActions } from "@/features/approvals/mcp-batch-edit";
import { TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, Element } from "./fake-dom";

type Input = { session_id: string; tools: { tool_slug: string; arguments: Record<string, string> }[] };
const { answer, preview, asked, access } = vi.hoisted(() => ({
  answer: vi.fn(),
  preview: vi.fn(),
  asked: vi.fn(),
  access: { owner: true },
}));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "workspace", currency: "INR" }),
  useAction: (op: string) => ({ mutate: (input: unknown) => answer(op, input) }),
  useOp: (op: string, input: { input: unknown }, opts?: { enabled?: boolean; topics?: string[] }) => {
    if (op !== "approvals.preview" || !opts?.enabled) return {};
    asked(input, opts.topics);
    return preview(input.input);
  },
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  useCall: () => vi.fn(),
  useEvents: () => {},
  useFileUrl: () => ({}),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => access.owner, useCan: () => () => false }));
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

const mail = (to: string) => ({ tool_slug: "GMAIL_SEND_EMAIL", arguments: { to, body: "Same words" } });
const chat = { tool_slug: "SLACK_SEND_MESSAGE", arguments: { channel: "C123", text: "Team note" } };
const original: Input = {
  session_id: "synthetic-session",
  // The first and last are identical, so only the place tells them apart.
  tools: [mail("same@example.test"), chat, mail("other@example.test"), mail("same@example.test")],
};
/** What the engine would bind for this input. */
function look(input: Input): Facts {
  const shown: Shown[] = [
    { label: "Server", text: "Studio" },
    { label: "MCP action", text: "COMPOSIO_MULTI_EXECUTE_TOOL", digest: "installation" },
    { label: "Session id", text: "[redacted]", written: true },
    ...input.tools.flatMap(({ tool_slug, arguments: a }) => [
      { label: "Batch action", text: tool_slug },
      a.to ? { label: "To", text: a.to } : { label: "Chat channel", text: a.channel! },
      { label: "Message", text: (a.body ?? a.text)! },
    ]),
    { label: "MCP address", text: "https://tools.example.invalid/mcp" },
  ];
  const bound = JSON.stringify(input);
  return { effect: "admin", connector: "mcp", object_id: "access", content: "routing", bound, shown };
}
const request: Approval = {
  id: "ask",
  workspace_id: "workspace",
  tool: "mcp.studio.composio_multi_execute_tool",
  title: "Use a connected tool",
  summary: "Use a batch",
  effect: "admin",
  state: "pending",
  because: "",
  input: original,
  facts: look(original),
  actor: { kind: "agent", agent_id: "agent", run_id: "run" },
  agents: [],
  created_at: 1,
  updated_at: 2,
  expires_at: Number.MAX_SAFE_INTEGER,
};

it("removes only the chosen place and accepts only the same review without it", () => {
  expect(batchChoices(request)?.actions).toHaveLength(4);
  expect(withoutActions(original, [])).toBe(original);
  const left = withoutActions(original, [3]) as Input;
  expect(left).toEqual({ ...original, tools: original.tools.slice(0, 3) });
  expect(original.tools).toHaveLength(4);
  const facts = look(left);
  expect(sameBatchReview(request, [3], facts)).toBe(true);
  expect(sameBatchReview(request, [2], facts)).toBe(false);
  expect(sameBatchReview(request, [0, 1, 2, 3], facts)).toBe(false);
  const row = (label: string, patch: Partial<Shown>) => ({
    ...facts,
    shown: facts.shown!.map((s) => (s.label === label ? { ...s, ...patch } : s)),
  });
  for (const changed of [
    { ...facts, object_id: "other grant" },
    { ...facts, content: "other routing" },
    { ...facts, effect: "send" as const },
    { ...facts, bound: null },
    row("MCP action", { digest: "new revision" }),
    row("Server", { text: "Other" }),
    row("Message", { text: "Rewritten" }),
    row("Batch action", { digest: "new nested tool" }),
    row("MCP address", { text: "https://other.example.invalid/mcp" }),
  ])
    expect(sameBatchReview(request, [3], changed)).toBe(false);
});

it("offers no choice for one action or a call that does not match its review", () => {
  const one = { ...original, tools: [chat] };
  for (const [input, facts] of [
    [one, look(one)],
    [{ ...original, tools: original.tools.toReversed().slice(1) }, request.facts],
    [{ ...original, tools: original.tools.toSpliced(1, 1, mail("x@example.test")) }, request.facts],
    [{ ...original, tools: "all" }, request.facts],
    [null, request.facts],
    [original, { ...request.facts, bound: null }],
  ] as [unknown, Facts][])
    expect(batchChoices({ ...request, input, facts })).toBeUndefined();
});

// The checkbox asks whether it stands in a form. None does here.
Object.assign(Element.prototype, { closest: () => null });
let root: ReturnType<typeof createRoot>;
let host: Element;
const initial = prefs.get();
beforeEach(() => {
  vi.useFakeTimers();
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
  vi.stubGlobal("getComputedStyle", () => ({ animationName: "none", display: "block" }));
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  access.owner = true;
  prefs.set({ ...initial, language: "en" });
  preview.mockImplementation((input: Input) => ({ data: look(input) }));
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(initial);
  vi.unstubAllGlobals();
  vi.resetAllMocks();
  vi.useRealTimers();
});
const render = (a = request) =>
  act(() =>
    root.render(
      <TipProvider>
        <ApprovalCard approval={a} said />
      </TipProvider>,
    ),
  );
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
/** The edit settles, the engine looks, and the new set stays on the screen long enough to be read. */
const read = async () => {
  for (const ms of [300, 50, 1600, 50]) await wait(ms);
};
const press = (el?: Element) =>
  act(async () => {
    expect(el, host.textContent).toBeDefined();
    dispatch(host, el!, "click", { button: 0 });
  });
const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
const boxes = () => host.find((el) => el.getAttribute("role") === "checkbox");
const off = (el?: Element) => el?.attributes.has("disabled") || el?.getAttribute("aria-disabled") === "true";

it.each(["en", "hi"] as const)(
  "sends the exact remaining batch only after its own review in %s",
  async (language) => {
    const hi = language === "hi";
    prefs.set({ ...initial, language });
    await render();
    await press(button(hi ? "कार्रवाइयाँ चुनें" : "Choose actions"));
    expect(boxes()).toHaveLength(4);
    expect(host.textContent).not.toContain("synthetic-session");
    await press(boxes()[3]);
    // Not looked at yet: neither the old set nor a yes to it stands under the new choice.
    expect(host.textContent).toContain(hi ? "आपके बदलाव देखे जा रहे हैं" : "Checking your changes");
    expect(host.textContent).not.toContain("Same words");
    await press(button(hi ? "सभी 4 को एक बार मंज़ूर करें" : "Approve all 4 once"));
    expect(answer).not.toHaveBeenCalled();
    await wait(300);
    expect(asked).toHaveBeenLastCalledWith(
      { id: "ask", input: { ...original, tools: original.tools.slice(0, 3) } },
      ["mcp_servers", "policies"],
    );
    expect(host.textContent).toContain(hi ? "4 में से 1 हटाई गईं" : "Removed 1 of 4");
    expect(host.textContent).not.toContain("synthetic-session");
    const yes = hi ? "सभी 3 को एक बार मंज़ूर करें" : "Approve all 3 once";
    // The new set has only just appeared.
    await press(button(yes));
    expect(answer).not.toHaveBeenCalled();
    await read();
    await press(button(yes));
    const input = { ...original, tools: original.tools.slice(0, 3) };
    expect(answer).toHaveBeenCalledExactlyOnceWith("approvals.answer", {
      id: "ask",
      approve: true,
      remember: "no",
      limits: undefined,
      input,
      seen: JSON.stringify(input),
      note: hi
        ? "मैंने 4 कार्रवाइयों में से ये हटा दीं: 4। इन्हें मंज़ूरी नहीं मिली।"
        : "I removed these actions from the batch of 4: 4. They were not approved.",
    });
  },
);

it("keeps the last action, and putting all of them back approves the original request", async () => {
  await render();
  await press(button("Choose actions"));
  for (const i of [0, 2, 3]) await press(boxes()[i]);
  expect(boxes().map(off)).toEqual([false, true, false, false]);
  await press(boxes()[1]);
  await read();
  // One message left reads as that message, with its own verb.
  expect(button("Send it")).toBeDefined();
  expect(host.textContent).toContain("Chat message requested through a connected tool");
  for (const i of [3, 0, 2]) await press(boxes()[i]);
  await read();
  await press(button("Approve all 4 once"));
  expect(answer.mock.calls[0]?.[1]).toMatchObject({ approve: true, seen: request.facts.bound });
  expect(answer.mock.calls[0]?.[1]).toMatchObject({ input: undefined, note: undefined });
});

it("approves nothing when the engine refuses the set, reads it differently, or the request moves on", async () => {
  await render();
  await press(button("Choose actions"));
  preview.mockReturnValue({ error: { code: "denied", message: "A rule refuses this." } });
  await press(boxes()[0]);
  await read();
  expect(host.textContent).toContain("A rule refuses this.");
  expect(host.textContent).not.toContain("Same words");
  await press(button("Approve all 4 once"));
  preview.mockImplementation((input: Input) => ({ data: { ...look(input), object_id: "other grant" } }));
  await press(boxes()[1]);
  await read();
  expect(host.textContent).toContain("The request changed.");
  await press(button("Approve all 2 once"));
  preview.mockImplementation((input: Input) => ({ data: look(input) }));
  await render({ ...request, updated_at: 3, facts: { ...request.facts, bound: "moved on" } });
  await read();
  expect(boxes()).toHaveLength(0);
  expect(host.textContent).toContain("The request changed.");
  await press(button("Approve all 2 once"));
  expect(answer).not.toHaveBeenCalled();
  // Declining is still one press, and never carries an edited call.
  await press(button("No"));
  expect(answer.mock.calls[0]?.[1]).toMatchObject({ approve: false, input: undefined, note: undefined });
});

it("shows what was approved once answered, and offers no choice to anyone but the owner", async () => {
  await render();
  await press(button("Choose actions"));
  await press(boxes()[3]);
  await read();
  const input = withoutActions(original, [3]) as Input;
  await render({ ...request, state: "approved", updated_at: 3, input, facts: look(input) });
  expect(host.textContent).not.toContain("The request changed.");
  expect(boxes()).toHaveLength(0);
  await act(() => root.unmount());
  root = createRoot(host as unknown as HTMLElement);
  access.owner = false;
  await render();
  expect(button("Choose actions")).toBeUndefined();
});
