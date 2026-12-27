import { test, expect } from "./fixtures";
import { fileURLToPath } from "node:url";
import type { Policy, McpServer } from "../../src/contracts";

test("an owner can allow one reviewed tool, block it, then return it to normal", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Team");
  const script = fileURLToPath(
    new URL("../../../crates/connect/tests/fixtures/mcp_server.py", import.meta.url),
  );
  const { id } = (await app.call(
    "mcp.add",
    { name: "Team list", transport: { kind: "stdio", command: "python3", args: [script] } },
    ws,
  )) as McpServer;
  const result = (await app.call("mcp.test", { id }, ws)) as McpServer;
  const lookup = result.tools.find((t) => t.name === "lookup")!;
  await app.call("mcp.classify", { id, tool: lookup.tool, effect: "fetch" }, ws);
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const button = page.getByRole("button", { name: "Access for lookup", exact: true });
  const dialog = page.getByRole("dialog", { name: "Tool access" });
  const change = async (choice: string) => {
    await button.click();
    await dialog.getByRole("combobox", { name: "Review rule" }).click();
    await page.getByRole("option", { name: choice, exact: true }).click();
    if (choice === "Allow without asking") await page.screenshot({ path: info.outputPath("access.png") });
    await dialog.getByRole("button", { name: "Save rule" }).click();
    await expect(dialog).toHaveCount(0);
    return (await app.call("permissions.list", {}, ws)) as Policy[];
  };
  const [grant] = await change("Allow without asking");
  expect(grant?.scope.tools).toEqual([lookup.tool]);
  expect(grant?.scope.effects).toEqual(["fetch"]);
  expect(grant?.scope.object_ids).toEqual([lookup.access_id]);
  const blocked = await change("Block this tool");
  expect(blocked).toHaveLength(1);
  expect(blocked[0]?.rule).toBe("deny");
  expect(await change("Use the usual rules")).toHaveLength(0);
});

test("connect a custom service from the chat with private credentials separate from the URL", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Workbench");
  const { id } = (await app.call("conversations.create", { title: "Connect" }, ws)) as { id: string };
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: "Message Chausar" }).first();
  const text = "Connect T3 Code http://127.0.0.1:3768/mcp";
  await box.fill(text);
  await page.getByRole("button", { name: "Connect an app", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Add a tool server" });
  await expect(editor.getByLabel("Name", { exact: true })).toHaveValue("T3 Code");
  await expect(editor.getByLabel("Address", { exact: true })).toHaveValue("http://127.0.0.1:3768/mcp");
  const secret = editor.locator("input[type=password]");
  await secret.fill("invented");
  await editor.getByLabel("Address", { exact: true }).fill("https://example.org/mcp");
  await expect(secret).toHaveValue("");
  await editor.getByRole("button", { name: "Not now" }).click();
  await expect(box).toHaveValue(text);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});

test("catalogs and public documentation are searchable in chat", async ({ app, page }) => {
  const ws = await app.workspace("Workbench");
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Connect an app", exact: true }).click();
  const search = page.getByLabel("Find an app");
  for (const name of [
    "Zapier",
    "Executor",
    "Composio Connect",
    "Cloudflare Docs",
    "OpenAI Docs",
    "LangChain Docs",
  ]) {
    await search.fill(name);
    await expect(page.getByText(name, { exact: true })).toBeVisible();
  }
});
