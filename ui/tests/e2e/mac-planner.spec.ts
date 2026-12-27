import { test, expect } from "./fixtures";
import type { McpServer } from "../../src/contracts";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const path = fileURLToPath(new URL("../../../dist/mac-planner/planner.json", import.meta.url));

test("Mac Planner advertises five tools without accessing any records", async ({ fresh: app }) => {
  test.skip(process.platform !== "darwin" || !existsSync(path), "Build apps/mac-planner on a Mac.");
  const ws = await app.workspace("Mac Planner");
  await app.call("mcp.import", { path, names: ["Mac Planner"] }, ws);
  const [planner] = (await app.call("mcp.list", {}, ws)) as McpServer[];
  expect(planner?.name).toEqual("mac_planner");
  const tested = (await app.call("mcp.test", { id: planner!.id }, ws)) as McpServer;
  expect(tested.state, tested.last_error ?? "connection").toBe("ready");
  expect(tested.tools).toHaveLength(5);
  for (const name of ["list_events", "add_event", "list_reminders", "add_reminder", "complete_reminder"]) {
    expect(tested.tools.some((t) => t.tool.endsWith(name))).toBe(true);
  }
  await app.call("mcp.remove", { id: planner!.id }, ws);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});
