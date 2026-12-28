import type { Agent, Task, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function blocked(
  app: Stage,
  ws: string,
  title: string,
  event: "stick" | "fail",
  problem: string,
  about?: Task["about"],
) {
  const { id } = (await app.call(
    "tasks.create",
    { title, due_at: Date.now() + 86400000, about },
    ws,
  )) as Task;
  await app.call("tasks.update", { id, event: "start" }, ws);
  return (await app.call("tasks.update", { id, event, problem }, ws)) as Task;
}

test("Home shows a failed task in the right workspace and can drop it without restarting it", async ({
  app,
  page,
}, info) => {
  const personal = await app.workspace("Personal notes");
  await blocked(app, personal, "Private training budget", "stick", "Get receipts");
  const ws = await app.workspace("Interview team");
  const a = (await app.call("agents.create", { name: "Ravi" }, ws)) as Agent;
  const room = (await app.call("conversations.create", { title: "Hiring", agent_ids: [a.id] }, ws)) as {
    id: string;
  };
  const { id } = await blocked(app, ws, "Update the shortlist", "fail", "The role has closed.", {
    type: "conversation",
    id: room.id,
  });
  await app.call("tasks.update", { id, agent_id: a.id }, ws);
  await app.call("agents.pause", { id: a.id }, ws);
  await app.open(page, "/", ws);
  const card = page.getByRole("article").filter({ hasText: "Update the shortlist" });
  await expect(card.getByText("The role has closed.")).toBeVisible();
  await expect(card).toContainText("Ravi");
  await expect(card).toContainText("Due");
  await expect(card.getByRole("link", { name: "Back to team chat" })).toHaveAttribute(
    "href",
    `/chat/${room.id}`,
  );
  await expect(page.getByText(/Private training budget/)).toHaveCount(0);
  await expect(card.getByRole("button", { name: "Try again" })).toHaveCount(0);
  const box = page.getByRole("textbox", { name: /Ask .* to do something|Ask for something/ });
  await expect(box).toBeVisible();
  await box.fill("Keep this private draft");
  await page.screenshot({ path: info.outputPath("triage.png") });
  for (const width of [390, 1280]) {
    await page.setViewportSize({ width, height: 820 });
    await expect(card.getByRole("button", { name: "Review task" })).toBeInViewport();
    expect((await card.boundingBox())!.y).toBeLessThan((await box.boundingBox())!.y);
  }
  await card.getByRole("button", { name: "Review task" }).press("Enter");
  await expect(page.getByRole("button", { name: "Try again" })).toHaveCount(0);
  await page.getByRole("button", { name: "Drop it", exact: true }).click();
  await expect
    .poll(() => app.call("tasks.get", { id }, ws))
    .toMatchObject({ state: "cancelled", attempts: 0 });
  await expect(card).toHaveCount(0);
  await expect(box).toHaveValue("Keep this private draft");
});

test("editing a result never completes an attempt another operator changed", async ({ app, page }) => {
  const ws = await app.workspace("Coordinator team");
  const { id } = await blocked(app, ws, "Check availability", "stick", "Missing a date");
  await app.open(page, "/", ws);
  const card = page.getByRole("article").filter({ hasText: "Check availability" });
  await expect(card.getByRole("button", { name: "Try again" })).toHaveCount(0);
  await card.getByRole("button", { name: "Review task" }).click();
  await page.getByRole("button", { name: "Mark as done" }).click();
  const dialog = page.getByRole("dialog", { name: "Mark as done" });
  const complete = dialog.getByRole("button", { name: "Mark as done" });
  await dialog.getByRole("textbox").fill("Thursday");
  await app.call("tasks.update", { id, title: "Check new dates" }, ws);
  await expect(complete).toBeDisabled();
  await expect(dialog.getByRole("textbox")).toHaveValue("Thursday");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("heading", { name: "Check new dates", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Mark as done" }).click();
  await dialog.getByRole("textbox").fill("Thursday afternoon");
  await complete.click();
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(() => app.call("tasks.get", { id }, ws))
    .toMatchObject({ state: "done", result: "Thursday afternoon" });
  await page.reload();
  await expect(page.getByText("Thursday afternoon", { exact: true })).toBeVisible();
});

test("retry uses the current task and agent and starts once", async ({ app, page }) => {
  const ws = await app.workspace("Hiring desk");
  const a = (await app.call("agents.create", { name: "Meera" }, ws)) as Agent;
  const { id } = await blocked(app, ws, "Sort the queue", "fail", "Check the source.");
  await app.call("tasks.update", { id, agent_id: a.id }, ws);
  app.ai.turns.push({ when: "Sort the queue", steps: [() => ({ text: "Sorted." })] });
  await app.open(page, "/", ws);
  const card = page.getByRole("article").filter({ hasText: "Sort the queue" });
  await card.getByRole("button", { name: "Try again" }).click();
  await expect
    .poll(() => app.call("tasks.get", { id }, ws))
    .toMatchObject({ state: "done", agent_id: a.id, attempts: 1 });
  await expect(card).toHaveCount(0);
});

test("a Hindi task on a phone links directly to unfinished prerequisites", async ({ app, page }, info) => {
  const ws = await app.workspace("बातचीत");
  const a = (await app.call("agents.create", { name: "रवि" }, ws)) as Agent;
  const first = (await app.call("tasks.create", { title: "तारीख़ तय करें" }, ws)) as Task;
  await app.call("tasks.create", { title: "समय की पुष्टि करें", agent_id: a.id, depends_on: [first.id] }, ws);
  await app.call("tasks.update", { id: first.id, event: "cancel" }, ws);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/", ws);
  const card = page.getByRole("article").filter({ hasText: "समय की पुष्टि करें" });
  await expect(card.getByRole("button")).toHaveCount(1);
  await card.getByRole("button", { name: "काम की समीक्षा करें" }).click();
  const source = page.getByRole("button", { name: "तारीख़ तय करें", exact: true });
  await expect(source).toBeVisible();
  await expect(page.getByText(/which did not finish/)).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBeTruthy();
  await page.screenshot({ path: info.outputPath("triage-hi.png") });
  await source.click();
  await expect(page.getByRole("heading", { name: first.title, exact: true })).toBeVisible();
});

test("a paired viewer can inspect the shared task but never retry or change it", async ({ app, page }) => {
  const ws = await app.workspace("Placement desk");
  const a = (await app.call("agents.create", { name: "Pooja" }, ws)) as Agent;
  const { id } = await blocked(app, ws, "Shared review", "fail", "Check the list.");
  await app.call("tasks.update", { id, agent_id: a.id }, ws);
  const personal = await app.workspace("Private");
  await blocked(app, personal, "Personal list", "fail", "Family");
  const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as Pairing;
  const response = await fetch(`${app.url}/api/pair`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Team phone" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(`${app.url}/#token=${ok.token}`);
  const card = page.getByRole("article").filter({ hasText: "Shared review" });
  await card.getByRole("button", { name: "View task" }).click();
  await expect(page.getByRole("heading", { name: "Shared review", exact: true })).toBeVisible();
  await expect(page.getByText(/Personal list/)).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: /Try again|Drop it|Mark as done|Compare agents/ }),
  ).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Who" })).toHaveCount(0);
});

test("the filtered Work board shows only requests for help and remembers the chosen filter", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Delivery");
  await blocked(app, ws, "Wait for details", "stick", "Missing title");
  await blocked(app, ws, "Old brief", "fail", "Confirm a new date");
  await app.call("tasks.create", { title: "Next week" }, ws);
  await app.open(page, "/", ws);
  await page.getByRole("link", { name: "See all tasks needing help" }).click();
  const status = page.getByRole("combobox", { name: "Work filter" });
  await expect(status).toContainText("Needs your help");
  await expect(page.getByText("Old brief", { exact: true })).toBeVisible();
  await expect(page.getByText("Wait for details", { exact: true })).toBeVisible();
  await expect(page.getByText("Next week", { exact: true })).toHaveCount(0);
  await status.click();
  await page.getByRole("option", { name: "All tasks" }).click();
  await expect(page.getByText("Next week", { exact: true })).toBeVisible();
  await page.reload();
  await expect(status).toContainText("All tasks");
});
