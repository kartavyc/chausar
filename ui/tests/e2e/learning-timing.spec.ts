import { test, expect } from "./fixtures";
import type { Conversation, LearningReview } from "../../src/contracts";

test("the owner can pause scheduled reviews and choose one completed batch with no tools", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Sample school");
  await app.open(page, "/settings/workspace", ws);
  const idle = page.getByRole("combobox", { name: "After a quiet period" });
  const count = page.getByRole("combobox", { name: "After this many replies" });
  const archive = page.getByRole("switch", { name: "Review when I archive a chat" });
  await expect(idle).toContainText("10 minutes");
  await expect(count).toContainText("Off");
  await expect(archive).not.toBeChecked();
  const select = async (control: typeof idle, label: string) => {
    await control.click();
    await page.getByRole("option", { name: label, exact: true }).click();
    await expect(control).toContainText(label);
  };
  await select(idle, "Off");
  await select(count, "20 replies");
  await archive.click();
  await expect(archive).toBeChecked();
  await page.reload();
  await expect(count).toContainText("20 replies");
  await expect(archive).toBeChecked();
  await archive.click();
  await expect(archive).not.toBeChecked();
  await select(count, "Off");
  await expect(page.getByText(/No automatic reviews/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("settings.png") });
  const c = (await app.call("conversations.create", { title: "Classes" }, ws)) as Conversation;
  const when = "A private conversation about classes in April";
  app.ai.turns.push({ when, steps: [() => ({ text: "The weekly class list is ready." })] });
  await app.call("messages.send", { conversation_id: c.id, text: when }, ws);
  await page.goto(app.url + "/chat/" + c.id);
  await expect(page.getByText("The weekly class list is ready.").first()).toBeVisible();
  app.ai.turns.push({
    when: "What was said:",
    steps: [() => ({ text: JSON.stringify({ memories: [], skill: null }) })],
  });
  app.ai.asked = [];
  const open = async () => {
    await page.getByRole("button", { name: "More for this conversation" }).click();
    await page.getByRole("menuitem", { name: "Review for learning" }).click();
  };
  const dialog = page.getByRole("dialog", { name: "Review for learning" });
  await open();
  await expect(dialog).toContainText("1 completed reply");
  await expect(dialog).toContainText("OpenAI");
  await expect(dialog).toContainText("AI credits");
  await expect(dialog).not.toContainText(when);
  await page.keyboard.press("Escape");
  await open();
  const requests = () =>
    app.ai.asked?.filter((r) => JSON.stringify(r.input).includes("What was said:")) ?? [];
  await expect(dialog).toContainText("1 completed reply");
  expect(requests()).toHaveLength(0);
  await page.screenshot({ path: info.outputPath("review.png") });
  await dialog.getByRole("button", { name: "Review now" }).click();
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(
      async () => ((await app.call("skills.review_status", { id: c.id }, ws)) as LearningReview).reviewed_at,
    )
    .toBeTruthy();
  expect(requests()).toHaveLength(1);
  expect(requests()[0]?.tools ?? []).toHaveLength(0);
  await open();
  await expect(dialog).toContainText("No new replies to review.");
  await expect(dialog.getByRole("button", { name: "Review now" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 375, height: 800 });
  await page.evaluate(() =>
    localStorage.setItem(
      "chausar.prefs",
      JSON.stringify({ ...JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}"), language: "hi" }),
    ),
  );
  await page.goto(app.url + "/settings/workspace");
  const hindi = page.getByRole("combobox", { name: "इतने जवाबों के बाद" });
  await hindi.scrollIntoViewIfNeeded();
  await expect(hindi).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("narrow-hi.png") });
  await app.call("skills.set_learning", { expected: "suggest", level: "manual" }, ws);
  await page.reload();
  await expect(page.getByRole("combobox", { name: "काम से सीखना" })).toBeVisible();
  await expect(hindi).toHaveCount(0);
});
