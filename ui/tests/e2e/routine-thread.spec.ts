import type { Conversation, Routine } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("only opening the conversation from routine history adds it to Chat", async ({ app, page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const ws = await app.workspace("Seedling count");
  const routine = (await app.call(
    "routines.save",
    { title: "Check the greenhouse", schedule: { every: "1d" }, do: { prompt: "Count the seedlings." } },
    ws,
  )) as Routine;
  await app.call("routines.run_now", { id: routine.id }, ws);
  await app.open(page, "/routines?open=" + routine.id, ws);
  const history = page.getByRole("list", { name: "History", exact: true });
  await expect(history).toContainText("Done", { timeout: 15000 });
  await expect(history).toContainText("Separate routine conversation");
  await expect(page.getByText("A separate conversation for each run")).toBeVisible();
  const link = history.getByRole("link", { name: "See the conversation" });
  const path = await link.getAttribute("href");
  expect(path).toMatch(/^\/chat\/cnv_/);
  const id = path!.split("/").at(-1)!;
  const listed = async () =>
    ((await app.call("conversations.list", {}, ws)) as Conversation[]).some((c) => c.id === id);
  expect(await app.call("conversations.get", { id }, ws)).toMatchObject({ state: "archived" });
  expect(await listed()).toBe(false);
  await link.click();
  await expect.poll(listed).toBe(true);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  await expect(page.locator(`#main a[data-chat-link][href="${path}"]`)).toBeVisible();
});
