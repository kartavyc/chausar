import { expect, KEYS, test } from "./fixtures";

test("try the interview schedule before choosing an AI without starting work", async ({
  page,
  fresh,
}, info) => {
  const ws = await fresh.workspace("First look");
  await fresh.open(page, "/", ws);
  const trigger = page.getByRole("button", { name: "Try an example" });
  await trigger.click();
  const panel = page.getByRole("dialog", { name: "Which interviews fit?" });
  const summary = panel.getByRole("status");
  await expect(summary).toHaveText("Can confirm 2 · Reschedule 2");
  await expect(panel.getByText("Overlaps with Aster")).toBeVisible();
  await panel.getByRole("button", { name: "Keep Oriole instead" }).click();
  await expect(panel.getByText("Overlaps with Oriole")).toBeVisible();
  await page.screenshot({ path: info.outputPath("schedule.png"), animations: "disabled" });
  await panel.getByRole("radio", { name: "Afternoon" }).click();
  await expect(summary).toHaveText("Can confirm 1 · Reschedule 3");
  await page.setViewportSize({ width: 390, height: 800 });
  await panel.getByRole("radio", { name: "Evening" }).click();
  await expect(summary).toHaveText("Can confirm 0 · Reschedule 4");
  await expect(panel.getByText(/No times fit/)).toBeVisible();
  await panel.getByRole("button", { name: "Reset example" }).click();
  await expect(panel.getByText("Overlaps with Aster")).toBeVisible();
  await expect(panel.getByRole("button", { name: "Open as draft" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("schedule-mobile.png"), animations: "disabled" });
  await panel.getByRole("button", { name: "Choose an AI" }).click();
  const choices = page.getByRole("dialog", { name: "Choose an AI" });
  await expect(choices.getByText("None was found on this computer.")).toBeVisible();
  await page.screenshot({ path: info.outputPath("choose-mobile.png"), animations: "disabled" });
  await choices.getByRole("button", { name: "Add key OpenAI" }).press("Enter");
  const key = page.getByLabel("Key", { exact: true });
  await key.fill(KEYS.good);
  await key.press("Enter");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  const box = page.locator("textarea[data-message]");
  await expect(box).toHaveValue("");
  await page.getByRole("button", { name: "Add to your draft" }).press("Enter");
  await expect(box).toBeFocused();
  await expect(box).toHaveValue(/^Ask me about my job search/);
  await expect(box).not.toHaveValue(/Aster|Oriole/);
  await expect(page).toHaveURL(fresh.url + "/");
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
});

test("a real brief goes only to the chosen workspace as a draft and preserves what was there", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Tuesday jobs");
  await app.open(page, "/chat/new", ws);
  const field = page.getByRole("textbox", { name: /Message Chausar/ });
  await field.fill("Keep this thought.");
  await page.goto(app.url + "/");
  await page.getByRole("button", { name: "Try an example" }).click();
  const panel = page.getByRole("dialog");
  await expect(panel.getByText("Your unsent draft in Tuesday jobs")).toBeVisible();
  const idea = await panel.getByText(/^Ask me about my job search/).innerText();
  await page.screenshot({ path: info.outputPath("schedule-draft.png"), animations: "disabled" });
  await panel.getByRole("button", { name: "Open as draft" }).click();
  await expect(field).toHaveValue("Keep this thought.");
  await page.getByRole("button", { name: "Add to your draft" }).click();
  await expect(field).toHaveValue("Keep this thought.\n\n" + idea);
  expect(page.url()).not.toContain("search");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});
