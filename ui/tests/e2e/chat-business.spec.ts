import { expect, test } from "./fixtures";
import type { Conversation, ProjectSummary } from "../../src/contracts";
const ideas = [
  { headline: "Make the first move", subline: "Start your career change with a CV review" },
  { headline: "Ready for a new role?", subline: "Bring a job description to our next workshop" },
  { headline: "Tell your story", subline: "Build a portfolio around one project" },
];
const offer = {
  title: "Portfolio reviews",
  currency: "INR",
  price: 2000,
  cost: 500,
  orders: 18,
  capacity: 12,
  fixed: 4000,
};
const block = (name: string, value: unknown) =>
  "\x60\x60\x60" + name + "\n" + JSON.stringify(value) + "\n\x60\x60\x60";
test("a chat can compare real poster proofs, quote one and edit a different one without publishing", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Sunday workshops");
  const c = (await app.call("conversations.create", { title: "Course launch" }, ws)) as Conversation;
  const prompt = "Which workshop should I promote?";
  app.ai.turns.push({
    when: prompt,
    steps: [() => ({ text: "Here are three directions for your workshop.\n\n" + block("poster", ideas) })],
  });
  await app.open(page, "/chat/" + c.id, ws);
  await page.setViewportSize({ width: 1320, height: 840 });
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill(prompt);
  await box.press("Enter");
  const previews = page.getByRole("img", { name: /Preview of/ });
  await expect(previews).toHaveCount(3);
  await previews.evaluateAll((images) => Promise.all(images.map((i) => (i as HTMLImageElement).decode())));
  await box.fill("Keep this draft.");
  const image = await previews.nth(1).boundingBox();
  if (!image) throw new Error("No second proof");
  await page.mouse.click(image.x + image.width / 2, image.y + image.height / 2);
  await expect(page.getByRole("button", { name: "Choose design 2" })).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByText(ideas[1]!.subline, { exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("ideas.png") });
  await page.getByRole("button", { name: "Keep beside chat" }).click();
  await page.getByRole("button", { name: "Quote this copy" }).click();
  await expect(box).toHaveValue(
    "Keep this draft.\n\n> Ready for a new role?\n> Bring a job description to our next workshop\n\n",
  );
  await page.getByRole("button", { name: "Choose design 3" }).click();
  await page.getByRole("button", { name: "Return reply to chat" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("ideas-phone.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.getByRole("button", { name: "Edit this design" }).click();
  const review = page.getByRole("dialog", { name: "Use in a post" });
  await expect(review.getByLabel("Headline", { exact: true })).toHaveValue(ideas[2]!.headline);
  await expect(review.getByRole("radio", { name: "Bloom" })).toBeChecked();
  expect(await app.call("content.projects", {}, ws)).toHaveLength(0);
  await review.getByLabel("Line under it").fill("Start on Saturday");
  await review.getByRole("button", { name: "Save to Projects" }).click();
  await expect(page.getByRole("dialog", { name: "Draft saved" })).toBeVisible();
  const projects = (await app.call("content.projects", {}, ws)) as ProjectSummary[];
  expect(projects).toHaveLength(1);
  const p = await app.call("content.project_get", { id: projects[0]!.id }, ws);
  expect(p).toMatchObject({
    state: "draft",
    body: { template: "bloom", slots: { headline: ideas[2]!.headline, subline: "Start on Saturday" } },
  });
  expect(JSON.stringify(p)).not.toContain("new role");
});
test("adjust an estimate and quote just the calculation without sending a message", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio");
  const c = (await app.call("conversations.create", { title: "Pricing" }, ws)) as Conversation;
  const prompt = "Is this price sustainable?";
  app.ai.turns.push({
    when: prompt,
    steps: [() => ({ text: "Try changing your capacity to see the effect.\n\n" + block("offer", offer) })],
  });
  await app.open(page, "/chat/" + c.id, ws);
  await page.setViewportSize({ width: 1320, height: 860 });
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill(prompt);
  await box.press("Enter");
  const input = page.getByRole("textbox", { name: "Price per order", exact: true });
  await expect(input).toHaveValue("2000");
  await expect(page.getByText("Over capacity by 6")).toBeVisible();
  await expect(page.getByText("Orders to break even · 3")).toBeVisible();
  await expect(page.getByText("₹14,000", { exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("price.png") });
  const quote = page.getByRole("button", { name: "Quote estimate in draft" });
  await input.fill("");
  await expect(quote).toBeDisabled();
  await input.fill("450");
  await expect(page.getByText("Every order adds a loss of ₹50.")).toBeVisible();
  await page.getByRole("button", { name: "Reset figures" }).click();
  await page.getByRole("textbox", { name: "Monthly capacity", exact: true }).fill("2");
  await expect(page.getByText(/above capacity/)).toBeVisible();
  await page.getByRole("button", { name: "Expand interactive reply" }).click();
  const dialog = page.getByRole("dialog", { name: "Portfolio reviews" });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("price-phone.png") });
  expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await dialog.getByRole("button", { name: "Quote estimate in draft" }).click();
  await expect(box).toHaveValue(/Monthly capacity · 2/);
  await expect(box).toHaveValue(/After costs · -₹1,000/);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
});

test("extra posters and invalid assumptions stay as text without any project or outgoing request", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Workshop planning");
  const c = (await app.call("conversations.create", { title: "Proofs" }, ws)) as Conversation;
  const prompt = "Compare different posters";
  const text = [
    block("poster", ideas),
    block("poster", ideas),
    block("offer", { ...offer, price: "=2*50" }),
    block("poster", [{ headline: "Bad", image: "https://unused.invalid/file" }]),
  ].join("\n\n");
  const requests: string[] = [];
  page.on("request", (r) => {
    if (r.url().includes("unused.invalid")) requests.push(r.url());
  });
  app.ai.turns.push({ when: prompt, steps: [() => ({ text })] });
  await app.open(page, "/chat/" + c.id, ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill(prompt);
  await box.press("Enter");
  await expect(page.getByRole("img", { name: /Preview of/ })).toHaveCount(3);
  await expect(page.getByText(/This preview is incomplete/)).toHaveCount(3);
  await expect(page.getByRole("button", { name: "Edit this design" })).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Quote estimate in draft" })).toHaveCount(0);
  expect(requests).toEqual([]);
  expect(await app.call("content.projects", {}, ws)).toHaveLength(0);
});
