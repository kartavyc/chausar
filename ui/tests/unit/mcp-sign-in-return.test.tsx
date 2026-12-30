import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { McpServer } from "@/contracts";
import type { Signal } from "@/engine";
import { usePluginSignIn } from "@/features/connections/plugin-sign-in";
import { useSignInReturn } from "@/features/connections/sign-in-return";
import { Document } from "./fake-dom";

const context = vi.hoisted(() => ({ engine: vi.fn(), call: vi.fn(), workspace: vi.fn() }));
vi.mock("@/engine", () => ({
  useEngine: context.engine,
  useCall: context.call,
  useWorkspace: context.workspace,
  useOp: () => ({ refetch: vi.fn() }),
}));
vi.mock("@/kit", () => ({}));
vi.mock("@/i18n", () => ({}));

const endpoint = "https://api.hindsight.ai/mcp";
const approved = "https://api.hindsight.ai/oauth/authorize";
const first = "return_" + "1".repeat(32);
const second = "return_" + "2".repeat(32);
const roots: (() => Promise<void>)[] = [];

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});
afterEach(async () => {
  for (const close of roots.splice(0)) await close();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

// Independent window hosts and engine feeds. Both computers deliberately use
// the same workspace, account ID, destination and saved revision.
async function desk(label: string, request = first, login = approved) {
  const page = new Document();
  const invoke = vi.fn(async (_command: string, _args: { action: string; request: string }) => {});
  const open = vi.fn();
  const view = Object.assign(new EventTarget(), {
    document: page,
    HTMLIFrameElement: class {},
    __CHAUSAR_NATIVE__: true,
    __TAURI__: { webview: { getCurrentWebview: () => ({ label }) }, core: { invoke } },
    open,
  });
  page.defaultView = view;
  const account: McpServer = {
    id: "mcp_notes",
    workspace_id: "ws_studio",
    title: "Notes",
    name: "notes",
    transport: { kind: "http", url: endpoint },
    origin: "import:plugin",
    enabled: true,
    state: "added",
    signed_in: false,
    tools: [],
    own_client: false,
    last_error: null,
    created_at: 1,
    updated_at: 1,
  };
  const ready: McpServer = { ...account, signed_in: true, state: "ready", updated_at: 2 };
  const listeners = new Set<(signal: Signal) => Promise<void>>();
  const call = vi.fn(async (op: string) => {
    if (op === "mcp.list") return [account];
    if (op === "mcp.sign_in") return { open_url: login, return_id: request };
    throw new Error(op);
  });
  const engine = {
    status: { state: "online" },
    onReset: vi.fn(() => () => {}),
    onStatus: vi.fn(() => () => {}),
    onSignal: vi.fn((_channel: string, f: (signal: Signal) => Promise<void>) => {
      listeners.add(f);
      return () => listeners.delete(f);
    }),
    confirmSubscriptions: vi.fn(async () => true),
    call: vi.fn(async () => [ready]),
  };
  let workspace = account.workspace_id;
  function select() {
    vi.stubGlobal("window", view);
    vi.stubGlobal("document", page);
    context.engine.mockReturnValue(engine);
    context.call.mockReturnValue(call);
    context.workspace.mockReturnValue({ id: workspace });
  }
  select();
  const root = createRoot(page.body as unknown as HTMLElement);
  let review!: ReturnType<typeof usePluginSignIn>;
  function Review() {
    const handoff = useSignInReturn(endpoint);
    review = usePluginSignIn({ url: endpoint, host: "api.hindsight.ai", fields: [], login: true }, handoff);
    return null;
  }
  const render = async () => {
    select();
    await act(() => root.render(<Review />));
  };
  await render();
  const close = async () => {
    select();
    await act(() => root.unmount());
  };
  roots.push(close);
  return {
    engine,
    ready,
    invoke,
    open,
    view,
    actions: () => invoke.mock.calls.map(([, args]) => args.action),
    start: async (reopen = false, next = request) => {
      request = next;
      select();
      await act(() => review.start(account.id, reopen ? review.pending?.link : undefined));
    },
    signal: async (changes: Partial<Signal> = {}) => {
      select();
      const message = {
        workspace_id: account.workspace_id,
        channel: account.id,
        kind: "mcp_signed_in",
        data: { return_id: request, updated_at: 2 },
        ...changes,
      };
      await Promise.all([...listeners].map((f) => f(message)));
    },
    switchWorkspace: () => {
      workspace = "ws_other";
      return render();
    },
    close,
  };
}

it("returns once to the requesting secondary desk even with two computers and a reopened tab", async () => {
  const a = await desk("main");
  const b = await desk("main-2", second);
  await a.start();
  await b.start();
  await b.start(true);
  expect(b.open).toHaveBeenCalledTimes(2);
  expect(b.engine.onSignal).toHaveBeenCalledTimes(1);
  await a.signal({ data: { return_id: second, updated_at: 2 } });
  await b.signal({ channel: "mcp_other" });
  await b.signal({ workspace_id: "ws_other" });
  await b.signal({ kind: "updated" });
  expect(a.engine.call).not.toHaveBeenCalled();
  expect(b.engine.call).not.toHaveBeenCalled();
  await b.signal();
  await b.signal();
  expect(b.engine.call).toHaveBeenCalledExactlyOnceWith("mcp.list", {}, { workspace: "ws_studio" });
  expect(b.invoke.mock.calls).toEqual([
    ["mcp_return", { action: "arm", request: second }],
    ["mcp_return", { action: "finish", request: second }],
  ]);
  expect(a.actions()).toEqual(["arm"]);
  await a.signal();
  expect(a.actions()).toEqual(["arm", "finish"]);
});

it("requires the second click for another sign-in origin and never arms a web or compact window", async () => {
  const a = await desk("main", first, "https://login.example/continue");
  await a.start();
  await a.signal();
  expect(a.open).not.toHaveBeenCalled();
  expect(a.invoke).not.toHaveBeenCalled();
  await a.start(true);
  await a.signal();
  expect(a.actions()).toEqual(["arm", "finish"]);
  for (const label of ["main", "compact", "main-preview"]) {
    const b = await desk(label);
    b.view.__CHAUSAR_NATIVE__ = label !== "main";
    await b.start();
    await b.signal();
    expect(b.invoke).not.toHaveBeenCalled();
  }
});

it("a new attempt on the same account supersedes the old one, even if the old signal arrives first", async () => {
  const a = await desk("main");
  await a.start();
  await a.start(false, second);
  await a.signal({ data: { return_id: first, updated_at: 2 } });
  expect(a.engine.call).not.toHaveBeenCalled();
  await a.signal();
  expect(a.invoke).toHaveBeenLastCalledWith("mcp_return", { action: "finish", request: second });
});

it("ignores expired completions even if a sleeping window has not run its timer", async () => {
  const a = await desk("main");
  await a.start();
  vi.setSystemTime(Date.now() + 600_000);
  await a.signal();
  expect(a.engine.call).not.toHaveBeenCalled();
  expect(a.actions()).toEqual(["arm", "cancel"]);
});

it.each(["close", "workspace", "pagehide", "timeout", "restart"])(
  "drops a late success after %s, even during the final account check",
  async (reason) => {
    const a = await desk("main-3");
    const delayed = Promise.withResolvers<McpServer[]>();
    a.engine.call.mockReturnValueOnce(delayed.promise);
    await a.start();
    const checking = a.signal();
    expect(a.engine.call).toHaveBeenCalledTimes(1);
    if (reason === "close") await a.close();
    if (reason === "workspace") await a.switchWorkspace();
    if (reason === "pagehide") a.view.dispatchEvent(new Event("pagehide"));
    if (reason === "timeout") await act(async () => vi.advanceTimersByTimeAsync(600_000));
    if (reason === "restart") await a.start(false, second);
    delayed.resolve([a.ready]);
    await checking;
    expect(a.actions()).toEqual(reason === "restart" ? ["arm", "cancel", "arm"] : ["arm", "cancel"]);
  },
);

it.each([
  { enabled: false },
  { restricted: true },
  { signed_in: false },
  { updated_at: 3 },
  { id: "mcp_other" },
  { workspace_id: "ws_other" },
  { state: "failed" as const },
  { transport: { kind: "http" as const, url: "https://another.example/mcp" } },
])("does not return to a changed account %o", async (change) => {
  const a = await desk("main");
  await a.start();
  a.engine.call.mockResolvedValueOnce([{ ...a.ready, ...change }]);
  await a.signal();
  expect(a.actions()).toEqual(["arm", "cancel"]);
});
