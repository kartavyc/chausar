import { test, expect } from "./fixtures";
import type { Conversation, Skill } from "../../src/contracts";

test("an owner teaches one rule from a reply, keeps supporting files and turns reviews off", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Kitchen");
  const c = (await app.call("conversations.create", { title: "Packing" }, ws)) as Conversation;
  const old = (await app.call(
    "skills.save",
    {
      name: "food-packing",
      description: "Pack orders",
      body: "Seal the tray.",
      files: [{ path: "checklist.txt", text: "Count all trays." }],
    },
    ws,
  )) as Skill;
  const when = "Pack a private order for Customer X";
  app.ai.turns.push({
    when,
    steps: [
      () => ({ tool: { name: "skills.read", input: { name: old.name } } }),
      () => ({ text: "Order X is packed." }),
    ],
  });
  await app.call("messages.send", { conversation_id: c.id, text: when }, ws);
  await app.open(page, "/chat/" + c.id, ws);
  const button = page.getByRole("button", { name: "Teach a correction" });
  await expect(page.getByText("Order X is packed.").first()).toBeVisible();
  await button.click();
  const dialog = page.getByRole("dialog", { name: "Teach a correction" });
  await expect(dialog).toContainText("Used here");
  await expect(dialog).toContainText("Seal the tray.");
  await expect(dialog).not.toContainText("Customer X");
  const rule = "Include the packing date on the label.";
  await dialog.getByLabel("Add this rule at the end").fill(rule);
  await page.screenshot({ path: info.outputPath("review.png") });
  await dialog.getByRole("button", { name: "Save for future work" }).click();
  const skill = page.getByRole("dialog", { name: "food-packing" });
  await expect(skill).toContainText(rule);
  const second = (await app.call("skills.get", { id: old.id }, ws)) as Skill;
  expect(second.current?.files).toEqual(old.current?.files);
  expect(second.current?.body).toBe("Seal the tray.\n\n" + rule);
  expect(second.current?.runs).toEqual([]);
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/settings/workspace");
  const setting = page.getByRole("combobox", { name: "Learning from work" });
  await setting.click();
  await page.getByRole("option", { name: "Off", exact: true }).click();
  await expect(setting).toContainText("Off");
  await page.goto(app.url + "/chat/" + c.id);
  await expect(page.getByText("Order X is packed.").first()).toBeVisible();
  await expect(button).toHaveCount(0);
  await page.goto(app.url + "/settings/workspace");
  await setting.click();
  await page.getByRole("option", { name: "Only when I teach" }).click();
  await expect(setting).toContainText("Only when I teach");
  await page.goto(app.url + "/chat/" + c.id);
  await button.click();
  await dialog.getByRole("combobox").click();
  await page.getByRole("option", { name: "New skill", exact: true }).click();
  await dialog.getByLabel("Skill name").fill("Check cakes");
  await dialog.getByLabel("When to use it").fill("Before packing a cake");
  await dialog.getByLabel("What should change next time?").fill("Check the label.");
  await dialog.getByRole("button", { name: "Save for future work" }).click();
  await expect(page.getByRole("dialog", { name: "check-cakes" })).toContainText("Check the label.");
  await page.goto(app.url + "/chat/" + c.id);
  await page.setViewportSize({ width: 375, height: 820 });
  await page.evaluate(() =>
    localStorage.setItem(
      "chausar.prefs",
      JSON.stringify({ ...JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}"), language: "hi" }),
    ),
  );
  await page.reload();
  await page.getByRole("button", { name: "सुधार सिखाएँ" }).click();
  const hindi = page.getByRole("dialog", { name: "सुधार सिखाएँ" });
  await expect(hindi).toContainText(rule);
  expect(await hindi.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("narrow-hi.png") });
});

test("a proposal from this reply can be reviewed without accepting it", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Sweets");
  await app.open(page, "/", ws);
  await page.getByRole("textbox").first().fill("Please pack orders better from now on");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Review suggested skill" }).click();
  const dialog = page.getByRole("dialog", { name: "pack-orders" });
  await expect(dialog).toContainText("Two boxes broke last week");
  await page.keyboard.press("Escape");
  expect(((await app.call("skills.get", { id: "pack-orders" }, ws)) as Skill).current).toBeFalsy();
});
