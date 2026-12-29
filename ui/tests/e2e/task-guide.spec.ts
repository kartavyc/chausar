import { expect, test } from "./fixtures";
import type { Agent, Task } from "../../src/contracts";

test("compare expertise and refine the request without assigning until Add and start", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Poster studio");
  const a = (await app.call(
    "agents.create",
    { name: "Meera Rao", role: "Illustrator", description: "Paints product posters" },
    ws,
  )) as Agent;
  await app.call("agents.create", { name: "Ravi", role: "Copywriter" }, ws);
  await app.open(page, "/work", ws);
  await page.getByRole("button", { name: "New task", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New task" });
  await dialog.getByLabel("What needs doing").fill("Design a poster");
  await dialog.getByRole("button", { name: "Compare agents" }).click();
  const search = dialog.getByRole("searchbox", { name: "Search by name or expertise" });
  await search.fill("posters");
  await expect(dialog.getByRole("button", { name: /Meera Rao/ })).toBeVisible();
  await expect(dialog.getByRole("button", { name: /Ravi/ })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Hide team" }).click();
  const suggest = dialog.getByRole("button", { name: "Suggest someone" });
  const turn = (agent_id: string, reason: string, question: string) =>
    app.ai.turns.push({
      when: "Match this task to one agent",
      steps: [() => ({ text: JSON.stringify({ agent_id, reason, question }) })],
    });
  turn("", "", "What is the poster for?");
  await suggest.click();
  await expect(dialog.getByText("What is the poster for?")).toBeVisible();
  await dialog.getByLabel("What they should know").fill("For a summer picnic");
  await dialog.getByLabel("Checklist").fill("Has a title\nHas an image");
  turn(a.id, "Meera paints posters.", "");
  await suggest.click();
  await expect(dialog.getByText("Meera paints posters.")).toBeVisible();
  await page.screenshot({ path: info.outputPath("recommendation.png") });
  await dialog.getByRole("button", { name: "Choose Meera Rao" }).click();
  await expect(dialog.getByRole("combobox", { name: "Who" })).toContainText("Meera Rao");
  expect(await app.call("tasks.list", {}, ws)).toEqual([]);
  app.ai.turns.push({
    when: "Design a poster",
    steps: [() => ({ text: "Finished the illustrated picnic poster." })],
  });
  await dialog.getByRole("button", { name: "Add and start" }).click();
  await expect(dialog).toHaveCount(0);
  const [task] = (await app.call("tasks.list", {}, ws)) as Task[];
  expect(task).toMatchObject({
    agent_id: a.id,
    title: "Design a poster",
    criteria: [{ text: "Has a title" }, { text: "Has an image" }],
  });
});

test("work search and task status controls fit on a Hindi phone", async ({ app, page }, info) => {
  const ws = await app.workspace("काम की सूची");
  await app.call(
    "tasks.create",
    { title: "पहला काम", outcome: "एक किताब", due_at: Date.now() - 86400000 },
    ws,
  );
  await app.call("tasks.create", { title: "दूसरा काम" }, ws);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/work", ws);
  const search = page.getByRole("searchbox", { name: "काम, अलग चैट या एजेंट खोजें" });
  await search.fill("किताब");
  await expect(page.getByText("पहला काम", { exact: true })).toBeVisible();
  await expect(page.getByText("दूसरा काम", { exact: true })).toHaveCount(0);
  await search.clear();
  await page.getByRole("combobox", { name: "काम और चैट छाँटें" }).click();
  await page.getByRole("option", { name: "समय निकल गया" }).click();
  await expect(page.getByText("दूसरा काम", { exact: true })).toHaveCount(0);
  await expect(page.getByText("पहला काम", { exact: true })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBeTruthy();
  await page.screenshot({ path: info.outputPath("search-hi.png") });
});
