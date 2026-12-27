import { expect, test } from "./fixtures";
import type { Conversation, ProjectSummary } from "../../src/contracts";
test("turn part of a reply into an editable draft, leaving both other drafts intact", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio South");
  await app.open(page, "/content", ws);
  const editor = page.getByRole("textbox", { name: "Headline" });
  await editor.fill("Leave this Studio draft alone");
  const chat = (await app.call("conversations.create", { title: "Campaign notes" }, ws)) as Conversation;
  const prompt = "Suggest some short copy";
  app.ai.turns.push({
    when: prompt,
    steps: [() => ({ text: "## First idea\nKeep this private\n**Open doors**\nSaturday at noon" })],
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const input = page.getByRole("textbox", { name: /Message/ }).last();
  await input.fill(prompt);
  await input.press("Enter");
  const post = page.getByRole("button", { name: "Use in a post", exact: true });
  await expect(post).toHaveCount(1);
  await input.fill("Keep this follow-up");
  await post.click();
  const review = page.getByRole("dialog", { name: "Use in a post" });
  await expect(review.getByText(/access to Studio South/)).toBeVisible();
  await expect(review.getByLabel("Headline", { exact: true })).toHaveValue("First idea");
  await review.getByRole("button", { name: "Cancel" }).click();
  expect(await app.call("content.projects", {}, ws)).toHaveLength(0);
  await expect(input).toHaveValue("Keep this follow-up");
  await post.click();
  const lines = review.getByLabel("Words from the reply");
  await lines.focus();
  await lines.evaluate((el: HTMLTextAreaElement) => {
    const i = el.value.indexOf("Open doors");
    el.setSelectionRange(i, i + 9);
  });
  await lines.press("Shift+ArrowRight");
  await review.getByRole("button", { name: "Use as headline" }).click();
  await review.getByLabel("Line under it").fill("Saturday at noon");
  await review.getByRole("radio", { name: "Bloom" }).click();
  await review.getByRole("radio", { name: "Square" }).click();
  const preview = review.getByRole("img", { name: "Design preview" });
  await expect(preview).toBeVisible();
  await preview.evaluate((el: HTMLImageElement) => el.decode());
  await page.screenshot({ path: info.outputPath("post-desk.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("post-narrow.png") });
  await expect(review.getByLabel("Headline", { exact: true })).toHaveValue("Open doors");
  await review.getByRole("button", { name: "Save to Projects" }).click();
  const saved = page.getByRole("dialog", { name: "Draft saved" });
  await saved.getByRole("button", { name: "Open design" }).click();
  await expect(page).toHaveURL(/content\/projects/);
  const projects = (await app.call("content.projects", {}, ws)) as ProjectSummary[];
  expect(projects).toHaveLength(1);
  const p = await app.call("content.project_get", { id: projects[0]!.id }, ws);
  expect(p).toMatchObject({
    state: "draft",
    body: {
      template: "bloom",
      preset: "instagram_square",
      slots: { headline: "Open doors", subline: "Saturday at noon" },
    },
  });
  expect(JSON.stringify(p)).not.toContain("Keep this private");
  expect(page.url()).not.toContain("Open");
  await page.reload();
  await expect(page.getByLabel("Headline", { exact: true }).first()).toHaveValue("Open doors");
  await app.open(page, "/content", ws);
  await expect(editor).toHaveValue("Leave this Studio draft alone");
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(input).toHaveValue("Keep this follow-up");
});
