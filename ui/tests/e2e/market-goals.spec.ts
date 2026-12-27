import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

test("a task leads to real package previews, keeps filters and never installs by itself", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Collections");
  await app.open(page, "/market", ws);
  const picker = page.getByRole("region", { name: "Browse by task" });
  const pick = (name: string) => picker.getByRole("button", { name, exact: true });
  const preview = (name: string) => page.getByRole("button", { name: "Preview " + name, exact: true });
  await pick("Get paid").click();
  await expect(page).toHaveURL(/goal=payments/);
  await expect(preview("Bookkeeper")).toBeVisible();
  await expect(preview("Payment reminder")).toBeVisible();
  await expect(preview("Cash collection")).toBeVisible();
  await page.screenshot({ path: info.outputPath("payment.png"), animations: "disabled" });
  await preview("Payment reminder").click();
  await expect(page).toHaveURL(/panel=package.*skill.*payment-reminder/);
  await page.keyboard.press("Escape");
  await expect(pick("Get paid")).toHaveAttribute("aria-pressed", "true");
  const search = page.getByRole("searchbox", { name: "Search the marketplace" });
  await search.fill("job boards");
  await expect(page.getByText("Nothing matches that.")).toBeVisible();
  await page.getByRole("button", { name: "Search all marketplace items" }).click();
  await expect(page).not.toHaveURL(/goal=payments/);
  await expect(search).toHaveValue("job boards");
  await expect(page.getByRole("button", { name: "Job boards", exact: true })).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/goal=payments/);
  await pick("Clear task").click();
  await expect(search).toHaveValue("job boards");
  await expect(page.getByRole("button", { name: "Job boards", exact: true })).toBeVisible();
  await search.clear();
  await page.setViewportSize({ width: 390, height: 820 });
  for (const [label, example] of [
    ["Research jobs", "Job boards"],
    ["Review finances", "Spending watch"],
    ["Run a project", "Project coordinator"],
    ["Follow up on leads", "Where leads come from"],
    ["Create content", "Higgsfield"],
  ] as const) {
    await pick(label).focus();
    await page.keyboard.press("Enter");
    await expect(preview(example)).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  }
  await page.evaluate(() => document.querySelector("main")?.scrollTo(0, 0));
  await page.screenshot({ path: info.outputPath("creative.png"), animations: "disabled" });
  await expect(preview("Higgsfield")).toContainText("Account needed");
  await page.goBack();
  await expect(pick("Follow up on leads")).toHaveAttribute("aria-pressed", "true");
  expect(((await app.call("market.installed", {}, ws)) as { items: unknown[] }).items).toHaveLength(0);
});

test("a connected creative service comes first only for its workspace and confirmed account", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Connected team", { fal: true });
  const other = await app.workspace("Unverified team", { fal: true });
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    db.prepare("UPDATE connections SET account=? WHERE workspace_id=? AND connector='fal'").run(
      JSON.stringify({ name: "Studio", id: "test-studio" }),
      ws,
    );
  } finally {
    db.close();
  }
  await app.open(page, "/market?goal=content", ws);
  const card = page.getByRole("button", { name: "Preview fal", exact: true });
  await expect(card).toContainText("Account connected");
  await page.screenshot({ path: info.outputPath("studio.png"), animations: "disabled" });
  await app.open(page, "/market?goal=content", other);
  await expect(page.getByRole("button", { name: "Preview Higgsfield", exact: true })).toBeVisible();
  await expect(card).toHaveCount(0);
  const installed = (await app.call("market.installed", {}, other)) as {
    items: { id: string; installed?: { health: { state: string } } }[];
  };
  expect(installed.items.find((x) => x.id === "fal")?.installed?.health.state).toBe("broken");
  await expect(page.getByText("Account connected", { exact: true })).toHaveCount(0);
});
