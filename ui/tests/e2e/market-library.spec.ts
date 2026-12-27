import { readFileSync, readdirSync } from "node:fs";
import { expect, test } from "./fixtures";
import type { MarketDetail, MarketListing, Skill } from "../../src/contracts";

test("all built-in sets install together and the other workspace stays empty", async ({
  app,
  page,
}, info) => {
  test.setTimeout(120_000);
  const ws = await app.workspace("Red Studio");
  const other = await app.workspace("Blue Studio");
  const folder = new URL("../../../catalog/skills/", import.meta.url);
  const all = readdirSync(folder, { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => d.name)
    .sort();
  const installed = async (workspace: string) =>
    ((await app.call("market.installed", { kind: "skill" }, workspace)) as { items: MarketListing[] }).items
      .map((s) => s.id)
      .sort();
  await app.open(page, "/market?kind=skill", ws);
  const sets = page.getByRole("region", { name: "Skill sets" });
  await sets.getByRole("button", { name: "Show all 11 sets" }).click();
  const entries = sets.locator('[aria-haspopup="dialog"]');
  await expect(entries).toHaveCount(11);
  for (let i = 0; i < 11; i++) {
    await entries.nth(i).click();
    const dlg = page.getByRole("dialog");
    await expect(dlg.getByRole("checkbox")).toHaveCount(3);
    await dlg.getByRole("button", { name: "Install selected (3)" }).click();
    await expect(dlg.getByText("3 of 3 installed")).toBeVisible({ timeout: 15000 });
    await dlg.getByRole("button", { name: "Done" }).click();
    expect(await installed(ws)).toHaveLength((i + 1) * 3);
  }
  await page.setViewportSize({ width: 1440, height: 1060 });
  await sets.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("all-kits.png") });
  const grouped = await installed(ws);
  expect(all.length).toBeGreaterThanOrEqual(40);
  for (const id of all) {
    const ref = { kind: "skill", id, source: "chausar" };
    const detail = (await app.call("market.get", ref, ws)) as MarketDetail;
    const original = readFileSync(new URL(id + "/SKILL.md", folder), "utf8");
    expect(detail.skill_md?.trim(), id).toBe(original.trim());
    expect(detail.blocked, id).toEqual([]);
    if (!grouped.includes(id))
      await app.call("market.install", { ...ref, content: detail.content, values: {} }, ws);
  }
  expect(await installed(ws)).toEqual(all);
  expect(await installed(other)).toEqual([]);
  const skills = (await app.call("skills.list", {}, ws)) as Skill[];
  for (const id of all)
    expect(
      skills.filter((s) => s.name === id),
      id,
    ).toHaveLength(1);
  expect(await app.call("runs.list", { open: true }, ws)).toEqual([]);
});
