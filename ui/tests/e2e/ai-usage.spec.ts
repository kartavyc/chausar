import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { readFileSync } from "node:fs";
import { expect, KEYS, test } from "./fixtures";
import type { Agent } from "../../src/contracts";

for (const width of [1280, 390]) {
  test("AI usage scopes actual costs, dates, model and CSV " + width, async ({ fresh: app, page }, info) => {
    // All workspaces includes every earlier test on this worker. Use an isolated local service.
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Product studio " + width);
    const other = await app.workspace("Different business " + width);
    const agent = ((await app.call("agents.list", {}, ws)) as Agent[])[0]!;
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    try {
      db.exec("PRAGMA busy_timeout=5000");
      const put = db.prepare(
        "INSERT INTO usage_records(run_id,turn,workspace_id,agent_id,provider_id,model,tokens_in,tokens_cached,tokens_out,cost_micros,at) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
      );
      const today = Date.now();
      for (let i = 0; i < 12; i++)
        put.run(ws + i, 1, ws, agent.id, "openai", "Studio AI", 100, 24, 7, 100000, today - i * 86400000);
      put.run(ws + 0, 2, ws, agent.id, "openai", "Studio AI", 20, 0, 5, null, today);
      put.run(ws + "formula", 1, ws, agent.id, "openai", "=1+1", null, null, null, 7, today);
      put.run(ws + "before", 1, ws, agent.id, "openai", "Earlier AI", 10, 1, 3, 80000, today - 34 * 86400000);
      put.run(other, 1, other, null, "openai", "Other workspace", 1, 0, 1, 810000000, today);
    } finally {
      db.close();
    }
    await page.setViewportSize({ width, height: 860 });
    await app.open(page, "/settings/usage", ws);
    const radio = (name: string) => page.getByRole("radio", { name, exact: true });
    await expect(page.getByText("$1.200007", { exact: true }).first()).toBeVisible();
    await expect(page.getByText("1 turn without a price", { exact: false }).first()).toBeVisible();
    await expect(page.getByText("1 turn without a token count", { exact: false }).first()).toBeVisible();
    await expect(page.getByText("Different business " + width, { exact: true })).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("usage.png"), animations: "disabled" });
    await radio("Model").click();
    await expect(page.getByRole("button", { name: "Filter by Studio AI" })).toBeVisible();
    await expect(page.getByText("$0.000007", { exact: true })).toBeVisible();
    const get = async () => {
      const pending = page.waitForEvent("download");
      await page.getByRole("button", { name: "Download CSV" }).click();
      return readFileSync(await (await pending).path(), "utf8");
    };
    const csv = await get();
    expect(csv).toContain("cost_usd");
    expect(csv).toContain("'=1+1");
    expect(csv).not.toContain("Other workspace");
    expect(csv).not.toContain(agent.id);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await page.getByRole("button", { name: "Filter by Studio AI" }).click();
    await expect(page.getByText("$1.20", { exact: true }).first()).toBeVisible();
    await radio("Cost").click();
    await expect(page.getByRole("heading", { name: "Recorded cost by day" })).toBeVisible();
    await page.getByRole("combobox", { name: "Reporting period" }).click();
    await page.getByRole("option", { name: "Today", exact: true }).click();
    await expect(page.getByText("$0.10", { exact: true }).first()).toBeVisible();
    await page.getByRole("button", { name: "Remove filter for Studio AI" }).click();
    await radio("All workspaces").click();
    await expect(page.getByText("Different business " + width, { exact: true })).toBeVisible();
    await expect(page.getByText("$810.00", { exact: true })).toBeVisible();
    await radio("Model").click();
    await expect(page.getByText("Other workspace", { exact: true })).toBeVisible();
    await radio("This workspace").click();
    await expect(page.getByText("Other workspace", { exact: true })).toHaveCount(0);
    await expect(page.getByText("Different business " + width, { exact: true })).toHaveCount(0);
    await page.getByRole("combobox", { name: "Reporting period" }).click();
    await page.getByRole("option", { name: "Choose dates" }).click();
    await page.getByLabel("From date").fill("2000-02-02");
    await expect(page.getByRole("alert")).toContainText("90 days");
    await expect(page.getByRole("button", { name: "Download CSV" })).toHaveCount(0);
  });
}
