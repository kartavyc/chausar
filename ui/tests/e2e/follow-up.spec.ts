import { test, expect } from "./fixtures";
import type { RoutineRow } from "../../src/contracts";

test("schedule an edited follow-up once in the same chat and pause it there", async ({ app, page }, info) => {
  const ws = await app.workspace("Calendar check");
  const { id } = (await app.call("conversations.create", { title: "Weekly orders" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "Check the orders" }, ws);
  await app.open(page, "/chat/" + id, ws);
  const said = page.getByRole("article").filter({ hasText: "Check the orders" }).first();
  await said.hover();
  await said.getByRole("button", { name: "More for this message" }).click();
  await page.getByRole("menuitem", { name: "Schedule a follow-up" }).click();
  const dialog = page.getByRole("dialog", { name: "Schedule a follow-up" });
  const prompt = dialog.getByLabel("What to do");
  await expect(prompt).toHaveValue("Check the orders");
  await prompt.fill("Check overdue orders and report changes here");
  await expect(dialog.locator('input[type="datetime-local"]')).toHaveValue(/T09:00/);
  await page.screenshot({ path: info.outputPath("schedule.png") });
  await dialog.getByRole("button", { name: "Schedule", exact: true }).click();
  const list = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  await expect.poll(list).toHaveLength(1);
  expect((await list())[0]).toMatchObject({
    state: "active",
    do: { conversation_id: id, prompt: "Check overdue orders and report changes here" },
  });
  await page.getByRole("button", { name: "Pause", exact: true }).click();
  await expect.poll(async () => (await list())[0]?.state).toBe("paused");
});
