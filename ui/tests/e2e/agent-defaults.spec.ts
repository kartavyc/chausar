import { expect, test } from "./fixtures";

test("a workspace can start new agents with its preferences and change only selected existing agents", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("River Studio");
  const other = await app.workspace("Pine Studio");
  const one = (await app.call("agents.create", { name: "Planner", skills: ["@none"] }, ws)) as { id: string };
  const two = (await app.call("agents.create", { name: "Editor", plan_first: true }, ws)) as { id: string };
  const read = async (id: string) => await app.call("agents.get", { id }, ws);
  await app.open(page, "/agents", ws);
  const launch = page.getByRole("button", { name: /Defaults for new agents/ });
  await launch.click();
  const defaults = page.getByRole("dialog", { name: "Defaults for new agents" });
  await defaults.getByRole("switch", { name: /Review the plan/ }).click();
  await defaults.getByRole("combobox", { name: "New messages while busy" }).click();
  await page.getByRole("option", { name: "Wait until finished" }).click();
  await defaults.getByRole("combobox", { name: "Desktop notices" }).click();
  await page.getByRole("option", { name: "Never", exact: true }).click();
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("agent-defaults.png") });
  await defaults.getByRole("button", { name: "Save defaults" }).click();
  await expect(defaults).toHaveCount(0);
  await expect(launch).toContainText("Wait until finished");
  await page.reload();
  await expect(launch).toContainText("Review the plan");
  expect(await read(one.id)).toMatchObject({ steer: true, plan_first: false, notify: "needs_you" });
  expect(await app.call("agents.defaults", {}, other)).toMatchObject({
    steer: true,
    plan_first: false,
    notify: "needs_you",
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await launch.click();
  await defaults.getByRole("button", { name: "Apply to existing agents" }).click();
  const batch = page.getByRole("dialog", { name: "Apply to existing agents" });
  await batch.getByRole("checkbox", { name: /Desktop notices/ }).uncheck();
  await batch.getByRole("checkbox", { name: "Planner" }).check();
  await page.screenshot({ path: info.outputPath("selected-phone.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await batch.getByRole("button", { name: "Update one agent" }).click();
  await expect(batch).toHaveCount(0);
  expect(await read(one.id)).toMatchObject({
    steer: false,
    plan_first: true,
    notify: "needs_you",
    skills: ["@none"],
  });
  expect(await read(two.id)).toMatchObject({ steer: true, plan_first: true, notify: "needs_you" });
  await page.getByRole("button", { name: "New agent", exact: true }).click();
  await page.getByRole("dialog").getByText("Researcher", { exact: true }).click();
  const review = page.getByRole("dialog", { name: "Check and add" });
  await expect(review.getByRole("switch", { name: /Review the plan/ })).toBeChecked();
  await expect(review.getByRole("combobox", { name: "New messages while busy" })).toContainText(
    "Wait until finished",
  );
  await expect(review.getByRole("combobox", { name: "Desktop notices" })).toContainText("Never");
  await review.getByRole("switch", { name: /Review the plan/ }).click();
  await review.getByRole("button", { name: "Add Researcher" }).click();
  await page.waitForURL(/\/agents\/agt_/);
  const added = new URL(page.url()).pathname.split("/").pop()!;
  expect(await read(added)).toMatchObject({ steer: false, plan_first: false, notify: "nothing" });
  expect(await app.call("agents.defaults", {}, ws)).toMatchObject({
    steer: false,
    plan_first: true,
    notify: "nothing",
  });
});

test("a stale defaults window cannot overwrite a later change", async ({ page, app }) => {
  const ws = await app.workspace("Window studio");
  await app.open(page, "/agents", ws);
  await page.getByRole("button", { name: /Defaults for new agents/ }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("switch", { name: /Review the plan/ }).click();
  const newer = { plan_first: false, steer: false, notify: "everything" };
  await app.call(
    "agents.set_defaults",
    { previous: await app.call("agents.defaults", {}, ws), defaults: newer },
    ws,
  );
  await dialog.getByRole("button", { name: "Save defaults" }).click();
  await expect(dialog.getByText(/Reopen agent defaults/)).toBeVisible();
  expect(await app.call("agents.defaults", {}, ws)).toEqual(newer);
});
