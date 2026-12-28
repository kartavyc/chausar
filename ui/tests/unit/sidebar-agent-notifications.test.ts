import { describe, expect, it, vi } from "vitest";
import type { Agent, Me } from "@/contracts";
import type { Engine } from "@/engine";
import {
  applySidebarNotificationChange,
  sidebarNotificationChange,
} from "@/shell/sidebar-agent-notifications";

const agent: Agent = {
  id: "agent-proof",
  workspace_id: "sample",
  name: "Ira",
  state: "active",
  notify: "everything",
  lead: false,
  hidden: false,
  pinned: false,
  position: 0,
  origin: "local",
  activity: "idle",
  unread: 0,
  created_at: 1,
  updated_at: 2,
};
const owner = { role: "owner" } satisfies Me;
const scope = { workspace: "sample", reader: owner, supported: true };
const muted = { ...agent, notify: "nothing", updated_at: 3 } satisfies Agent;
const remembered = new Map([[muted.id, muted.updated_at]]);
const mute = { id: agent.id, expected_notify: "everything", notify: "nothing" } as const;
const unmute = { id: agent.id, expected_notify: "nothing", notify: "everything" } as const;

function transport(current: Agent) {
  const call = vi.fn().mockResolvedValueOnce(current).mockResolvedValueOnce(muted);
  const engine = { call: call as Engine["call"], status: { state: "online", version: "fixture" } as const };
  return { call, engine };
}

describe("sidebar agent notifications", () => {
  it("mutes the reviewed setting and restores the broader setting only for the remembered mute", () => {
    expect(sidebarNotificationChange(scope, agent, remembered)).toEqual(mute);
    expect(sidebarNotificationChange(scope, muted, remembered)).toEqual(unmute);
    for (const candidate of [
      { ...muted, updated_at: 4 },
      { ...muted, id: "agent-other" },
    ]) {
      expect(sidebarNotificationChange(scope, candidate, remembered)).toEqual({
        id: candidate.id,
        expected_notify: "nothing",
        notify: "needs_you",
      });
    }
    expect(sidebarNotificationChange(scope, { ...agent, notify: undefined }, new Map())).toEqual({
      id: agent.id,
      expected_notify: "needs_you",
      notify: "nothing",
    });
  });

  it("requires a visible agent and an owner with access on a host that checks stale levels", () => {
    expect(sidebarNotificationChange(scope, { ...agent, state: "paused" }, remembered)).toEqual(mute);
    for (const candidate of [
      { ...agent, state: "archived" as const },
      { ...agent, hidden: true },
      { ...agent, workspace_id: "other" },
    ]) {
      expect(sidebarNotificationChange(scope, candidate, remembered)).toBeUndefined();
    }
    for (const reader of [
      { role: "member", may: ["agents.update"], agents: { [agent.id]: "manage" } },
      { role: "viewer" },
      { ...owner, agents: { [agent.id]: "view" } },
      { ...owner, workspaces: ["other"] },
    ] satisfies Me[]) {
      expect(sidebarNotificationChange({ ...scope, reader }, agent, remembered)).toBeUndefined();
    }
    expect(sidebarNotificationChange({ ...scope, supported: false }, agent, remembered)).toBeUndefined();
  });

  it("reads the intended agent and writes only its guarded notification change", async () => {
    const { engine, call } = transport(agent);
    const signal = new AbortController().signal;
    await expect(
      applySidebarNotificationChange(engine, () => scope, mute, remembered, signal),
    ).resolves.toEqual(muted);
    expect(call.mock.calls).toEqual([
      ["agents.get", { id: agent.id }, { workspace: scope.workspace, signal }],
      ["agents.update", mute, { workspace: scope.workspace, signal }],
    ]);
  });

  it("stops if the level, remembered profile, or identity changed before the write", async () => {
    for (const [current, change] of [
      [{ ...agent, notify: "needs_you" }, mute],
      [{ ...muted, updated_at: 4 }, unmute],
      [{ ...agent, id: "other" }, mute],
      [{ ...agent, state: "archived" }, mute],
    ] as const) {
      const { engine, call } = transport(current);
      await expect(
        applySidebarNotificationChange(engine, () => scope, change, remembered, new AbortController().signal),
      ).rejects.toMatchObject({ code: "conflict" });
      expect(call).toHaveBeenCalledTimes(1);
    }
  });

  it("stops after the read if the workspace changes or the command is cancelled", async () => {
    const controller = new AbortController();
    const { engine, call } = transport(agent);
    const getScope = vi
      .fn()
      .mockReturnValueOnce(scope)
      .mockReturnValueOnce({ ...scope, workspace: "other" });
    await expect(
      applySidebarNotificationChange(engine, getScope, mute, remembered, controller.signal),
    ).resolves.toBeUndefined();
    expect(call).toHaveBeenCalledTimes(1);

    const second = transport(agent);
    const read = Promise.withResolvers<Agent>();
    second.call.mockReset().mockReturnValueOnce(read.promise);
    const saving = applySidebarNotificationChange(
      second.engine,
      () => scope,
      mute,
      remembered,
      controller.signal,
    );
    controller.abort();
    read.resolve(agent);
    await expect(saving).resolves.toBeUndefined();
    expect(second.call).toHaveBeenCalledTimes(1);
  });

  it("rechecks owner authority before writing a pending choice", async () => {
    const { engine, call } = transport(agent);
    const getScope = vi
      .fn()
      .mockReturnValueOnce(scope)
      .mockReturnValueOnce({
        ...scope,
        reader: { role: "member", agents: { [agent.id]: "manage" } },
      });
    await expect(
      applySidebarNotificationChange(engine, getScope, mute, remembered, new AbortController().signal),
    ).rejects.toMatchObject({ code: "conflict" });
    expect(call).toHaveBeenCalledTimes(1);
  });

  it("propagates a rejected write without retrying it", async () => {
    const { engine, call } = transport(agent);
    const failure = { code: "conflict" };
    call.mockReset().mockResolvedValueOnce(agent).mockRejectedValueOnce(failure);
    await expect(
      applySidebarNotificationChange(engine, () => scope, mute, remembered, new AbortController().signal),
    ).rejects.toBe(failure);
    expect(call).toHaveBeenCalledTimes(2);
  });
});
