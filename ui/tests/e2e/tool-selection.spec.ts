import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { McpServer } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("the owner chooses a server's tools, and later ones stay blocked", async ({ app, page }, info) => {
  const ws = await app.workspace("Team");
  const script = fileURLToPath(
    new URL("../../../crates/connect/tests/fixtures/mcp_shelf.py", import.meta.url),
  );
  const listing = info.outputPath("listing.json");
  const lists = (...names: string[]) =>
    writeFileSync(
      listing,
      JSON.stringify({ tools: names.map((name) => ({ name, inputSchema: { type: "object" } })) }),
    );
  lists("lookup", "post_note");
  const { id } = (await app.call(
    "mcp.add",
    {
      name: "Desk",
      transport: { kind: "stdio", command: "python3", args: [script, listing, info.outputPath("log")] },
    },
    ws,
  )) as McpServer;
  await app.call("mcp.test", { id }, ws);
  const now = async () => ((await app.call("mcp.list", {}, ws)) as McpServer[])[0]!;

  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const section = page.getByRole("region", { name: "Tools this workspace may use" });
  await section.getByRole("button", { name: "Choose tools" }).click();
  await section.getByRole("checkbox", { name: "post_note" }).click();
  await section.getByRole("button", { name: "Save chosen tools" }).click();
  await expect(section.getByText("1 chosen, 1 blocked")).toBeVisible();
  expect((await now()).tools.map((x) => x.name)).toEqual(["lookup"]);

  lists("wipe");
  await page.getByRole("button", { name: "Check", exact: true }).click();
  await expect(section.getByText(/1 chosen but not listed/)).toBeVisible();
  await section.getByRole("button", { name: "Choose tools" }).click();
  await expect(section.getByRole("checkbox", { name: "lookup" })).toBeChecked();
  await expect(section.getByRole("checkbox", { name: "wipe" })).not.toBeChecked();
  await section.getByRole("button", { name: "Cancel" }).click();

  lists("lookup", "post_note", "wipe");
  await page.getByRole("button", { name: "Check", exact: true }).click();
  await expect(section.getByText("1 chosen, 2 blocked")).toBeVisible();
  expect((await now()).tools.map((x) => x.name)).toEqual(["lookup"]);
});
