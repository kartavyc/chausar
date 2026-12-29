import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { JoinedNotices } from "@/features/home/joined-notices";
import { Document } from "./fake-dom";

const call = vi.fn();
const go = vi.fn();
const invoke = vi.fn();
const server = { id: "team.invalid", url: "https://team.invalid", token: "synthetic-login" };
const local = { url: "http://127.0.0.1:4680", token: "synthetic-local-login" };
let selected: typeof server;
let label: string;
let receive: (() => Promise<void>) | undefined;
let root: Root;
const selection = new Set<() => void>();
const engine = {
  call,
  link: server,
  status: { state: "online" },
  onStatus: () => () => {},
  onReset: () => () => {},
  onEvent: () => () => {},
};

vi.mock("@/features/home/notice-open", () => ({ DesktopNoticeClicks: () => null }));
vi.mock("@/engine", () => ({
  useEngine: () => engine,
  useCurrentServer: () => selected,
  useHas: () => true,
  useStatus: () => engine.status,
  useWorkspace: () => ({ id: "space_1", created_at: 1, language: "en" }),
  workspaceHere: () => "space_1",
}));
vi.mock("@/engine/servers", () => ({
  currentServer: () => selected,
  servers: {
    get: () => ({}),
    subscribe: (listener: () => void) => {
      selection.add(listener);
      return () => selection.delete(listener);
    },
  },
  windowComputer: { subscribe: () => () => {} },
}));
vi.mock("@/engine/network", () => ({ onNetworkChange: () => () => {} }));
vi.mock("@/shell/router", () => ({ go: (...args: unknown[]) => go(...args) }));
vi.mock("@/kit", () => ({ toast: vi.fn() }));

function notice(at = 3) {
  return {
    workspace_id: "space_1",
    quiet: false,
    list: [{ kind: "agent_done", key: "agent_done", at, things: ["work:revision"], path: "/chat/channel_1" }],
  };
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const fake = new Document();
  vi.stubGlobal("document", fake);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      HTMLIFrameElement: class {},
      __CHAUSAR__: local,
      __TAURI__: {
        core: { invoke },
        window: { getCurrentWindow: () => ({ label }) },
        event: {
          listen: async (_event: string, handler: typeof receive) => {
            receive = handler;
            return () => {
              receive = undefined;
            };
          },
        },
      },
    }),
  );
  fake.defaultView = window;
  root = createRoot(fake.body as never);
  selected = server;
  label = "main";
  go.mockReset();
  invoke
    .mockReset()
    .mockImplementation(async (command: string) => (command === "begin_joined_notices" ? 1 : undefined));
  call.mockReset().mockImplementation(async (op: string) => {
    switch (op) {
      case "people.me":
        return { device_id: "device_1", role: "member" };
      case "workspaces.list":
        return [{ id: "space_1", created_at: 1, state: "active" }];
      case "notices.list":
        return notice();
      case "conversations.get":
        return { id: "channel_1", workspace_id: "space_1", state: "open" };
      default:
        throw new Error(op);
    }
  });
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

it("leaves local engine delivery and secondary windows out of the joined-host bridge", async () => {
  selected = { ...local, id: "local" };
  await act(() => root.render(<JoinedNotices />));
  expect(invoke).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalled();
  selected = server;
  label = "main-2";
  await act(() => root.render(<JoinedNotices />));
  expect(invoke).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalled();
});

it("ends its native session on login replacement and drops an in-flight notice from that login", async () => {
  let reply: ((value: unknown) => void) | undefined;
  const answer = call.getMockImplementation()!;
  call.mockImplementation(async (op: string) =>
    op === "notices.list"
      ? new Promise((resolve) => {
          reply = resolve;
        })
      : answer(op),
  );
  await act(() => root.render(<JoinedNotices />));
  await vi.waitFor(() => expect(reply).toBeTypeOf("function"));
  selected = { ...server, token: "replacement-synthetic-login" };
  selection.forEach((change) => change());
  expect(invoke).toHaveBeenCalledWith("end_joined_notices", { number: 1 });
  await act(() => reply?.(notice()));
  expect(invoke.mock.calls.some(([command]) => command === "update_joined_notices")).toBe(false);
  expect(receive).toBeUndefined();
});

it("uses the click event to open only the current revision and rechecks when the notice is stale", async () => {
  await act(() => root.render(<JoinedNotices />));
  const update = () =>
    invoke.mock.calls.find(([command]) => command === "update_joined_notices")?.[1].snapshot;
  await vi.waitFor(() => expect(update()).toBeDefined());
  const { scope, entries } = update();
  invoke.mockImplementation(async (command: string) =>
    command === "take_joined_notice" ? { scope, id: entries[0].id } : undefined,
  );

  await act(async () => receive!());
  expect(go).toHaveBeenCalledExactlyOnceWith("/chat/channel_1");
  expect(call.mock.calls.filter(([op]) => op === "people.me")).toHaveLength(2);
  const answer = call.getMockImplementation()!;
  call.mockImplementation(async (op: string) => (op === "notices.list" ? notice(100) : answer(op)));
  await act(async () => receive!());
  expect(go).toHaveBeenCalledTimes(1);
});
