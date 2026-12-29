import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { McpServer } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { namedAccounts } from "./named-accounts";

for (const language of ["en", "hi"]) {
  test(`review a local package, recover a rejected key, allow one tool and remove the offline copy (${language})`, async ({
    app,
    page,
  }) => {
    const hi = language === "hi";
    const ws = await app.workspace("Orchard studio");
    const other = await app.workspace("Separate studio");
    const { server, url, seen, calls, revoked } = await namedAccounts();
    try {
      const folder = join(app.home, "orchard-source");
      const pkg = join(folder, "orchard");
      mkdirSync(pkg, { recursive: true });
      writeFileSync(
        join(pkg, "package.yaml"),
        `format: chausar.package/1
kind: mcp
id: orchard
version: 1.0.0
title: Orchard lookup
summary: Look up a word.
category: test
publisher:
  id: local-test
  name: Orchard tools
licence: MIT
may: ["mcp.orchard.*"]
`,
      );
      writeFileSync(
        join(pkg, "server.yaml"),
        `name: orchard
transport:
  kind: http
  url: ${url}
  headers: {}
sign_in: token
values:
  - name: Authorization
    question: Orchard access
    secret: true
    put: header
    prefix: "Bearer "
tools:
  reads: [lookup]
`,
      );
      const source = (await app.call(
        "market.source_add",
        { kind: "folder", location: folder, title: "Orchard tools" },
        ws,
      )) as { id: string };
      const lookup = async (workspace = ws) =>
        ((await app.call("mcp.list", {}, workspace)) as McpServer[]).find((s) => s.name === "orchard");
      await page.addInitScript(
        (l) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: l })),
        language,
      );
      await app.open(page, "/market?panel=package:" + encodeURIComponent("mcp/orchard@" + source.id), ws);
      const panel = page.getByRole("complementary", { name: hi ? "विवरण" : "Details" });
      const dialog = page.getByRole("dialog");
      const action = (name: string) => panel.getByRole("button", { name, exact: true });
      await panel.locator("summary").filter({ hasText: "Orchard lookup" }).click();
      await expect(panel.locator("pre").filter({ hasText: url })).toBeVisible();
      expect(await lookup()).toBeUndefined();
      const install = hi ? "इंस्टॉल करें" : "Install";
      await action(install).click();
      await expect(dialog.getByText(/Orchard studio/)).toBeVisible();
      await dialog.locator('input[type="password"]').fill("local-first");
      await dialog.getByRole("button", { name: install, exact: true }).click();
      await dialog.getByRole("button", { name: /Orchard lookup/ }).click();
      await expect(action(hi ? "पैकेज संभालें या हटाएँ" : "Manage or remove package")).toBeVisible();
      await expect(action(hi ? "हटाएँ" : "Remove")).toHaveCount(0);
      expect(await lookup(other)).toBeUndefined();
      expect(JSON.stringify(await lookup())).not.toContain("local-first");
      await action(hi ? "सभी टूल बंद करें" : "Block all tools").click();
      await expect.poll(async () => (await lookup())?.selection?.tools).toEqual([]);
      expect(seen).toEqual([]);
      revoked.add("Bearer local-first");
      const check = action(hi ? "जाँचें" : "Check");
      await check.click();
      await expect.poll(() => seen.includes("Bearer local-first")).toBe(true);
      await expect(panel).toContainText(
        hi ? "सर्वर इस खाते की पुष्टि नहीं कर सका।" : "The server could not verify this account.",
      );
      const retry = action(hi ? "फिर से जाँचें" : "Retry check");
      await expect(retry).toBeEnabled();
      await expect(panel).not.toContainText("local-first");
      revoked.clear();
      await retry.click();
      await expect(check).toBeEnabled();
      await expect.poll(async () => (await lookup())?.withheld?.map((t) => t.name)).toEqual(["lookup"]);
      expect((await lookup())?.tools).toEqual([]);
      expect(calls).toEqual([]);
      await action(hi ? "टूल चुनें" : "Choose tools").click();
      await panel.getByRole("checkbox", { name: "lookup", exact: true }).click();
      await action(hi ? "चुने हुए टूल सहेजें" : "Save chosen tools").click();
      await expect.poll(async () => (await lookup())?.tools.map((t) => t.name)).toEqual(["lookup"]);
      const id = (await lookup())!.id;
      await page.goto("about:blank");
      await app.kill();
      await app.restart();
      const restored = (await app.call("mcp.test", { id }, ws)) as McpServer;
      expect(restored.selection?.tools.map((t) => t.name)).toEqual(["lookup"]);
      expect(await app.call(restored.tools[0]!.tool, {}, ws)).toMatchObject({
        text: "A match in your notes",
      });
      expect(calls).toEqual(["Bearer local-first"]);
      await app.call("market.source_remove", { id: source.id }, ws);
      await app.open(page, "/market?view=installed", ws);
      await page.getByRole("button", { name: "Orchard lookup", exact: true }).click();
      await expect(panel).toContainText(hi ? "इसका स्रोत उपलब्ध नहीं है" : "Its source is unavailable");
      const remove = hi ? "हटाएँ" : "Remove";
      await action(remove).click();
      await page.getByRole("button", { name: remove, exact: true }).last().click();
      await expect.poll(lookup).toBeUndefined();
      expect(calls).toHaveLength(1);
    } finally {
      server.close();
      server.closeAllConnections();
    }
  });
}
