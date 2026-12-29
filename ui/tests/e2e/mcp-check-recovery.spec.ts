import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { McpServer } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { namedAccounts } from "./named-accounts";

test("a silent local server times out, explains the silence and retries the repaired program", async ({
  app,
  page,
}) => {
  test.slow();
  const ws = await app.workspace("Quiet startup");
  const script = join(app.home, ws + ".py");
  await writeFile(script, "import sys\nfor line in sys.stdin:\n    pass\n");
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [script] };
  const { id } = (await app.call("mcp.add", { name: "Quiet", transport }, ws)) as McpServer;
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  const click = (name: string) => panel.getByRole("button", { name, exact: true }).click();
  await click("Check");
  await expect(panel.getByText(/Waiting for the program to start/)).toBeVisible();
  await expect(panel.getByRole("alert")).toContainText("within 30 seconds", { timeout: 45_000 });
  await click("Show server output");
  await expect(panel.getByRole("list", { name: "Server output summary" })).toContainText(
    "Check whether it is waiting for input or sign-in.",
  );
  await writeFile(
    script,
    await readFile(new URL("../../../crates/connect/tests/fixtures/mcp_server.py", import.meta.url)),
  );
  await click("Retry check");
  await expect(panel.getByText("lookup", { exact: true })).toBeVisible();
  await expect(panel.getByRole("alert")).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "Show server output" })).toHaveCount(0);
});

test("a successful empty check is distinct from tools the owner blocked", async ({ app, page }) => {
  const ws = await app.workspace("Quiet shelf");
  const listing = join(app.home, ws + ".json");
  const log = join(app.home, ws + ".log");
  const fixture = fileURLToPath(
    new URL("../../../crates/connect/tests/fixtures/mcp_shelf.py", import.meta.url),
  );
  await writeFile(listing, JSON.stringify({ tools: [] }));
  await writeFile(log, "");
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [fixture, listing, log] };
  const { id } = (await app.call("mcp.add", { name: "Shelf", transport }, ws)) as McpServer;
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  const check = panel.getByRole("button", { name: "Check", exact: true });
  await panel.getByRole("button", { name: "Block all tools" }).click();
  await expect(panel.getByRole("button", { name: "Choose tools" })).toBeVisible();
  await check.click();
  await expect(panel.getByText(/The program listed no tools for agents/)).toBeVisible();
  await expect(panel.getByRole("button", { name: "Show server output" })).toHaveCount(0);
  await writeFile(listing, JSON.stringify({ tools: [{ name: "lookup", inputSchema: { type: "object" } }] }));
  await check.click();
  await expect(panel.getByText(/All listed tools are blocked/)).toBeVisible();
  await expect(panel.getByText(/The program listed no tools for agents/)).toHaveCount(0);
  const [row] = (await app.call("mcp.list", {}, ws)) as McpServer[];
  expect(row?.tools).toEqual([]);
  expect(row?.withheld?.[0]?.name).toBe("lookup");
  expect(await readFile(log, "utf8")).toBe("");
});

test("switching accounts keeps a failed check and its retry with the right account", async ({
  app,
  page,
}) => {
  const { server, url, seen, revoked, calls } = await namedAccounts();
  try {
    const ws = await app.workspace("Separate shelves");
    const base = (await app.call(
      "mcp.add",
      { name: "Shelf", transport: { kind: "http", url } },
      ws,
    )) as McpServer;
    const add = async (label: string, token: string) =>
      (await app.call("mcp.add_account", { id: base.id, label, token }, ws)) as McpServer;
    const blue = await add("Blue", "local-first");
    const green = await add("Green", "local-second");
    await app.call("mcp.test", { id: green.id }, ws);
    await app.call("mcp.test", { id: blue.id }, ws);
    revoked.add("Bearer local-first");
    await app.open(page, "/connections?panel=mcp:" + blue.id, ws);
    const panel = page.getByRole("complementary", { name: "Details" });
    const click = (name: string) => panel.getByRole("button", { name, exact: true }).click();
    await click("Check");
    await expect(panel.getByRole("alert")).toContainText("Check this account’s token");
    await expect(panel.getByText(/The previous tool list is unavailable/)).toBeVisible();
    await expect(panel).not.toContainText("local-first");
    await expect(page.getByText("Could not check " + blue.title, { exact: true })).toBeVisible();
    await click(green.title);
    await expect(panel.getByText("lookup", { exact: true })).toBeVisible();
    await expect(panel.getByRole("alert")).toHaveCount(0);
    await click(blue.title);
    await expect(panel.getByRole("alert")).toContainText("Check this account’s token");
    revoked.clear();
    seen.length = 0;
    await click("Retry check");
    await expect(panel.getByText("lookup", { exact: true })).toBeVisible();
    await expect(panel.getByRole("alert")).toHaveCount(0);
    expect(new Set(seen)).toEqual(new Set(["Bearer local-first"]));
    expect(calls).toEqual([]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
