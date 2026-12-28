import { act, useRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { Agent, Conversation, Me, Workspace } from "@/contracts";
import type { Engine } from "@/engine/client";
import { useDesktopRecentAgents, useRecentAgentFocus } from "@/shell/desktop-recent-agents";
import { readerKey, recentAgents, verifyRecentAgent } from "@/shell/recent-agents";
import { Document } from "./fake-dom";

const { call, current, engine, go, server, status } = vi.hoisted(() => {
  const status = { state: "online", version: "fixture" };
  const server = { id: "primary.test", url: "https://primary.test", token: "fixture" };
  const call = vi.fn<Engine["call"]>();
  return {
    call,
    current: vi.fn(() => server),
    engine: { call, getStatus: () => status, link: server },
    go: vi.fn(),
    server,
    status,
  };
});

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useCurrentServer: () => server,
  useEngine: () => engine,
  useHasAll: () => true,
  useStatus: () => status,
  useWorkspace: () => workspace,
  workspaceHere: () => workspace.id,
}));
vi.mock("@/engine/servers", async (load) => ({
  ...(await load<typeof import("@/engine/servers")>()),
  currentServer: current,
}));
vi.mock("@/shell/router", async (load) => ({
  ...(await load<typeof import("@/shell/router")>()),
  go: (path: string) => {
    go(path);
    window.location.pathname = path;
  },
  usePlace: () => ({ path: window.location.pathname }),
}));

const workspace = { id: "paper", state: "active" } as Workspace;
const member: Me = { role: "member", device_id: "fixture-device", workspaces: ["paper"] };
const agent = (id: string, changes: Partial<Agent> = {}) =>
  ({ id, workspace_id: "paper", name: "Agent " + id, state: "active", hidden: false, ...changes }) as Agent;
const chat = (id: string, agentId: string, last_at: number, changes: Partial<Conversation> = {}) =>
  ({
    id,
    workspace_id: "paper",
    state: "open",
    kind: "direct",
    agent_ids: [agentId],
    last_at,
    title: "Private title",
    preview: "Private reply",
    ...changes,
  }) as Conversation;
const destination = chat("cnv_newest", "writer", 30);
const target = { agent: "writer", chat: destination.id, name: "Agent writer" };

afterEach(() => {
  call.mockReset();
  current.mockReset();
  go.mockReset();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("ranks recent direct activity, limits one chat per visible agent and sends only a name and destination", () => {
  const roster = [
    agent("writer"),
    agent("hidden", { hidden: true }),
    agent("paused", { state: "paused" }),
    agent("muted", { reader_notify: "nothing" }),
    agent("other_space", { workspace_id: "other" }),
    ...["a", "b", "c", "d", "e"].map((id) => agent(id)),
  ];
  const rows = [
    chat("old_pin", "writer", 10, { pinned: true }),
    chat("wrong_space", "writer", 50, { workspace_id: "other" }),
    chat("hidden_chat", "hidden", 50),
    chat("paused_chat", "paused", 50),
    chat("muted_chat", "muted", 50),
    chat("other_space", "other_space", 50),
    chat("muted_thread", "writer", 50, { alerts_paused_until: 0 }),
    chat("snoozed_thread", "writer", 50, { alerts_paused_until: 1_001 }),
    chat("archived", "writer", 50, { state: "archived" }),
    chat("team", "writer", 50, { kind: "group" }),
    chat("member_memory", "writer", 50, { origin: "model-client:member:fixture" }),
    chat("private_api", "writer", 50, { origin: "model-client:fixture" }),
    chat("teaching", "writer", 50, { origin: "skill-teaching:fixture" }),
    chat("read_only", "writer", 50, { agent_access: "view" }),
    chat("unsafe", "writer", 50, { id: "../other" }),
    destination,
    ...["a", "b", "c", "d", "e"].map((id, i) => chat(id, id, 25 - i)),
  ];
  const result = recentAgents(member, workspace.id, roster, rows, 1_000);
  expect(result.map((row) => row.chat)).toEqual(["cnv_newest", "a", "b", "c", "d"]);
  expect(result[0]).toEqual(target);
  expect(recentAgents({ ...member, role: "viewer" }, workspace.id, roster, rows)).toEqual([]);
  expect(recentAgents({ ...member, workspaces: ["other"] }, workspace.id, roster, rows)).toEqual([]);
  expect(recentAgents({ ...member, agents: { writer: "view" } }, workspace.id, roster, rows)).toEqual([]);
});

it("requires fresh membership, the exact active chat and current write access before opening", async () => {
  const connection = { call: vi.fn<Engine["call"]>() };
  const signal = new AbortController().signal;
  const open = () => verifyRecentAgent(connection, workspace.id, readerKey(member), target, signal);
  const prepare = (chat: Conversation, last: Me) =>
    connection.call
      .mockReset()
      .mockResolvedValueOnce(member)
      .mockResolvedValueOnce([workspace])
      .mockResolvedValueOnce([agent("writer")])
      .mockResolvedValueOnce(chat)
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce(last);

  prepare(destination, member);
  expect(await open()).toBe(true);
  expect(connection.call.mock.calls.map(([op]) => op)).toEqual([
    "people.me",
    "workspaces.list",
    "agents.list",
    "conversations.get",
    "messages.list",
    "people.me",
  ]);
  expect(connection.call).toHaveBeenCalledWith(
    "messages.list",
    { conversation_id: destination.id, limit: 1 },
    { workspace: workspace.id, signal },
  );
  for (const invalid of [
    { ...destination, workspace_id: "other" },
    { ...destination, agent_ids: ["replacement"] },
    { ...destination, state: "archived" } as Conversation,
  ]) {
    prepare(invalid, member);
    expect(await open()).toBe(false);
    expect(connection.call).toHaveBeenCalledTimes(4);
  }
  prepare(destination, { ...member, device_id: "different-device" });
  expect(await open()).toBe(false);
  prepare(destination, { ...member, agents: { writer: "view" } });
  expect(await open()).toBe(false);
});

it("accepts the opaque key in the original server and focuses only its matching ready composer", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const doc = Object.assign(new Document(), { querySelector: () => null, hasFocus: () => true });
  vi.stubGlobal("document", doc);
  const reported = vi.fn();
  let pick: ((e: { payload: unknown }) => void) | undefined;
  const view = Object.assign(new EventTarget(), {
    HTMLIFrameElement: class {},
    location: new URL("tauri://localhost/"),
    setTimeout,
    setInterval,
    __TAURI__: {
      webview: { getCurrentWebview: () => ({ label: "main-2" }) },
      core: {
        invoke: async (op: string, args: unknown) => (op === "tray_recent_scope" ? 7 : reported(args)),
      },
      event: {
        listen: async (_event: string, receive: typeof pick, target: { target: string }) => {
          expect(target).toEqual({ target: "main-2" });
          pick = receive;
          return () => {
            pick = undefined;
          };
        },
      },
    },
  });
  vi.stubGlobal("window", view);
  doc.defaultView = view;
  call.mockImplementation(async (op) => {
    if (op === "people.me") return member as never;
    if (op === "workspaces.list") return [workspace] as never;
    if (op === "agents.list") return [agent("writer")] as never;
    if (op === "conversations.list") return [destination] as never;
    if (op === "conversations.get") return destination as never;
    if (op === "messages.list") return [] as never;
    throw new Error("Unexpected operation: " + op);
  });
  const focusWrong = vi.fn();
  const focusRight = vi.fn();
  function Tray({ ready = false }: { ready?: boolean }) {
    useDesktopRecentAgents(false);
    useRecentAgentFocus(chat("cnv_other", "writer", 0), useRef({ focus: focusWrong }), true);
    useRecentAgentFocus(destination, useRef({ focus: focusRight }), ready);
    return null;
  }
  const root = createRoot(doc.body as never);
  try {
    await act(async () => root.render(<Tray />));
    const { report } = reported.mock.calls[0]![0];
    const [{ key }] = report.entries;
    expect(report.entries).toEqual([{ key: expect.stringMatching(/^[a-f0-9]{32}$/), name: target.name }]);
    await act(async () => pick?.({ payload: "cnv_newest" }));
    current.mockReturnValueOnce({ ...server, token: "replacement" });
    await act(async () => pick?.({ payload: key }));
    expect(go).not.toHaveBeenCalled();

    const loginChanged = Promise.withResolvers<Me>();
    call.mockReturnValueOnce(loginChanged.promise as never);
    await act(async () => pick?.({ payload: key }));
    current.mockReturnValue({ ...server, token: "replacement" });
    await act(async () => loginChanged.resolve(member));
    expect(go).not.toHaveBeenCalled();
    current.mockReturnValue(server);

    await act(async () => pick?.({ payload: key }));
    expect(go).toHaveBeenCalledExactlyOnceWith("/chat/cnv_newest");
    expect(focusRight).not.toHaveBeenCalled();
    await act(async () => root.render(<Tray ready />));
    expect(focusWrong).not.toHaveBeenCalled();
    expect(focusRight).toHaveBeenCalledTimes(1);
    await act(async () => root.render(<Tray ready />));
    expect(focusRight).toHaveBeenCalledTimes(1);
  } finally {
    await act(async () => root.unmount());
  }
});
