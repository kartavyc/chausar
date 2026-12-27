import { test, expect } from "./fixtures";
import type { McpServer } from "../../src/contracts";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const path = fileURLToPath(new URL("../../../dist/mac-desk/desk.json", import.meta.url));

test("Mac Desk discovers only reviewed actions without accessing Mac data", async ({ fresh: app }) => {
  test.skip(process.platform !== "darwin" || !existsSync(path), "Build apps/mac-desk on a Mac.");
  const ws = await app.workspace("Mac Desk");
  const input = { path, names: ["Mac Desk"] };
  await app.call("mcp.import", { ...input, preview: true }, ws);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
  await app.call("mcp.import", input, ws);
  const [server] = (await app.call("mcp.list", {}, ws)) as McpServer[];
  expect(server?.name).toBe("mac_desk");
  const id = server!.id;
  const tested = (await app.call("mcp.test", { id }, ws)) as McpServer;
  expect(tested.state, tested.last_error ?? "connection").toBe("ready");
  expect(tested.tools.map((t) => t.name).sort()).toEqual([
    "add_note",
    "get_current_location",
    "open_mail_draft",
    "read_mac_messages",
    "read_mail",
    "read_note",
    "search_contacts",
    "search_mail",
    "search_notes",
    "send_mac_message",
  ]);
  expect(tested.tools.every((t) => !t.classified && t.effect === "send")).toBe(true);
  await app.call("mcp.remove", { id }, ws);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});
