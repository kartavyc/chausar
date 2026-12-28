import { describe, expect, it, vi } from "vitest";
import type { Conversation } from "@/contracts";
import type { Engine } from "@/engine";
import { badgeReporter, badgeScope, readBadge } from "@/shell/desktop-badge";

const byMember = {
  device_id: "fictional-device",
  role: "member",
  workspaces: ["team", "personal", "archived"],
  may: ["conversations.list", "direct.people", "direct.send"],
};
const workspace = (id: string, kind = "business", state = "active") => ({ id, kind, state });
const chat = (id: string, unread: number, rest: Partial<Conversation> = {}) => ({
  id,
  workspace_id: "team",
  unread,
  pinned: false,
  last_at: 1,
  state: "open",
  ...rest,
});
const signal = () => new AbortController().signal;

function readWith(
  answer: (
    op: string,
    input: { history?: { before?: { id: string } } },
    options: { workspace?: string },
  ) => unknown,
) {
  const call = vi.fn(async (...args: Parameters<typeof answer>) => answer(...args));
  return { engine: { call: call as Engine["call"] }, call };
}

describe("desktop badge readings", () => {
  it("counts one per authorized conversation across active workspaces and includes private direct peers", async () => {
    const first = Array.from({ length: 200 }, (_, i) => chat(`chat-${i}`, i === 0 ? 12 : 0));
    const { engine, call } = readWith((op, input, { workspace: ws }) => {
      switch (op) {
        case "people.me":
          return byMember;
        case "workspaces.list":
          return [
            workspace("team"),
            workspace("personal", "personal"),
            workspace("archived", "business", "archived"),
            workspace("other-member"),
          ];
        case "conversations.list":
          if (ws === "personal") return [chat("private", 3, { workspace_id: "personal" })];
          if (!input.history?.before) return first;
          expect(input.history.before).toEqual({ id: "chat-199", pinned: false, last_at: 1 });
          return [
            chat("chat-0", 12),
            chat("old-unread", 2, { state: "paused" }),
            chat("archived", 8, { state: "archived" }),
            chat("old-discussion", 8, { channel_state: "archived" }),
            chat("other-scope", 8, { workspace_id: "other-member" }),
            chat("excluded-agent", 8, { agent_access: "none" }),
          ];
        case "direct.people":
          return {
            peers: [
              { key: "peer", unread: 4 },
              { key: "read", unread: 0 },
            ],
          };
      }
      throw new Error(op);
    });
    expect(await readBadge(engine, signal(), { local: false, direct: true })).toEqual({
      unread: 4,
      local_owner: false,
    });
    expect(call.mock.calls.map(([op, , options]) => [op, options.workspace])).toEqual([
      ["people.me", undefined],
      ["workspaces.list", undefined],
      ["conversations.list", "team"],
      ["conversations.list", "team"],
      ["direct.people", "team"],
      ["conversations.list", "personal"],
    ]);
  });

  it("does not read counts without grants and requires an authenticated local owner for the fallback", async () => {
    const { engine, call } = readWith((op) =>
      op === "people.me" ? { ...byMember, may: [] } : [workspace("team")],
    );
    expect(await readBadge(engine, signal(), { local: true, direct: true })).toEqual({
      unread: 0,
      local_owner: false,
    });
    expect(call).toHaveBeenCalledTimes(2);
    const host = readWith((op) => (op === "people.me" ? { host_owner: true, role: "owner" } : []));
    expect(await readBadge(host.engine, signal(), { local: true, direct: false })).toEqual({
      unread: 0,
      local_owner: true,
    });
    expect(await readBadge(host.engine, signal(), { local: false, direct: false })).toEqual({
      unread: 0,
      local_owner: false,
    });
    const paired = readWith((op) => {
      if (op === "people.me") return { ...byMember, role: "owner", may: null };
      if (op === "workspaces.list") return [workspace("team")];
      if (op === "conversations.list") return [chat("unread", 1)];
      throw new Error(op);
    });
    expect(await readBadge(paired.engine, signal(), { local: false, direct: true })).toEqual({
      unread: 1,
      local_owner: false,
    });
  });

  it("clears incomplete readings when an older server repeats its first page", async () => {
    const { engine } = readWith((op) => {
      if (op === "people.me") return byMember;
      if (op === "workspaces.list") return [workspace("team")];
      return Array.from({ length: 200 }, (_, i) => chat(`chat-${i}`, 1));
    });
    expect(await readBadge(engine, signal(), { local: false, direct: false })).toBeNull();
  });

  it("provides stable opaque server and reader keys, scoped to the exact login", async () => {
    const first = await badgeScope("https://a.invalid", "fictional-login");
    const duplicate = await badgeScope("https://a.invalid/", "fictional-login");
    const other = await badgeScope("https://a.invalid", "different-login");
    const remote = await badgeScope("https://b.invalid", "fictional-login");
    expect(duplicate).toEqual(first);
    expect(other.server).toBe(first.server);
    expect(other.reader).not.toBe(first.reader);
    expect(remote.server).not.toBe(first.server);
    expect(remote.reader).not.toBe(first.reader);
    expect(first.server).toMatch(/^[a-f0-9]{64}$/);
    expect(first.reader).toMatch(/^[a-f0-9]{64}$/);
  });
});

describe("desktop badge reporting", () => {
  const scope = async () => ({ server: "server", reader: "reader" });

  it("ends on a switch or page close and discards a delayed read", async () => {
    const invoke = vi.fn(async (command: string, _payload: Record<string, unknown>) =>
      command === "begin_badge" ? 1 : true,
    );
    const pending = Promise.withResolvers<{ unread: number; local_owner: boolean }>();
    const read = vi.fn((_signal: AbortSignal) => pending.promise);
    const reporter = badgeReporter(invoke, scope, read, () => true);
    const refreshing = reporter.refresh();
    await vi.waitFor(() => expect(read).toHaveBeenCalledOnce());
    reporter.clear();
    expect(read.mock.calls[0]?.[0].aborted).toBe(true);
    pending.resolve({ unread: 9, local_owner: true });
    await refreshing;
    expect(invoke.mock.calls.map(([command]) => command)).toEqual(["begin_badge", "end_badge"]);
    expect(invoke.mock.calls[1]?.[1]).toEqual({ number: 1, invalidatedAt: null });
  });

  it("ends a session granted after the reporter has been disposed", async () => {
    const grant = Promise.withResolvers<number>();
    const invoke = vi.fn((command: string, _payload: Record<string, unknown>) =>
      command === "begin_badge" ? grant.promise : Promise.resolve(true),
    );
    const read = vi.fn(async () => null);
    const reporter = badgeReporter(invoke, scope, read, () => true);
    const refreshing = reporter.refresh();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledOnce());
    reporter.clear();
    grant.resolve(4);
    await refreshing;
    expect(read).not.toHaveBeenCalled();
    expect(invoke.mock.calls[1]).toEqual(["end_badge", { number: 4, invalidatedAt: null }]);
  });

  it("withdraws the existing reading when a live read fails", async () => {
    const invoke = vi.fn(async (command: string, _payload: Record<string, unknown>) =>
      command === "begin_badge" ? 1 : true,
    );
    const read = vi
      .fn(async () => ({ unread: 6, local_owner: false }))
      .mockRejectedValueOnce(new Error("fictional read refused"));
    const reporter = badgeReporter(invoke, scope, read, () => true);
    await reporter.refresh();
    expect(invoke.mock.calls[1]).toEqual([
      "report_badge",
      { number: 1, started: expect.any(Number), snapshot: null },
    ]);
    reporter.clear(true);
    expect(invoke.mock.calls[2]).toEqual(["end_badge", { number: 1, invalidatedAt: expect.any(Number) }]);
  });
});
