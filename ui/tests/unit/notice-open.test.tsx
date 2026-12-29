import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { NoticeLine } from "@/contracts";
import { DesktopNoticeClicks } from "@/features/home/notice-open";
import { joinedSnapshot, noticeWorkspace } from "@/features/home/joined-notice-access";
import { noticeId, type Click } from "@/features/home/notice-access";
import { Document } from "./fake-dom";

const local = { id: "local", name: "Host", url: "http://127.0.0.1:4680", token: "test-host" };
const team = { id: "team", name: "Other", url: "https://team.invalid", token: "test-member" };
const here = { id: "space_zero", created_at: 1, state: "active" };
const space = { id: "space_one", created_at: 7, state: "active" };
let selected = local;
let saved = [local, team];
let pending: Click | undefined;
let listener: (() => Promise<void>) | undefined;
let root: Root;
const go = vi.fn(),
  choose = vi.fn(),
  toast = vi.fn(),
  switchTo = vi.fn(),
  call = vi.fn(),
  allowed = vi.fn();
let reset: () => void;
let home = true;
const engine = {
  link: local,
  call,
  onReset: (fn: () => void) => {
    reset = fn;
    return () => {};
  },
  status: { state: "online" },
};
const client = { setQueryData: vi.fn() };
const line: NoticeLine = {
  kind: "agent_help",
  key: "agent_help",
  at: 3,
  things: ["private_1", "private_2"],
  path: "/chat/private",
  title: "private title",
  body: "private body",
};
const spaceList = [here, space];
let lines: NoticeLine[];
let paused: number | null;
let device: string;
let workspaces: typeof spaceList;
let reported: string;

vi.mock("@tanstack/react-query", () => ({ useQueryClient: () => client }));
vi.mock("@/engine", () => ({
  useEngine: () => engine,
  useCurrentServer: () => selected,
  useWorkspace: () => here,
  workspaceHere: () => here.id,
  useChosenWorkspace: () => [here.id, choose],
  useHas: () => home,
  useHasAll: () => true,
}));
vi.mock("@/engine/servers", () => ({
  currentServer: () => selected,
  servers: { get: () => ({ servers: saved }) },
  savedUnchanged: () => true,
}));
vi.mock("@/features/agents/open-computer", () => ({
  openComputerAgents: (...args: unknown[]) => switchTo(...args),
}));
vi.mock("@/shell/router", () => ({ go: (...args: unknown[]) => go(...args) }));
vi.mock("@/kit", () => ({ toast: (...args: unknown[]) => toast(...args) }));
vi.mock("@/i18n", () => ({ t: (word: string) => word }));

async function receipt(n: NoticeLine = line): Promise<Click> {
  return { source: "local", workspace: await noticeWorkspace(space), id: await noticeId(n), briefing: false };
}
const mount = async () => {
  engine.link = selected;
  await act(() => root.render(<DesktopNoticeClicks key={selected.id} />));
  await vi.waitFor(() => expect(listener).toBeTypeOf("function"));
};
async function click(target: Click) {
  pending = target;
  await act(async () => listener!());
}
const action = () => toast.mock.calls.at(-1)?.[0].action;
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
        window: { getCurrentWindow: () => ({ label: "main" }) },
        core: {
          invoke: async (command: string) => {
            if (command === "notice_open_allowed") return allowed();
            if (command !== "take_notice") throw Error(command);
            const result = pending;
            pending = undefined;
            return result;
          },
        },
        event: {
          listen: async (_: string, fn: typeof listener) => {
            listener = fn;
            return () => {
              listener = undefined;
            };
          },
        },
      },
    }),
  );
  fake.defaultView = window;
  root = createRoot(fake.body as never);
  vi.clearAllMocks();
  pending = undefined;
  selected = local;
  saved = [local, team];
  workspaces = spaceList;
  reported = space.id;
  engine.link = local;
  engine.status.state = "online";
  home = true;
  paused = null;
  device = "device_one";
  lines = [line];
  allowed.mockReset().mockReturnValue(true);
  switchTo.mockReturnValue(true);
  call
    .mockReset()
    .mockImplementation(async (op: string, _input: unknown, options: { workspace?: string }) => {
      if (op === "workspaces.list") return workspaces;
      if (options.workspace !== space.id) throw Error("Wrong workspace");
      switch (op) {
        case "people.me":
          return engine.link === local ? { host_owner: true } : { device_id: device };
        case "notices.list":
          return { workspace_id: reported, quiet: false, list: lines };
        case "conversations.get":
          return { workspace_id: space.id, id: "private", state: "open", alerts_paused_until: paused };
        default:
          throw Error(op);
      }
    });
});
afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

it("consumes a cold launch once using the native fingerprint, without exposing copy or trusting a route", async () => {
  pending = await receipt();
  expect(pending).toMatchObject({
    workspace: "15d9dcf3b774d838ca4feea2a48a43037fb692ae7724916e5e904e3f83d58c66",
    id: "170ac3418c4139bcd2d8b74cb6313a6a467df1b9a5bd85146ff13667653506bc",
  });
  await mount();
  await vi.waitFor(() => expect(go).toHaveBeenCalledExactlyOnceWith(line.path));
  await listener!();
  expect(go).toHaveBeenCalledTimes(1);
  expect(choose).toHaveBeenCalledExactlyOnceWith(space.id);
  expect(call.mock.calls.map(([op]) => op)).toEqual([
    "workspaces.list",
    "people.me",
    "notices.list",
    "conversations.get",
  ]);
  expect(toast).not.toHaveBeenCalled();
});

it.each([
  ["finish", "agent_done"],
  ["failed", "agent_help"],
  ["question", "agent_help"],
])("requires the current %s and exact chat access", async (reason, kind) => {
  await mount();
  const n = { ...line, key: kind, kind, things: ["work:" + reason] };
  const target = await receipt(n);
  lines = [n];
  paused = 0;
  await click(target);
  paused = null;
  lines = [];
  await click(target);
  lines = [{ ...n, path: "/chat/other" }];
  await click(target);
  expect(go).not.toHaveBeenCalled();
  lines = [n];
  await click(target);
  expect(go).toHaveBeenCalledExactlyOnceWith(line.path);
});

it("gives a private fallback for an expired receipt, lock, revocation, workspace replacement or changed group", async () => {
  await mount();
  await click({ source: "unavailable" });
  expect(action().label).toBe("Home");
  action().run();
  expect(go).toHaveBeenCalledExactlyOnceWith("/");
  go.mockClear();
  const target = await receipt();
  allowed.mockReturnValueOnce(false);
  await click(target);
  expect(call).not.toHaveBeenCalled();
  allowed.mockReturnValueOnce(true).mockReturnValueOnce(false);
  await click(target);
  workspaces = [{ ...space, created_at: 8 }];
  await click(target);
  workspaces = spaceList;
  reported = here.id;
  await click(target);
  reported = space.id;
  lines = [{ ...line, things: ["private_1", "different"] }];
  await click(target);
  call.mockRejectedValueOnce({ code: "denied", message: "private account" });
  await click(target);
  expect(go).not.toHaveBeenCalled();
  expect(choose).not.toHaveBeenCalled();
  expect(toast).toHaveBeenCalledTimes(7);
  expect(JSON.stringify(toast.mock.calls)).not.toMatch(/private|space_one|test-host/);
});

it("offers one deliberate read retry after disconnection and never queues navigation", async () => {
  await mount();
  engine.status.state = "connecting";
  await click(await receipt());
  expect(call).not.toHaveBeenCalled();
  const retry = action();
  expect(retry.label).toBe("Try again");
  engine.status.state = "online";
  expect(go).not.toHaveBeenCalled();
  retry.run();
  retry.run();
  await vi.waitFor(() => expect(go).toHaveBeenCalledExactlyOnceWith(line.path));
  expect(call.mock.calls.filter(([op]) => op === "notices.list")).toHaveLength(1);
});

it("switches only by explicit choice, then verifies the exact joined reader on the new connection", async () => {
  const snapshot = await joinedSnapshot({
    engine: { link: team, call } as Parameters<typeof joinedSnapshot>[0]["engine"],
    workspace: space,
    hindi: false,
    active: () => true,
    signal: new AbortController().signal,
  });
  expect(snapshot).toBeNull(); // Local owner cannot masquerade as a joined reader.
  engine.link = team;
  const result = await joinedSnapshot({
    engine: { link: team, call } as Parameters<typeof joinedSnapshot>[0]["engine"],
    workspace: space,
    hindi: false,
    active: () => true,
    signal: new AbortController().signal,
  });
  const { origin, workspace, scope, entries } = result!;
  const target: Click = { source: "joined", origin, workspace, scope, id: entries[0]!.id };
  call.mockClear();
  await mount();
  saved = [local, { ...team, token: "replacement" }];
  await click(target);
  expect(action().label).toBe("Home");
  saved = [local, team];
  await click(target);
  expect(call).not.toHaveBeenCalled();
  expect(switchTo).not.toHaveBeenCalled();
  expect(action().label).toBe("Switch server");
  action().run();
  expect(switchTo).toHaveBeenCalledExactlyOnceWith({ server: local, workspace: here.id }, team);
  selected = team;
  await mount();
  await vi.waitFor(() => expect(go).toHaveBeenCalledExactlyOnceWith(line.path));
  device = "different";
  await click(target);
  expect(go).toHaveBeenCalledTimes(1);
  expect(action().label).toBe("Home");
});

it("uses the current chat list when Home isn't available, without resolving the old workspace", async () => {
  home = false;
  await mount();
  await click({ source: "unavailable" });
  expect(action().label).toBe("All chats");
  action().run();
  expect(go).toHaveBeenCalledExactlyOnceWith("/chat");
  expect(call).not.toHaveBeenCalled();
  expect(choose).not.toHaveBeenCalled();
});

it("drops a response after an engine reset or account replacement during verification", async () => {
  await mount();
  const old = call.getMockImplementation()!;
  let replaced = false;
  call.mockImplementation(async (...args: unknown[]) => {
    if (args[0] === "conversations.get") {
      if (replaced) selected = { ...local, token: "replacement" };
      else reset();
    }
    return old(...args);
  });
  await click(await receipt());
  replaced = true;
  await click(await receipt());
  expect(go).not.toHaveBeenCalled();
  expect(choose).not.toHaveBeenCalled();
  expect(client.setQueryData).not.toHaveBeenCalled();
});
