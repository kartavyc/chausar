import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Tab, WorkflowView } from "../../src/contracts";
import { expect, test } from "./fixtures";

const site = createServer((_, res) => {
  res.setHeader("content-type", "text/html");
  res.end(
    '<title>Private candidate name</title><body style="height:3000px;margin:0"><input aria-label="Hidden job seeker" style="position:absolute;inset:0;width:95%;height:50%"></body>',
  );
});
test.beforeAll(async () => {
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
});
test.afterAll(() => site.close());
const url = () => "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/PrivatePath?ticket=NoShare";
test("owner teaching uses action types only, retains the previous draft and never sends", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Lesson test");
  const { id: tab } = (await app.call("browser.open", { url: url() }, ws)) as Tab;
  await app.call("browser.take", { tab }, ws);
  await app.open(page, "/chat/new", ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Existing draft");
  await page.goto(app.url + "/browser?tab=" + tab);
  const image = page.getByRole("img", { name: /Live view of/ });
  await expect(image).toBeVisible({ timeout: 20000 });
  await page.getByRole("button", { name: "Teach this task" }).click();
  await image.click({ position: { x: 40, y: 50 } });
  await page.keyboard.type("Sensitive");
  await page.getByRole("button", { name: "Review 3 steps" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("button", { name: "Review lesson" })).toBeDisabled();
  await dialog.getByLabel("Lesson name").fill("Screen new job listings");
  await dialog.getByLabel("What should the agent achieve?").fill("Find illustration roles");
  await dialog.getByLabel("Step 2 instructions").fill("Open job search");
  await dialog.getByLabel("Step 3 instructions").fill("Role to look for");
  await page.screenshot({ path: info.outputPath("live-review.png") });
  await dialog.getByRole("button", { name: "Review lesson" }).click();
  await expect(dialog).not.toContainText(/Sensitive|PrivatePath|Hidden job seeker|Private candidate|NoShare/);
  await dialog.getByRole("button", { name: "Adapt in chat" }).click();
  await expect(box).toHaveValue(/Existing draft[\s\S]*Role to look for/);
  await expect(box).not.toHaveValue(/Sensitive|PrivatePath|Hidden job seeker|Private candidate|NoShare/);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(0);
});
test("a selected recording becomes a proposal and a manual draft after explicit review", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Research");
  const { id: tab } = (await app.call("browser.open", { url: url() }, ws)) as Tab;
  await app.call("browser.scroll", { tab, dy: 350 }, ws);
  await app.open(page, "/browser?view=recordings&recording=" + tab, ws);
  await page.getByRole("button", { name: "Teach this task" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Lesson name").fill("Review illustration roles");
  await dialog.getByLabel("What should the agent achieve?").fill("Check {{ trigger.name }}");
  await expect(dialog.getByRole("button", { name: "Review lesson" })).toBeDisabled();
  await dialog.getByLabel("What should the agent achieve?").fill("Identify the three newest roles");
  await page.setViewportSize({ width: 390, height: 840 });
  await dialog.getByRole("button", { name: "Review lesson" }).click();
  await expect(dialog).toContainText("Scroll the page");
  await expect(dialog).not.toContainText(/PrivatePath|Hidden job seeker|Private candidate|NoShare/);
  await page.screenshot({ path: info.outputPath("lesson-mobile.png") });
  await dialog.getByRole("button", { name: "Propose a skill" }).click();
  await expect(dialog.getByRole("button", { name: "Review skill" })).toBeVisible();
  await expect(await app.call("skills.get", { id: "review-illustration-roles" }, ws)).toMatchObject({
    state: "draft",
    proposed: { version: 1 },
  });
  await dialog.getByRole("button", { name: "Review skill" }).click();
  await expect(page.getByRole("dialog", { name: "review-illustration-roles" })).toContainText(
    "Identify the three newest roles",
  );
  await page.keyboard.press("Escape");
  await dialog.getByRole("button", { name: "Save workflow draft" }).click();
  await dialog.getByRole("button", { name: "Open workflow" }).click();
  await expect(page).toHaveURL(/workflows\/wfl_/);
  const id = page.url().match(/wfl_\w+/)?.[0];
  const w = (await app.call("workflows.get", { id }, ws)) as WorkflowView;
  expect(w.state).toBe("draft");
  expect(w.definition.nodes?.[0]?.config?.on).toBe("manual");
  expect(w.problems.filter((p) => p.severity === "error")).toEqual([]);
  expect(w.definition.nodes?.map((n) => n.kind)).toEqual(["trigger", "agent", "end"]);
  expect(JSON.stringify(w.definition)).not.toMatch(/PrivatePath|NoShare|Hidden job seeker|Private candidate/);
});
