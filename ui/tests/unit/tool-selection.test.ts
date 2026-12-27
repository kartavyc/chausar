import { expect, it } from "vitest";
import type { McpServer, McpTool } from "@/contracts";
import { selectionRows, selectionToSave } from "@/features/connections/selection-rows";

const tool = (name: string, definition = name + "-1"): McpTool => ({
  name,
  tool: "mcp.desk." + name,
  description: "",
  input_schema: {},
  effect: "send",
  classified: false,
  definition,
});
const server = (parts: Partial<McpServer>): McpServer => ({
  id: "mcp_1",
  workspace_id: "ws_1",
  name: "desk",
  title: "Desk",
  transport: { kind: "http", url: "http://127.0.0.1:1/mcp" },
  state: "ready",
  tools: [],
  enabled: true,
  signed_in: false,
  own_client: false,
  origin: "owner",
  created_at: 0,
  updated_at: 0,
  ...parts,
});
const brief = (s: McpServer) =>
  selectionRows(s).map((r) => [r.name, r.chosen, r.changed, r.tool !== undefined]);

it("starts with everything chosen when there is no list", () => {
  const s = server({ tools: [tool("post"), tool("lookup")] });
  expect(brief(s)).toEqual([
    ["lookup", true, false, true],
    ["post", true, false, true],
  ]);
  expect(selectionToSave(s, new Set(["lookup"]))).toEqual([{ name: "lookup", definition: "lookup-1" }]);
});

it("shows new and changed tools as blocked, and keeps chosen ones the server left out", () => {
  const s = server({
    tools: [],
    withheld: [tool("post", "post-2"), tool("wipe")],
    selection: {
      version: "sel_1",
      tools: [
        { name: "lookup", definition: "lookup-1" },
        { name: "post", definition: "post-1" },
      ],
    },
  });
  expect(brief(s)).toEqual([
    ["post", false, true, true],
    ["wipe", false, false, true],
    ["lookup", true, false, false],
  ]);
  const on = new Set(
    selectionRows(s)
      .filter((r) => r.chosen)
      .map((r) => r.name),
  );
  // Saving without touching anything keeps the missing tool and lets nothing new in.
  expect(selectionToSave(s, on)).toEqual([{ name: "lookup", definition: "lookup-1" }]);
  // Choosing the changed tool adds it as it is now.
  expect(selectionToSave(s, new Set(["post"]))).toEqual([
    { name: "post", definition: "post-1" },
    { name: "post", definition: "post-2" },
  ]);
  expect(selectionToSave(s, new Set())).toEqual([]);
});

it("offers no way to select a tool outside a workspace offer", () => {
  const s = server({
    offered: { current: true, assigned: true },
    tools: [tool("lookup")],
    not_offered: [tool("private")],
  });
  expect(brief(s)).toEqual([["lookup", true, false, true]]);
  expect(selectionToSave(s, new Set(["lookup", "private"]))).toEqual([
    { name: "lookup", definition: "lookup-1" },
  ]);
});
