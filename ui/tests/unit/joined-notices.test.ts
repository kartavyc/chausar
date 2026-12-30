import { describe, expect, it, vi } from "vitest";
import type { NoticeLine } from "@/contracts";
import {
  browserTakeovers,
  joinedClick,
  joinedDestination,
  joinedSnapshot,
} from "@/features/home/joined-notice-access";

const line: NoticeLine = {
  key: "agent_done",
  kind: "agent_done",
  path: "/chat/channel_1",
  title: "Synthetic private title",
  body: "Synthetic private body",
  things: ["work:reply_1"],
  at: 30,
};

function fixture() {
  const state = {
    active: true,
    workspace: "space_1",
    reportedWorkspace: "space_1",
    created: 10,
    device: "device_1",
    hostOwner: false,
    states: [{ id: "space_1", created_at: 10, state: "active" }],
    quiet: false,
    lines: [line],
    chat: {
      id: "channel_1",
      workspace_id: "space_1",
      state: "open",
      channel_state: "open",
      agent_access: "view",
    },
  };
  const call = vi.fn(async (op: string, _input: unknown, _options: unknown): Promise<unknown> => {
    switch (op) {
      case "people.me":
        return { device_id: state.device, host_owner: state.hostOwner, role: "viewer" };
      case "workspaces.list":
        return state.states;
      case "notices.list":
        return { workspace_id: state.reportedWorkspace, quiet: state.quiet, list: state.lines };
      case "conversations.get":
        return state.chat;
      default:
        throw new Error(op);
    }
  });
  const link = { url: "https://team.invalid", token: "synthetic-login" };
  const read = () => ({
    engine: { link, call } as Parameters<typeof joinedSnapshot>[0]["engine"],
    workspace: { id: state.workspace, created_at: state.created },
    hindi: true,
    active: () => state.active,
    signal: new AbortController().signal,
  });
  const snapshot = async () => {
    const result = await joinedSnapshot(read());
    if (!result?.entries[0]) throw new Error("Expected a joined notice");
    return { result, click: { scope: result.scope, id: result.entries[0].id } };
  };
  return { state, call, link, read, snapshot };
}

describe("joined desktop notices", () => {
  it("reads the selected team on the authenticated connection and sends only opaque identities", async () => {
    const f = fixture();
    f.state.quiet = true;
    f.state.lines.push({ ...line, kind: "ai_sign_in" });
    const { result, click } = await f.snapshot();
    expect(result).toEqual({
      origin: expect.stringMatching(/^[a-f0-9]{64}$/),
      workspace: expect.stringMatching(/^[a-f0-9]{64}$/),
      scope: expect.stringMatching(/^[a-f0-9]{64}$/),
      quiet: true,
      hindi: true,
      entries: [
        {
          id: expect.stringMatching(/^[a-f0-9]{64}$/),
          things: [expect.stringMatching(/^[a-f0-9]{64}$/)],
          kind: "agent_done",
        },
      ],
    });
    expect(joinedClick(click)).toBe(true);
    expect(joinedClick({ scope: f.link.url, id: line.path })).toBe(false);
    expect(f.call.mock.calls.map(([name]) => name)).toEqual([
      "people.me",
      "workspaces.list",
      "notices.list",
      "conversations.get",
    ]);
    expect(f.call).toHaveBeenCalledWith(
      "notices.list",
      { language: "hi" },
      expect.objectContaining({ workspace: "space_1" }),
    );
    const serialized = JSON.stringify(result);
    for (const value of [
      f.link.url,
      f.link.token,
      f.state.device,
      f.state.workspace,
      line.title,
      line.body,
      line.path,
      line.things[0]!,
    ]) {
      expect(serialized).not.toContain(value);
    }
  });

  it("requires the exact origin, device and workspace even if a different host reuses every notice ID", async () => {
    const f = fixture();
    const { click } = await f.snapshot();
    expect(await joinedDestination(f.read(), click)).toBe("/chat/channel_1");

    f.link.url = "http://team.invalid";
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
    f.link.url = "https://team.invalid";
    f.state.device = "device_2";
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
    f.state.device = "device_1";
    f.state.workspace = "space_2";
    f.state.states = [{ id: "space_2", created_at: 10, state: "active" }];
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
    f.state.workspace = "space_1";
    f.state.created = 11;
    f.state.states = [{ id: "space_1", created_at: 11, state: "active" }];
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
  });

  it("requires fresh membership, chat access and the same revision before opening anything", async () => {
    const f = fixture();
    const { click } = await f.snapshot();
    for (const restricted of [
      { agent_access: "none" },
      { channel_state: "archived" },
      { workspace_id: "space_2" },
    ]) {
      const original = f.state.chat;
      f.state.chat = { ...original, ...restricted };
      expect((await joinedSnapshot(f.read()))?.entries).toEqual([]);
      expect(await joinedDestination(f.read(), click)).toBeUndefined();
      f.state.chat = original;
    }
    f.state.lines = [{ ...line, path: "/chat/another_channel" }];
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
    f.state.lines = [{ ...line, path: "//other.invalid/chat/channel_1" }];
    expect((await joinedSnapshot(f.read()))?.entries).toEqual([]);
    f.state.lines = [];
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
    f.state.lines = [line];
    f.state.states = [];
    expect(await joinedSnapshot(f.read())).toBeNull();
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
    f.call.mockRejectedValueOnce(new Error("revoked"));
    await expect(joinedDestination(f.read(), click)).rejects.toThrow("revoked");
  });

  it("rejects a wrong-team reply, local owner, or selection changed while reading", async () => {
    const f = fixture();
    f.state.reportedWorkspace = "space_2";
    expect(await joinedSnapshot(f.read())).toBeNull();
    f.state.reportedWorkspace = "space_1";
    f.state.hostOwner = true;
    expect(await joinedSnapshot(f.read())).toBeNull();
    f.state.hostOwner = false;
    const { click } = await f.snapshot();
    const realCall = f.call.getMockImplementation()!;
    f.call.mockImplementation(async (op, input, options) => {
      if (op === "conversations.get") f.state.active = false;
      return realCall(op, input, options);
    });
    expect(await joinedDestination(f.read(), click)).toBeUndefined();
    f.state.active = true;
    expect(await joinedSnapshot(f.read())).toBeNull();
  });
});

it("only offers a current owner takeover in its exact chat, respecting agent and chat mute", async () => {
  const f = fixture();
  f.state.hostOwner = true;
  let level = "needs_you";
  let paired = false;
  let paused: number | null = null;
  let request = "handoff_1";
  let tabState = "asked";
  const answer = f.call.getMockImplementation()!;
  f.call.mockImplementation(async (op, input, options) => {
    switch (op) {
      case "people.me":
        if (paired) return { role: "owner" };
        return answer(op, input, options);
      case "browser.tabs":
        return [
          {
            id: "tab_1",
            state: tabState,
            live: true,
            reason: "private reason",
            url: "https://private.invalid",
          },
        ];
      case "agents.list":
        return [{ id: "agent_1", workspace_id: "space_1", notify: level }];
      case "activity.list":
        return [
          {
            topic: "browser_tabs",
            kind: "chat_handoff",
            entity_id: "tab_1",
            workspace_id: "space_1",
            at: 30,
            data: { request: "handoff_1", conversation: "channel_1", agent: "agent_1" },
          },
        ];
      case "browser.chat_handoffs":
        return [{ request, tab: "tab_1", state: "asked", live: true }];
      case "conversations.get":
        return { ...f.state.chat, alerts_paused_until: paused };
      default:
        return answer(op, input, options);
    }
  });
  const read = () => ({ ...f.read(), local: true });
  const snapshot = await joinedSnapshot(read());
  expect(snapshot?.entries.map((x) => x.kind)).toEqual(["takeover"]);
  expect(JSON.stringify(snapshot)).not.toMatch(/private|agent_1|tab_1|channel_1|handoff_1|space_1/);
  const click = { scope: snapshot!.scope, id: snapshot!.entries[0]!.id };
  expect(await joinedDestination(read(), click)).toBe("/chat/channel_1");
  paired = true;
  f.state.hostOwner = false;
  const phone = () => browserTakeovers(f.read().engine, { workspace: "space_1", signal: f.read().signal });
  const pairedSnapshot = await joinedSnapshot(f.read());
  expect(pairedSnapshot?.entries.map((x) => x.kind)).toEqual(["takeover", "agent_done"]);
  const receipt = { scope: pairedSnapshot!.scope, id: pairedSnapshot!.entries[0]!.id };
  expect(await joinedDestination(f.read(), receipt)).toBe("/chat/channel_1");
  expect(await joinedDestination(f.read(), click)).toBeUndefined();
  const other = f.read();
  const changed = { ...other.engine, link: { ...other.engine.link, token: "other-local-fixture" } };
  expect(await joinedDestination({ ...other, engine: changed }, receipt)).toBeUndefined();
  expect(JSON.stringify(pairedSnapshot)).not.toMatch(/private|agent_1|tab_1|channel_1|handoff_1|space_1/i);
  expect(await phone()).toMatchObject([{ kind: "takeover", path: "/chat/channel_1", title: "", body: "" }]);
  paused = 0;
  expect(await phone()).toEqual([]);
  paused = null;
  request = "replacement";
  expect(await phone()).toEqual([]);
  expect(await joinedDestination(f.read(), receipt)).toBeUndefined();
  request = "handoff_1";
  paired = false;
  expect(await phone()).toEqual([]);
  expect(await joinedDestination(f.read(), receipt)).toBeUndefined();
  f.state.hostOwner = true;
  level = "nothing";
  expect((await joinedSnapshot(read()))?.entries).toEqual([]);
  expect(await joinedDestination(read(), click)).toBeUndefined();
  level = "everything";
  paused = 0;
  expect(await joinedDestination(read(), click)).toBeUndefined();
  paused = null;
  request = "new_request_same_tab";
  expect(await joinedDestination(read(), click)).toBeUndefined();
  request = "handoff_1";
  tabState = "person";
  expect(await joinedDestination(read(), click)).toBeUndefined();
  expect(f.call.mock.calls.some(([op]) => op === "browser.take")).toBe(false);
});
