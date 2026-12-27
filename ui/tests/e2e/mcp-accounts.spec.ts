import { namedAccounts } from "./named-accounts";
import type { McpServer, WorkflowPalette } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("named logins show their own tools and removing one leaves the other alone", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Team research");
  const { server, seen, url } = await namedAccounts();
  try {
    const parent = (await app.call(
      "mcp.add",
      { name: "Notes", transport: { kind: "http", url } },
      ws,
    )) as McpServer;
    const palette = async () =>
      ((await app.call("workflows.palette", {}, ws)) as WorkflowPalette).tools.filter(
        (t) => t.name.startsWith("mcp.") && t.name.split(".").length === 3,
      );
    await app.open(page, "/connections?panel=mcp:" + parent.id, ws);
    const panel = page.getByRole("complementary", { name: "Details" });
    const click = (name: string) => panel.getByRole("button", { name, exact: true }).click();
    const add = async (label: string, token?: string) => {
      await click("Add another account");
      await panel.getByLabel("Account label").fill(label);
      if (token) {
        await panel.getByRole("combobox", { name: "Sign in with" }).click();
        await page.getByRole("option", { name: "Bearer token" }).click();
        const input = panel.getByLabel("Bearer token", { exact: true });
        await expect(input).toHaveAttribute("type", "password");
        await input.fill(token);
      }
      await click("Save account");
      await expect(panel.getByText("Notes · " + label, { exact: true })).toBeVisible();
      await expect(panel.getByText(/does not verify who signed in/)).toBeVisible();
      if (token) {
        await expect(panel.getByRole("button", { name: "Sign in", exact: true })).toHaveCount(0);
        await click("Check");
        await expect(panel.getByText("lookup", { exact: true })).toBeVisible();
        expect(seen.at(-1)).toBe("Bearer " + token);
      }
    };
    await add("Team", "local-first");
    await click("Notes");
    await add("Personal", "local-second");
    const initial = await palette();
    expect(initial.map((x) => x.title)).toEqual(
      expect.arrayContaining(["lookup (Notes · Team)", "lookup (Notes · Personal)"]),
    );
    expect(new Set(initial.map((x) => x.name)).size).toBe(2);
    await page.screenshot({ path: info.outputPath("named-tools.png") });
    await click("Notes");
    await add("Projects");
    await expect(panel.getByRole("button", { name: "Sign in", exact: true })).toBeEnabled();
    await expect(panel.getByRole("button", { name: "Check", exact: true })).toBeDisabled();
    await click("Notes · Team");
    await click("Remove");
    await page.getByRole("button", { name: "Remove", exact: true }).last().click();
    await expect(panel).toHaveCount(0);
    expect((await palette()).map((x) => x.title)).toEqual(["lookup (Notes · Personal)"]);
    const listing = (await app.call("mcp.list", {}, ws)) as McpServer[];
    expect(listing.filter((x) => x.account_of === parent.id)).toHaveLength(2);
    expect(JSON.stringify(listing)).not.toContain("local-second");
    expect(seen.every((x) => x === "Bearer local-first" || x === "Bearer local-second")).toBe(true);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
