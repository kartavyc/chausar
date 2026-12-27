import { describe, it, expect } from "vitest";
import type { McpServer, RequestedTool } from "../../src/contracts";
import { readTool, sameTool, matchingTools, availableTools } from "../../src/features/chat/tool-choice";
import { unfinishedSearch } from "../../src/features/chat/reserved";

const personal: RequestedTool = {
  tool: "mcp.first.lookup",
  effect: "fetch",
  agent_id: "lead",
  access_id: "read-123",
  server_id: "first-account-123",
};
const team: RequestedTool = {
  ...personal,
  tool: "mcp.second.lookup",
  access_id: "read-456",
  server_id: "second-account-456",
};
const server = (tool: RequestedTool, title: string): McpServer => ({
  workspace_id: "studio",
  id: tool.server_id,
  title,
  name: "notes",
  origin: "owner",
  state: "ready",
  enabled: true,
  signed_in: true,
  own_client: false,
  transport: { kind: "http", url: "https://example.invalid" },
  created_at: 10,
  updated_at: 10,
  tools: [{ ...tool, name: "lookup", classified: true, input_schema: {}, description: "Outside text" }],
});
const servers = [server(personal, "Notes · Personal"), server(team, "Notes · Team")];
describe("Connected tools in drafts", () => {
  it("keeps credentials, labels, descriptions and raw inputs out of stored requests", () => {
    const extended = { ...personal, extra: "not a field", input: {}, title: "server" };
    expect(readTool(extended)).toEqual(personal);
    expect(readTool(undefined)).toBeUndefined();
    expect(readTool({ ...team, access_id: "" })).toBeDefined();
    expect(sameTool(readTool({ ...team, access_id: "" })!, team)).toBe(false);
  });
  it("requires agreement across account, workspace, grant, permission, tool and agent", () => {
    const choices = availableTools("studio", "lead", [personal, team], servers);
    expect(choices).toHaveLength(2);
    expect(matchingTools(choices, "lookup team").map((x) => x.request)).toEqual([team]);
    for (const changed of [
      { agent_id: "new" },
      { server_id: personal.server_id },
      { access_id: personal.access_id },
      { tool: personal.tool },
      { effect: "send" as const },
    ]) {
      expect(availableTools("studio", "lead", [{ ...team, ...changed }], servers)).toEqual([]);
      expect(sameTool({ ...team, ...changed }, team)).toBe(false);
    }
    expect(availableTools("other", "lead", [team], servers)).toEqual([]);
    expect(
      availableTools(
        "studio",
        "lead",
        [team],
        servers.map((s) => ({ ...s, enabled: false })),
      ),
    ).toEqual([]);
  });
  it("distinguishes duplicate labels after removing misleading formatting", () => {
    const choices = availableTools(
      "studio",
      "lead",
      [personal, team],
      [server(team, "Desk\u202e"), server(personal, "Desk")],
    );
    expect(new Set(choices.map((x) => x.server)).size).toBe(2);
    expect(choices.every((x) => !x.server.includes("\u202e"))).toBe(true);
  });
  it("recognizes unresolved tokens regardless of the insertion point but leaves addresses and quoted examples alone", () => {
    for (const text of ["See @file:brief and check", "@tool:", "draft\n@TOOL:lookup"]) {
      const found = unfinishedSearch(text)!;
      expect(text.slice(found.start, found.end)).toMatch(/^@(file|tool):/i);
    }
    for (const text of [
      "name@file:brief",
      "staff@example.com",
      "See '@file:brief'",
      "@Mira see " + String.fromCharCode(96) + "@tool:notes" + String.fromCharCode(96),
    ]) {
      expect(unfinishedSearch(text)).toBeUndefined();
    }
  });
});
