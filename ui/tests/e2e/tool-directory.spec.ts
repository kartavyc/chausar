import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { McpServer } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("directory presets show the destination without signing up, paying or adding a server", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Media studio");
  await app.open(page, "/connections", ws);
  await page.getByRole("button", { name: "MCP tools" }).click();
  await page.getByRole("button", { name: "Browse MCP servers" }).click();
  const search = page.getByRole("dialog");
  await expect(search.getByText("https://mcp.higgsfield.ai/mcp")).toBeVisible();
  await search.getByLabel("Find an app").fill("Atria");
  await page.screenshot({ path: info.outputPath("directory.png") });
  await search.getByRole("button", { name: "Set up Atria", exact: true }).click();
  const add = page.getByRole("dialog", { name: "Add a tool server" });
  await expect(add.getByLabel("Address")).toHaveValue("https://api.tryatria.com/mcp");
  await add.getByRole("button", { name: "Add a private header" }).click();
  await add.getByLabel("Header name").fill("Authorization");
  await expect(add.getByLabel("Private value")).toHaveAttribute("type", "password");
  await add.getByRole("button", { name: "Not now" }).click();
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});

test("preview settings privately and import only the selected local server", async ({ app, page }, info) => {
  const ws = await app.workspace("Choose one");
  const path = join(app.home, "fixture settings.json");
  const script = fileURLToPath(
    new URL("../../../crates/connect/tests/fixtures/mcp_server.py", import.meta.url),
  );
  await writeFile(
    path,
    JSON.stringify({
      mcpServers: {
        Notebook: {
          command: "/usr/bin/python3",
          args: [script],
          env: { NOTES_TOKEN: "made-up-private-key" },
        },
        Other: { url: "https://example.org/tools" },
      },
    }),
  );
  await app.open(page, "/connections?tools=mcp", ws);
  await page.getByRole("button", { name: "Import MCP settings" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("combobox").click();
  await page.getByRole("option", { name: "A settings file" }).click();
  await dialog.getByLabel("Full path to the settings file").fill(path);
  await dialog.getByRole("button", { name: "Preview servers" }).click();
  await expect(dialog.getByText(/NOTES_TOKEN/)).toBeVisible();
  await expect(dialog).not.toContainText("made-up-private-key");
  const servers = async () => (await app.call("mcp.list", {}, ws)) as McpServer[];
  expect(await servers()).toHaveLength(0);
  await dialog.getByRole("checkbox", { name: "Notebook" }).click();
  await dialog.getByRole("button", { name: "Import selected" }).click();
  await expect.poll(servers).toHaveLength(1);
  const [s] = await servers();
  expect(s?.title).toBe("Notebook");
  expect(JSON.stringify(s)).not.toContain("made-up-private-key");
  await app.call("mcp.test", { id: s!.id }, ws);
  await expect(page.getByText("Notebook", { exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("imported.png") });
  expect((await servers())[0]?.tools.length).toBeGreaterThan(0);
});
