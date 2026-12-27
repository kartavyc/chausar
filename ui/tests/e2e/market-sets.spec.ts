import type { Agent, MarketListing, Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("review and install selected skills without replacing work or sending an example", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Career studio");
  const other = await app.workspace("Separate studio");
  const writes: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const text = payload.toString();
      if (["market.install", "messages.send", "messages.start_with_skills"].includes(JSON.parse(text).op))
        writes.push(text);
    }),
  );
  const mine = async (id = ws) =>
    ((await app.call("market.installed", { kind: "skill" }, id)) as { items: MarketListing[] }).items
      .map((row) => row.id)
      .sort();
  await page.setViewportSize({ width: 1280, height: 920 });
  await app.open(page, "/market", ws);
  const sets = page.getByRole("region", { name: "Skill sets" });
  const applications = sets.getByRole("button", { name: /Job applications/ });
  await expect(applications).toBeVisible();
  await sets.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("discover.png") });
  await applications.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Job applications" });
  const fit = dialog.getByRole("region", { name: "Role fit review" });
  await expect(fit.getByRole("checkbox")).toBeChecked();
  await page.screenshot({ path: info.outputPath("review.png") });
  const summary = fit.getByText("Review instructions and example");
  await summary.press("Enter");
  await expect(fit.getByText(/Lead with the single unknown/)).toBeVisible();
  await summary.press("Enter");
  const practice = dialog.getByRole("checkbox", { name: "Interview practice" });
  await practice.press("Space");
  await expect(practice).not.toBeChecked();
  const local = (await app.call(
    "skills.save",
    { name: "resume-evidence", description: "Local CV check", body: "Only the owner's instructions." },
    ws,
  )) as Skill;
  await dialog.getByRole("button", { name: "Install selected (2)" }).click();
  const conflict = dialog.getByRole("region", { name: "Evidence-backed CV edits" });
  await expect(conflict.getByRole("alert")).toContainText("already have a skill");
  await expect(fit.getByText("Installed", { exact: true })).toBeVisible();
  expect(await mine()).toEqual(["role-fit"]);
  expect(((await app.call("skills.get", { id: local.id }, ws)) as Skill).current).toEqual(local.current);
  await app.call("skills.remove", { id: local.id }, ws);
  await dialog.getByRole("button", { name: "Retry selected (1)" }).click();
  await expect(conflict.getByText("Installed", { exact: true })).toBeVisible();
  expect(await mine()).toEqual(["resume-evidence", "role-fit"]);
  expect(await mine(other)).toEqual([]);
  expect(writes).toHaveLength(3);
  await fit.getByRole("button", { name: "Open and try skill" }).click();
  await page.getByRole("button", { name: "Try in chat" }).click();
  const text = page.getByRole("dialog", { name: /New chat/ }).locator("textarea");
  await expect(text).toHaveValue(/The role needs Excel and SQL/);
  await text.fill("My own evidence for this role");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Resume task draft" }).click();
  await expect(text).toHaveValue("My own evidence for this role");
  expect(writes).toHaveLength(3);
});

test("a complete set installs once on a narrow screen and respects agent limits", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Creator studio");
  const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
  await app.call("agents.update", { id: agent.id, skills: ["@none"] }, ws);
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/market?kind=skill", ws);
  const open = page.getByRole("button", { name: /Creator partnerships/ });
  await expect(open).toBeVisible();
  await page.screenshot({ path: info.outputPath("sets-small.png") });
  await open.click();
  const dialog = page.getByRole("dialog", { name: "Creator partnerships" });
  const install = dialog.getByRole("button", { name: "Install selected (3)" });
  await expect(install).toBeVisible();
  await page.screenshot({ path: info.outputPath("review-small.png") });
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await install.click();
  await expect(dialog.getByText("3 of 3 installed")).toBeVisible();
  await dialog.getByRole("button", { name: "Done" }).click();
  await open.click();
  await expect(dialog.getByText("3 of 3 installed")).toBeVisible();
  await expect(dialog.getByRole("checkbox", { checked: true })).toHaveCount(3);
  await dialog.getByRole("button", { name: "Open and try skill" }).first().click();
  await expect(page.getByText(/No active agent has access/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Try in chat" })).toHaveCount(0);
  expect(((await app.call("agents.get", { id: agent.id }, ws)) as Agent).skills).toEqual(["@none"]);
});

test("a missing receipt is checked once and an unresolved install stops the rest", async ({ app, page }) => {
  const ws = await app.workspace("Property tours");
  let attempts = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let landed: number | undefined;
    const lost = (id: number) =>
      socket.send(JSON.stringify({ id, error: { code: "uncertain", message: "Test connection dropped" } }));
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id: number; op?: string };
      if (frame.op === "market.install") {
        attempts++;
        if (attempts === 1) landed = frame.id;
        if (attempts === 2) return lost(frame.id);
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id?: number; ok?: unknown };
      if (landed !== undefined && frame.id === landed && frame.ok) return lost(landed);
      socket.send(message);
    });
  });
  await app.open(page, "/market?kind=skill", ws);
  await page.getByRole("searchbox", { name: "Search the marketplace" }).fill("Property marketing");
  const sets = page.getByRole("region", { name: "Skill sets" });
  await expect(sets.getByRole("button")).toHaveCount(1);
  await sets.getByRole("button", { name: /Property marketing/ }).click();
  const dialog = page.getByRole("dialog", { name: "Property marketing" });
  await dialog.getByRole("button", { name: "Install selected (3)" }).click();
  await expect(dialog.getByText(/Installation could not be confirmed/)).toBeVisible();
  await expect(dialog.getByText("1 of 3 installed")).toBeVisible();
  expect(attempts).toBe(2);
  const result = (await app.call("market.installed", { kind: "skill" }, ws)) as { items: MarketListing[] };
  expect(result.items.map((r) => r.id)).toEqual(["listing-audit"]);
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/market?goal=research");
  await expect(sets.getByRole("button", { name: /Job applications/ })).toBeVisible();
  await expect(sets.getByRole("button")).toHaveCount(1);
});

test("more skill sets opens seven selectable groups and search can reach them directly", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Client quality");
  await app.open(page, "/market?kind=skill", ws);
  const sets = page.getByRole("region", { name: "Skill sets" });
  const data = sets.getByRole("button", { name: /Data quality/ });
  await expect(sets.locator('[aria-haspopup="dialog"]')).toHaveCount(4);
  await sets.getByRole("button", { name: "Show all 11 sets" }).press("Enter");
  await expect(sets.locator('[aria-haspopup="dialog"]')).toHaveCount(11);
  await data.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Data quality" });
  await expect(dialog.getByRole("checkbox")).toHaveCount(3);
  await dialog.getByRole("button", { name: "Install selected (3)" }).click();
  await expect(dialog.getByText("3 of 3 installed")).toBeVisible();
  await dialog.getByRole("button", { name: "Done" }).click();
  await sets.getByRole("button", { name: "Show fewer sets" }).click();
  await expect(data).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search the marketplace" }).fill("data quality");
  await expect(data).toContainText("3 of 3 installed");
  const installed = (await app.call("market.installed", { kind: "skill" }, ws)) as { items: MarketListing[] };
  expect(installed.items.map((r) => r.id).sort()).toEqual([
    "data-audit",
    "metric-definition",
    "report-review",
  ]);
});
