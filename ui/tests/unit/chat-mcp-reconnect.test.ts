import { describe, expect, it } from "vitest";
import type { McpServer, Message, Part } from "@/contracts";
import { mcpReconnectFailures, reconnectCards } from "@/features/chat/mcp-reconnect";

function server(id: string, reconnect_epoch: string | null, patch?: Partial<McpServer>) {
  return {
    id,
    name: id,
    title: id,
    workspace_id: "ws_home",
    transport: { kind: "http", url: "http://127.0.0.1:1" },
    state: "failed",
    enabled: true,
    signed_in: false,
    own_client: false,
    origin: "owner",
    tools: [],
    created_at: 0,
    updated_at: 0,
    reconnect_epoch,
    ...patch,
  } satisfies McpServer & { reconnect_epoch: string | null };
}

function failure(id: string, epoch: unknown): Part {
  return {
    type: "error",
    error: {
      code: "auth_required",
      message: "Sign in again",
      data: { mcp_server: id, mcp_reconnect_epoch: epoch },
    },
  };
}

function message(id: string, ...parts: Part[]): Message {
  return {
    id,
    seq: 0,
    workspace_id: "ws_home",
    conversation_id: "chat_notes",
    sender: { kind: "agent", agent_id: "agent_one" },
    state: "complete",
    pinned: false,
    reactions: [],
    parts,
    created_at: 0,
    updated_at: 0,
  };
}

const cards = (rows: Message[], servers: McpServer[]) =>
  reconnectCards(mcpReconnectFailures(rows), servers, "ws_home");

describe("MCP reconnect cards", () => {
  it("keeps the first card for each exact installation even when named accounts share an address", () => {
    const original = server("mcp_notes", "outage_original");
    const team = server("mcp_team", "outage_team", { account_of: original.id });
    const other = server("mcp_other", "outage_other", { account_of: original.id });
    const report = failure(team.id, "outage_team");
    expect(
      cards(
        [
          message("first", report, report),
          message("another", report, failure(other.id, "outage_other")),
          message("installation", failure(original.id, "outage_original")),
        ],
        [original, team, other],
      ),
    ).toEqual(
      new Map([
        ["first", [team]],
        ["another", [other]],
        ["installation", [original]],
      ]),
    );
  });

  it("clears the recovered card and shows only the next outage, including when read from history", () => {
    const first = message("first", failure("mcp_team", "outage_one"));
    const next = message("next", failure("mcp_team", "outage_two"));
    expect(cards([first], [server("mcp_team", null, { state: "ready" })]).size).toBe(0);
    expect(cards([first], [server("mcp_team", "outage_two")]).size).toBe(0);
    const active = server("mcp_team", "outage_two");
    expect(cards([first, next], [active])).toEqual(new Map([["next", [active]]]));
  });

  it("requires the engine's error part and a matching, available row in the current workspace", () => {
    const active = server("mcp_team", "outage_team");
    const signIn = failure(active.id, "outage_team");
    const tool: Part = {
      type: "tool",
      call: "one",
      name: "mcp.team.lookup",
      title: "Lookup",
      state: "failed",
      output: signIn,
    };
    expect(
      cards(
        [
          message("wrong-epoch", failure(active.id, "outage_other")),
          message("invalid-epoch", failure(active.id, 1)),
          message("no-epoch", failure(active.id, null)),
          message("other-id", failure("mcp_elsewhere", "outage_team")),
          message("tool-output", tool),
          { ...message("member", signIn), sender: { kind: "person", device_id: "device_other" } },
          { ...message("elsewhere", signIn), workspace_id: "ws_elsewhere" },
        ],
        [active],
      ).size,
    ).toBe(0);
    for (const patch of [
      { workspace_id: "ws_elsewhere" },
      { enabled: false },
      { state: "removed" },
      { restricted: true },
      { offered: { current: false, assigned: true } },
      { asking: { now: "new address", secrets: [], sentence: "Review the address", seen: "pending" } },
      { transport: { kind: "stdio", command: "lookup" } },
    ] satisfies Partial<McpServer>[]) {
      expect(cards([message("first", signIn)], [{ ...active, ...patch }]).size).toBe(0);
    }
  });
});
