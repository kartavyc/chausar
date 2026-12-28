import type { Page } from "@playwright/test";
import type { WorkflowRunsPage, WorkflowsList, WorkflowView } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";

const typed = {
  name: "Quote a banner order",
  goal: "Reply with a quote",
  example: "A made-up customer asks for ten banners",
  steps: "1. Read what was asked\n- Check the price list\n\nWrite the reply",
  result: "A short reply with the total",
};
const lesson = [
  "Goal",
  typed.goal,
  "",
  "Example",
  typed.example,
  "",
  "Steps",
  "1. Read what was asked",
  "2. Check the price list",
  "3. Write the reply",
  "",
  "Expected result",
  typed.result,
  "",
  "The example is only an illustration. If something differs or is missing, stop and ask. This lesson gives no extra access. Usual approvals still apply.",
].join("\n");

const composer = (page: Page) => page.getByRole("textbox", { name: /Message Chausar/ });
const teaching = (page: Page) => page.getByRole("dialog", { name: "Teach a task", exact: true });
const reviewing = (page: Page) => page.getByRole("dialog", { name: "Review task lesson", exact: true });

async function teach(page: Page) {
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Teach a task", exact: true }).click();
  await expect(teaching(page)).toBeVisible();
}

async function fill(page: Page) {
  const dialog = teaching(page);
  await dialog.getByLabel("Lesson name").fill(typed.name);
  await dialog.getByLabel("What should the agent achieve?").fill(typed.goal);
  await dialog.getByLabel("Example you started with (optional)").fill(typed.example);
  await dialog.getByLabel("Steps you took, one per line").fill(typed.steps);
  await dialog.getByLabel("What a good result looks like (optional)").fill(typed.result);
}

/** Nothing was sent to a chat, no agent ran and the stand-in AI was never asked. */
async function expectNothingSent(app: Stage, page: Page, ws: string) {
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(0);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(app.ai.seen).toHaveLength(0);
}

const workflows = async (app: Stage, ws: string) =>
  ((await app.call("workflows.list", {}, ws)) as WorkflowsList).workflows;

test("a taught task is appended to the chat draft and is not sent", async ({ app, page }) => {
  const ws = await app.workspace("Teach into a draft");
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);
  await fill(page);
  await teaching(page).getByRole("button", { name: "Review lesson" }).click();
  await reviewing(page).getByRole("button", { name: "Adapt in chat" }).click();

  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toHaveValue(
    [
      "Keep these words",
      "Adapt this task lesson into a reusable checklist. Ask about missing details. Do not run it or save changes.",
      typed.name,
      lesson,
    ].join("\n\n"),
  );
  await expect(composer(page)).toBeFocused();
  await expectNothingSent(app, page, ws);
  expect(await workflows(app, ws)).toEqual([]);
});

test("discarding a typed lesson asks first and returns focus to the message box", async ({ app, page }) => {
  const ws = await app.workspace("Discard a lesson");
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);
  await fill(page);
  const ask = page.getByRole("dialog", { name: "Discard this lesson?", exact: true });

  await teaching(page).getByRole("button", { name: "Close", exact: true }).click();
  await ask.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(teaching(page).getByLabel("Lesson name")).toHaveValue(typed.name);
  await expect(teaching(page).getByLabel("Steps you took, one per line")).toHaveValue(typed.steps);

  await teaching(page).getByRole("button", { name: "Close", exact: true }).click();
  await ask.getByRole("button", { name: "Discard", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue("Keep these words");

  // Opening it again starts empty.
  await teach(page);
  await expect(teaching(page).getByLabel("Lesson name")).toHaveValue("");
  await expectNothingSent(app, page, ws);
  expect(await workflows(app, ws)).toEqual([]);
});

test("a reviewed example is saved as an unpublished manual workflow", async ({ app, page }) => {
  const ws = await app.workspace("Teach a workflow");
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);
  await fill(page);
  await teaching(page).getByRole("button", { name: "Review lesson" }).click();
  const review = reviewing(page);
  await expect(review).toContainText("2. Check the price list");
  // Reviewing alone saves nothing.
  expect(await workflows(app, ws)).toEqual([]);
  await review.getByRole("button", { name: "Save workflow draft" }).click();
  await expect(review.getByRole("button", { name: "Open workflow" })).toBeVisible();

  const saved = await workflows(app, ws);
  expect(saved).toHaveLength(1);
  const workflow = (await app.call("workflows.get", { id: saved[0]!.id }, ws)) as WorkflowView;
  expect(workflow).toMatchObject({ title: typed.name, description: typed.goal, state: "draft" });
  expect(workflow.live_version ?? null).toBeNull();
  expect(workflow.origin).toMatch(/^browser-lesson:[0-9a-f]{32}$/);
  expect(workflow.problems.filter((p) => p.severity === "error")).toEqual([]);
  expect(workflow.definition.nodes?.map((n) => n.kind)).toEqual(["trigger", "agent", "end"]);
  expect(workflow.definition.nodes?.[0]?.config).toEqual({ on: "manual" });
  expect(workflow.definition.nodes?.[1]?.config).toEqual({ prompt: lesson });

  await review.getByRole("button", { name: "Done", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue("Keep these words");
  expect(((await app.call("workflows.runs", { trials: true }, ws)) as WorkflowRunsPage).runs).toEqual([]);
  await expectNothingSent(app, page, ws);
});
