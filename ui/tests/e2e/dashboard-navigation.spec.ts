import type { Dashboard, PublishPreview } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("first use shows real dashboard templates and creates the chosen one once", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Order desk");
  await page.setViewportSize({ width: 1280, height: 720 });
  await app.open(page, "/dashboards", ws);
  const start = page.getByRole("region", { name: "Start with a template" });
  await expect(start.getByRole("button")).toHaveCount(8);
  await expect(start.getByText(/Open deals by stage/)).toBeVisible();
  await expect(start.getByRole("button", { name: "Create Workflow health" })).toBeInViewport();
  await page.screenshot({ path: info.outputPath("templates.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("heading", { name: "Dashboards", exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("templates-phone.png") });
  await start.getByRole("button", { name: "Create Sales pipeline" }).evaluate((el) => {
    (el as HTMLButtonElement).click();
    (el as HTMLButtonElement).click();
  });
  await expect(page.getByRole("heading", { name: "Sales pipeline" })).toBeVisible();
  const all = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  expect(all.map((d) => d.title)).toEqual(["Sales pipeline"]);
  await expect(page.getByRole("button", { name: "Switch dashboard" })).toHaveCount(0);
});

test("saved dashboards come first and switch by title with real sharing and schedule details", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio");
  const other = await app.workspace("Other desk");
  await app.call("dashboards.from_template", { template: "margins" }, other);
  const money = (await app.call("dashboards.from_template", { template: "money" }, ws)) as Dashboard;
  await app.call("dashboards.schedule", { id: money.id, every: "weekly" }, ws);
  await app.call("dashboards.hold", { id: money.id, take: true }, ws);
  const { content } = (await app.call("dashboards.publish_preview", { id: money.id }, ws)) as PublishPreview;
  await app.call("dashboards.publish", { id: money.id, content }, ws);
  const sales = (await app.call("dashboards.from_template", { template: "sales" }, ws)) as Dashboard;
  await app.call("dashboards.from_template", { template: "workflows" }, ws);
  await page.setViewportSize({ width: 1280, height: 720 });
  await app.open(page, "/dashboards", ws);
  const library = page.getByRole("region", { name: "Saved dashboards" });
  const link = library.getByRole("link", { name: /Money overview/ });
  await expect(link).toContainText("Weekly snapshots");
  await expect(link).toContainText("Only you change it");
  await expect(link).toContainText("Shared by link");
  await expect(link).toContainText("5 cards");
  await expect(link).toBeInViewport();
  await expect(library.getByRole("link")).toHaveCount(3);
  await page.screenshot({ path: info.outputPath("library.png") });
  const search = library.getByRole("searchbox");
  await search.fill("Margins");
  await expect(library.getByRole("link")).toHaveCount(0);
  await expect(library.getByRole("status")).toBeVisible();
  await search.fill("OVEr money");
  await expect(library.getByRole("link")).toHaveCount(1);
  await link.click();
  await expect(page.getByRole("heading", { name: "Money overview" })).toBeVisible();
  const change = page.getByRole("button", { name: "Switch dashboard" });
  await change.click();
  const dialog = page.getByRole("dialog", { name: "Switch dashboard" });
  await expect(dialog.getByRole("link")).toHaveCount(3);
  await expect(dialog.getByRole("searchbox")).toBeFocused();
  await page.screenshot({ path: info.outputPath("switch.png") });
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(change).toBeFocused();
  await change.click();
  await dialog.getByRole("searchbox").fill("sales");
  await dialog.getByRole("link").click();
  await expect(page).toHaveURL(new RegExp("/dashboards/" + sales.id + "$"));
  await expect(page.getByRole("region", { name: "New leads by week" })).toBeVisible();
  await expect(dialog).toHaveCount(0);
});

test("a viewer can switch dashboards only in their workspace and cannot create or edit", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Shared desk");
  const other = await app.workspace("Personal");
  await app.call("dashboards.from_template", { template: "customers" }, other);
  await app.call("dashboards.from_template", { template: "money" }, ws);
  const sales = (await app.call("dashboards.from_template", { template: "sales" }, ws)) as Dashboard;
  await app.call("dashboards.hold", { id: sales.id, take: true }, ws);
  const name = "Test viewer";
  const { code } = (await app.call("devices.pair_start", { name, role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const res = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await res.json()) as { ok: { token: string } };
  await page.addInitScript(
    ([host, id]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id }));
      localStorage.setItem("chausar.prefs", JSON.stringify({ theme: "dark" }));
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/dashboards");
  const library = page.getByRole("region", { name: "Saved dashboards" });
  await expect(library.getByRole("link")).toHaveCount(2);
  await expect(library).toContainText("Only the owner can change it");
  await expect(library).not.toContainText("Customers");
  await expect(page.getByRole("button", { name: "New dashboard" })).toHaveCount(0);
  await expect(page.getByRole("form", { name: "Ask for a dashboard" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("viewer-phone.png") });
  await library.getByRole("link", { name: /Sales pipeline/ }).click();
  await page.getByRole("button", { name: "Switch dashboard" }).click();
  const dialog = page.getByRole("dialog", { name: "Switch dashboard" });
  await expect(dialog.getByRole("link")).toHaveCount(2);
  await expect(dialog).not.toContainText("Customers");
  await page.screenshot({ path: info.outputPath("switch-phone.png") });
  await dialog.getByRole("link", { name: /Money overview/ }).click();
  await expect(page.getByRole("heading", { name: "Money overview" })).toBeVisible();
  await expect(page.getByRole("button", { name: /Arrange/ })).toHaveCount(0);
});

test("title search covers older dashboards with protected sharing and New keeps an unsent request", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Service reviews");
  const d = (await app.call("dashboards.from_template", { template: "money" }, ws)) as Dashboard;
  const input = { id: d.id, protection: "day" };
  const { content } = (await app.call("dashboards.publish_preview", input, ws)) as PublishPreview;
  await app.call("dashboards.publish", { ...input, content }, ws);
  for (const template of ["agents", "ai_usage", "customers", "conversion", "workflows", "sales", "margins"])
    await app.call("dashboards.from_template", { template }, ws);
  await app.open(page, "/dashboards", ws);
  const library = page.getByRole("region", { name: "Saved dashboards" });
  await expect(library.getByRole("link")).toHaveCount(6);
  const search = library.getByRole("searchbox");
  await search.fill("money");
  await expect(library.getByRole("link")).toHaveCount(1);
  await expect(library.getByRole("link")).toContainText("Passcode required until");
  await search.press("Escape");
  await library.getByRole("button", { name: "Show all 8 dashboards" }).click();
  await expect(library.getByRole("link")).toHaveCount(8);
  const field = page.getByLabel("Ask for a dashboard in words");
  await field.fill("Which clients are overdue?");
  await page.getByRole("button", { name: "New dashboard" }).click();
  await page.getByRole("menuitem", { name: "Ask for a dashboard in words" }).click();
  await expect(field).toBeFocused();
  await expect(field).toHaveValue("Which clients are overdue?");
  expect(await app.call("dashboards.list", {}, ws)).toHaveLength(8);
});
