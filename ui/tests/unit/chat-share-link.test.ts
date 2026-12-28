import { describe, expect, it, vi } from "vitest";
import type { Agent, Conversation, Workspace } from "@/contracts";
import { type ChatLink, chatLink, chatLinkTarget, resolveChatLink } from "@/engine/chat-link";
import type { Engine } from "@/engine/client";

const target = { server: "https://test.invalid", workspace: "ws_1", agent: "agt_1" } satisfies ChatLink;
const thread = { ...target, conversation: "cnv_1" };

describe("shared chat addresses", () => {
  it("round trips a web agent and a desktop conversation with no credentials", () => {
    for (const [record, desktop] of [
      [target, false],
      [thread, true],
    ] as const) {
      const url = new URL(chatLink(record, desktop)!);
      expect(url.protocol).toBe(desktop ? "chausar:" : "https:");
      expect(url.host).toBe(desktop ? "open" : "test.invalid");
      expect(url.hash + url.username + url.password).toBe("");
      expect(chatLinkTarget(url.pathname, url.searchParams)).toEqual(record);
    }
  });

  it("rejects origins carrying credentials, routes and fragments", () => {
    for (const server of [
      "https://editor@test.invalid",
      "https://test.invalid/#token=sample",
      "https://test.invalid/?token=sample",
      "https://test.invalid/path",
      "file:///tmp",
    ])
      expect(chatLink({ ...target, server }, true)).toBeUndefined();
  });

  it("rejects ambiguous parameters and special app routes", () => {
    const url = new URL(chatLink(thread, false)!);
    for (const path of ["/chat/new", "/chat/people", "/agents/known", "/chat/%2F", "/settings/devices"])
      expect(chatLinkTarget(path, url.searchParams)).toBeNull();
    for (const key of ["workspace", "server", "agent", "chat-link"]) {
      const search = new URLSearchParams(url.search);
      search.append(key, search.get(key)!);
      expect(chatLinkTarget(url.pathname, search)).toBeNull();
    }
  });
});

describe("shared chat resolution", () => {
  const workspace = { id: "ws_1", state: "active" } as Workspace;
  const agent = { id: "agt_1", workspace_id: "ws_1", hidden: false } as Agent;
  const archived = {
    id: "cnv_1",
    workspace_id: "ws_1",
    agent_ids: ["agt_1"],
    state: "archived",
  } as Conversation;
  const connection = () => ({
    call: vi.fn<Engine["call"]>(),
    link: { url: target.server, token: "synthetic" },
  });
  const signal = new AbortController().signal;

  it("checks the destination in order and only reads an archived conversation", async () => {
    const engine = connection();
    engine.call
      .mockResolvedValueOnce([workspace])
      .mockResolvedValueOnce(agent)
      .mockResolvedValueOnce(archived)
      .mockResolvedValueOnce([]);
    expect(await resolveChatLink(engine, thread, signal)).toEqual({ workspace, archived });
    const options = { workspace: "ws_1", signal };
    expect(engine.call.mock.calls).toEqual([
      ["workspaces.list", {}, { signal }],
      ["agents.get", { id: "agt_1" }, options],
      ["conversations.get", { id: "cnv_1" }, options],
      ["messages.list", { conversation_id: "cnv_1", limit: 1 }, options],
    ]);
  });

  it("stops before reading an unrelated workspace, hidden agent or mismatched conversation", async () => {
    const engine = connection();
    expect(await resolveChatLink(engine, { ...thread, server: "https://wrong.invalid" }, signal)).toBeNull();
    expect(engine.call).not.toHaveBeenCalled();

    engine.call.mockResolvedValueOnce([{ ...workspace, id: "ws_2" }]);
    expect(await resolveChatLink(engine, thread, signal)).toBeNull();
    expect(engine.call).toHaveBeenCalledTimes(1);

    engine.call
      .mockClear()
      .mockResolvedValueOnce([workspace])
      .mockResolvedValueOnce({ ...agent, hidden: true });
    expect(await resolveChatLink(engine, thread, signal)).toBeNull();
    expect(engine.call).toHaveBeenCalledTimes(2);

    engine.call
      .mockClear()
      .mockResolvedValueOnce([workspace])
      .mockResolvedValueOnce(agent)
      .mockResolvedValueOnce({ ...archived, agent_ids: ["agt_2"] });
    expect(await resolveChatLink(engine, thread, signal)).toBeNull();
    expect(engine.call).toHaveBeenCalledTimes(3);
  });

  it("fails the whole link if access to its messages is denied", async () => {
    const engine = connection();
    const revoked = new Error("Synthetic revocation");
    engine.call
      .mockResolvedValueOnce([workspace])
      .mockResolvedValueOnce(agent)
      .mockResolvedValueOnce(archived)
      .mockRejectedValueOnce(revoked);
    await expect(resolveChatLink(engine, thread, signal)).rejects.toBe(revoked);
  });
});
