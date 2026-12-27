import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { expect, test } from "./fixtures";

test("a playbook shows the actual work before setup, with service filters and an editable draft", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Career studio");
  await app.open(page, "/market?kind=playbook", ws);
  const gallery = page.getByRole("group", { name: "Type of service" });
  await expect(page).toHaveURL(app.url + "/playbooks");
  await expect(gallery).toBeVisible();
  await page.screenshot({ path: info.outputPath("gallery.png") });
  await gallery.getByRole("button", { name: "Careers" }).click();
  const job = page.getByRole("button", { name: "Job search desk for people changing jobs" });
  await expect(job).toBeVisible();
  await expect(page.getByRole("button", { name: "Overdue invoice follow-up desk" })).toHaveCount(0);
  await job.click();
  await expect(page.getByText("Work you can run", { exact: false }).first()).toBeVisible();
  await expect(page.getByText("Before you start", { exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("preview.png") });
  await page.getByRole("button", { name: "Start this business" }).click();
  const setup = page.getByRole("dialog", { name: /Start Job search desk/ });
  await setup.getByLabel(/What is your service called/).fill("Example Careers");
  await setup.getByRole("button", { name: "Not now" }).click();
  await page.getByRole("button", { name: "Start this business" }).click();
  await expect(setup.getByLabel(/What is your service called/)).toHaveValue("Example Careers");
  await setup.getByRole("button", { name: "Not now" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(app.url + "/market?kind=playbook");
  await expect(gallery).toBeVisible();
  await page.screenshot({ path: info.outputPath("narrow.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  const installed = (await app.call("market.installed", { kind: "playbook" }, ws)) as { items: unknown[] };
  expect(installed.items).toEqual([]);
});

test("daily checks discover a newer skill without installing it and remember their last check", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Daily checks");
  const read = (name: string) =>
    readFileSync(new URL("../../../catalog/skills/payment-reminder/" + name, import.meta.url), "utf8");
  const manifest = read("package.yaml").replace(
    "  id: chausar\n  name: Chausar",
    "  id: tidy-tools\n  name: Tidy Tools",
  );
  let visits = 0;
  let version = "1.0.0";
  const source = createServer((_, response) => {
    visits++;
    response.setHeader("Content-Type", "application/json");
    response.end(
      JSON.stringify({
        format: "chausar.catalog/1",
        packages: [
          {
            files: {
              "package.yaml": manifest.replace("version: 1.0.0", "version: " + version),
              "SKILL.md": read("SKILL.md"),
            },
          },
        ],
      }),
    );
  });
  await new Promise<void>((resolve) => source.listen(0, "127.0.0.1", resolve));
  try {
    const address = source.address();
    if (!address || typeof address === "string") throw Error("No local test server");
    const added = (await app.call(
      "market.source_add",
      { kind: "address", location: "http://127.0.0.1:" + address.port, title: "Tidy Skills" },
      ws,
    )) as { id: string };
    const ref = { kind: "skill", id: "payment-reminder", source: added.id };
    const readPackage = async () =>
      (await app.call("market.get", ref, ws)) as {
        content: string;
        installed?: { version: string };
        update?: string;
      };
    await app.call("market.install", { ...ref, content: (await readPackage()).content }, ws);
    // A stale link to the built-in copy must not offer a second installation
    // over the one from the user's source, even if it asks for the dialog.
    await app.open(page, "/market?panel=package:skill/payment-reminder@chausar&install=1", ws);
    const other = page.getByRole("button", { name: "Open installed version" });
    await expect(other).toBeVisible();
    await expect(page.getByRole("dialog", { name: "Install Payment reminder?" })).toHaveCount(0);
    await other.click();
    await expect(page.getByRole("button", { name: "Share as a file" })).toBeVisible();
    expect(new URL(page.url()).searchParams.get("panel")).toBe("package:skill/payment-reminder@" + added.id);
    expect(new URL(page.url()).searchParams.has("install")).toBe(false);
    version = "1.1.0";
    await app.open(page, "/market?view=sources", ws);
    const daily = page.getByRole("checkbox", { name: "Check daily on this device" });
    await expect(daily).not.toBeChecked();
    expect(visits).toBe(1);
    await daily.click();
    await expect.poll(async () => (await readPackage()).update).toBe("1.1.0");
    expect((await readPackage()).installed?.version).toBe("1.0.0");
    await page.reload();
    await expect(daily).toBeChecked();
    await page.goto(app.url + "/market?view=installed");
    await expect(page.getByRole("heading", { name: "Updates" })).toBeVisible();
    expect(visits).toBe(2);
    await page.getByRole("button", { name: "Payment reminder", exact: true }).click();
    await page.getByRole("button", { name: "Update to 1.1.0", exact: true }).click();
    await expect.poll(async () => (await readPackage()).installed?.version).toBe("1.1.0");
    await page.goto(app.url + "/market?view=sources");
    await daily.click();
    await page.reload();
    await expect(daily).not.toBeChecked();
    expect(visits).toBe(2);
  } finally {
    source.close();
  }
});

test("discover by outcome, search the real catalogue and open the service gallery separately", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio North");
  await app.open(page, "/market", ws);
  const kind = page.getByRole("group", { name: "Kind" });
  const book = page.getByRole("button", { name: "Preview Bookkeeper" });
  await expect(book).toBeVisible();
  await expect(page.getByRole("button", { name: "Bookkeeper", exact: true })).toHaveCount(0);
  await expect(page.getByRole("group", { name: "Type of service" })).toHaveCount(0);
  for (const width of [1440, 1200, 390]) {
    await page.setViewportSize({ width, height: 840 });
    await page.screenshot({ path: info.outputPath("discover-" + width + ".png") });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  }
  await page.emulateMedia({ colorScheme: "dark" });
  await page.setViewportSize({ width: 1200, height: 840 });
  await page.screenshot({ path: info.outputPath("discover-dark.png") });
  await book.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Try asking")).toBeVisible();
  await expect(page.getByRole("button", { name: "Install", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  const tools = (await app.call("market.search", { kind: "mcp" }, ws)) as { items: unknown[] };
  await kind.getByRole("button", { name: "Tool servers " + tools.items.length, exact: true }).click();
  const search = page.getByRole("searchbox", { name: "Search the marketplace" });
  await search.fill("stripe");
  await page.getByRole("button", { name: "Stripe", exact: true }).click();
  await expect(page).toHaveURL(/panel=package.*mcp.*stripe/);
  await page.keyboard.press("Escape");
  await search.fill("no matching package");
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(book).toBeVisible();
  await search.fill("paid most");
  await page.getByRole("button", { name: "Spending watch", exact: true }).click();
  await expect(page.getByText("Charts and reports")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Explore playbooks" }).click();
  await expect(page).toHaveURL(/\/playbooks$/);
  await expect(page.getByRole("group", { name: "Type of service" })).toBeVisible();
});

test("installed buttons use the created item in the current workspace", async ({ app, page }) => {
  const ws = await app.workspace("Studio South");
  const install = async (kind: string, id: string) => {
    const { content } = (await app.call("market.get", { kind, id }, ws)) as { content: string };
    const result = (await app.call("market.install", { kind, id, content }, ws)) as {
      items: { id: string }[];
    };
    return result.items[0]!.id;
  };
  const book = await install("agent", "bookkeeper");
  const board = await install("dashboard", "spending-watch");
  const workflow = await install("workflow", "new-lead-first-reply");
  const installed = "/market?view=installed";
  await app.open(page, installed, ws);
  await page.getByRole("button", { name: "View skill · Payment reminder" }).click();
  await expect(page.getByRole("dialog", { name: "payment-reminder" })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Chat · Bookkeeper" }).click();
  await expect(page).toHaveURL(app.url + "/chat/new?with=" + book);
  await page.goto(app.url + installed);
  await page.getByRole("button", { name: "Open workflow · Answer every new lead" }).click();
  await expect(page).toHaveURL(app.url + "/workflows/" + workflow);
  await page.goto(app.url + installed);
  await page.getByRole("button", { name: "Open dashboard · Spending watch" }).click();
  await expect(page).toHaveURL(app.url + "/dashboards/" + board);
});
