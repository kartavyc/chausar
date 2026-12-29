import type { PostResult } from "@/contracts";
import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

async function post(app: Stage, ws: string, text: string, published: number) {
  const { id } = (await app.call(
    "social.schedule",
    { channel: "instagram", text, due_at: published },
    ws,
  )) as { id: string };
  // A fictional owner's historical record. No connected account, approvals or publication.
  await app.call("social.done", { id, posted_at: published }, ws);
}

async function enter(page: Page, guide: boolean) {
  await page.getByRole("button", { name: "Add results" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Account", { exact: true }).fill("pune");
  await dialog.getByRole("combobox", { name: "Distribution" }).click();
  await page.getByRole("option", { name: "Unpaid" }).click();
  await dialog.getByRole("combobox", { name: "Placement and format" }).click();
  await page.getByRole("option", { name: "Feed photo" }).click();
  await dialog.getByLabel("Offer", { exact: true }).fill("Fitting");
  await dialog.getByRole("combobox", { name: "Source of the counts" }).click();
  await page.getByRole("option", { name: "Post analytics and business records" }).click();
  await dialog.getByLabel("Post views").fill(guide ? "1,200" : "12,000");
  await dialog.getByLabel("Accounts reached").fill(guide ? "1000" : "9000");
  await dialog.getByLabel("Tracked enquiries").fill(guide ? "8" : "2");
  await dialog.getByLabel("Shares").fill("0");
  if (guide) await dialog.getByLabel("Saves").fill("35");
  const save = dialog.getByRole("button", { name: "Save results" });
  await save.click();
  await expect(dialog.getByRole("alert")).toContainText("Give the post tag");
  await dialog.getByLabel("Unique post tag").fill(guide ? "guide" : "before");
  await save.click();
  await expect(dialog).toBeHidden();
}

test("compare enquiry records and attention in Content, then review, correct and remove them from Posts", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Pune fitting");
  await post(app, ws, "Before and after", Date.UTC(2025, 10, 1));
  await post(app, ws, "Fitting guide", Date.UTC(2025, 10, 8));
  await app.call(
    "social.schedule",
    { text: "Not yet published", channel: "instagram", due_at: Date.UTC(2025, 10, 9) },
    ws,
  );
  const path = "/content?view=posts&month=2025-11";
  await app.open(page, path, ws);
  await page.getByText("Review post results", { exact: true }).click();
  const choice = page.getByRole("combobox", { name: "Published post" });
  await expect(choice).toContainText("Fitting guide");
  await choice.click();
  await expect(page.getByRole("option")).toHaveCount(2);
  await page.getByRole("option", { name: /Before and after/ }).click();
  await enter(page, false);
  await expect(page.locator("dl div").filter({ hasText: "Shares" })).toHaveText("Shares0");
  await expect(page.locator("dl div").filter({ hasText: "Saves" })).toHaveText("SavesNot reported");
  await choice.click();
  await page.getByRole("option", { name: /Fitting guide/ }).click();
  await enter(page, true);
  await expect(page.getByText("Tracked enquiries · 8 for “Fitting guide”")).toBeVisible();
  await expect(page.getByText("Post views · 12,000 for “Before and after”")).toBeVisible();
  await expect(page.getByText(/35 \/ 1,000 \(3.5%\)/)).toBeVisible();
  await expect(page.getByText(/Too early to compare/)).toBeVisible();
  await expect(page.getByText(/Try opening with a customer/)).toBeVisible();
  await page.getByText("Counts and sources for 2 posts").click();
  await expect(page.getByRole("table").getByRole("row")).toHaveCount(3);
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.setViewportSize({ width: 1280, height: 860 });
  const reopened = await page.context().newPage();
  await page.close();
  await app.open(reopened, "/posts?month=2025-11", ws);
  await reopened.getByText("Review post results", { exact: true }).click();
  await expect(reopened.getByText(/Entered from Post analytics and business records/)).toBeVisible();
  await reopened.getByRole("button", { name: "Read the post" }).click();
  const detail = reopened.getByRole("dialog");
  await detail.getByText("Saved post results").click();
  await expect(detail.getByText(/First 24 hours · No saved results/)).toBeVisible();
  await expect(detail.locator("dl div").filter({ hasText: "Tracked enquiries" })).toHaveText(
    "Tracked enquiries8",
  );
  await reopened.keyboard.press("Escape");
  const period = reopened.getByRole("combobox", { name: "Measurement window" });
  await period.click();
  await reopened.getByRole("option", { name: "First 24 hours" }).click();
  await expect(reopened.getByText(/Results for 0 of 2/)).toBeVisible();
  await period.click();
  await reopened.getByRole("option", { name: "First 7 days" }).click();
  await expect(reopened.getByText("Tracked enquiries · 8 for “Fitting guide”")).toBeVisible();
  if (process.env.SHOTS) await reopened.screenshot({ path: process.env.SHOTS + "/review.png" });
  await reopened.getByRole("button", { name: "Edit results" }).click();
  await reopened.getByLabel("Unique post tag").fill("before");
  await expect(reopened.getByRole("button", { name: "Save results" })).toBeDisabled();
  await reopened.getByRole("checkbox", { name: /I checked these counts/ }).check();
  await reopened.getByRole("button", { name: "Save results" }).click();
  await expect(reopened.getByText(/Several posts use this tag/)).toBeVisible();
  await expect(reopened.getByText(/Tracked enquiries · 8 for/)).toHaveCount(0);
  await reopened.getByRole("button", { name: "Edit results" }).click();
  await reopened.getByRole("button", { name: "Remove results" }).click();
  await reopened.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(reopened.getByText(/Results for 1 of 2/)).toBeVisible();
  await reopened.close();
  const after = (await app.call("social.month", { month: "2025-11" }, ws)) as { posts: { state: string }[] };
  expect(after.posts.map((p) => p.state)).toEqual(["done", "done", "draft"]);
});

test("Hindi review at phone width keeps an open window out of comparisons", async ({ app, page }) => {
  const ws = await app.workspace("Hindi review");
  await post(app, ws, "नाप कैसे लें", Date.now());
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/posts", ws);
  await page.getByText("पोस्ट के नतीजे देखें").press("Enter");
  await page.getByRole("button", { name: "नतीजे जोड़ें" }).click();
  await expect(page.getByText(/अवधि अभी पूरी नहीं हुई/)).toBeVisible();
  await page.getByRole("button", { name: "नतीजे सहेजें" }).click();
  await expect(page.getByRole("dialog").getByRole("alert")).toContainText("पूरी अवधि");
  await page.keyboard.press("Escape");
  await expect(page.getByText(/में से 0 के नतीजे/)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("a shared tab does not restore owner counts for a paired viewer", async ({ app, page }) => {
  const ws = await app.workspace("Shared posts");
  await post(app, ws, "Before and after", Date.UTC(2025, 10, 1));
  await app.open(page, "/posts?month=2025-11", ws);
  await page.getByText("Review post results", { exact: true }).click();
  await enter(page, false);
  await expect(page.getByText(/Entered from Post analytics and business records/)).toBeVisible();
  const { code } = (await app.call("devices.pair_start", {
    name: "Observer",
    role: "viewer",
    workspaces: [ws],
  })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Observer" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/posts?month=2025-11");
  await expect(page.getByRole("heading", { name: "Posts", level: 1 })).toBeVisible();
  await expect(page.getByRole("button", { name: "Write a post" })).toHaveCount(0);
  await expect(page.getByText("Review post results", { exact: true })).toHaveCount(0);
  await expect(page.getByText(/Post analytics and business records/)).toHaveCount(0);
});

test("a new month can use earlier readings but a different manual account cannot", async ({ app, page }) => {
  const ws = await app.workspace("Calendar check");
  await post(app, ws, "Before and after", Date.UTC(2025, 9, 27));
  await post(app, ws, "Fitting guide", Date.UTC(2025, 10, 5));
  await app.open(page, "/posts?month=2025-09", ws);
  const review = page.getByText("Review post results", { exact: true });
  await review.click();
  await expect(page.getByText(/Choose a month with published posts/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Add results" })).toHaveCount(0);
  const next = page.getByRole("button", { name: "Next month" });
  await next.click();
  await expect(page.getByRole("heading", { name: "October 2025", exact: true })).toBeVisible();
  await review.click();
  await enter(page, false);
  await next.click();
  await expect(page.getByRole("heading", { name: "November 2025", exact: true })).toBeVisible();
  await review.click();
  await enter(page, true);
  await expect(page.getByText("1 comparable earlier post")).toBeVisible();
  await page.getByRole("button", { name: "Edit results" }).click();
  await page.getByLabel("Account", { exact: true }).fill("other");
  const save = page.getByRole("button", { name: "Save results" });
  await expect(save).toBeDisabled();
  await page.getByRole("checkbox", { name: /I checked these counts/ }).check();
  await save.click();
  await expect(page.getByText("0 comparable earlier posts")).toBeVisible();
  await expect(page.getByText("Before and after", { exact: false })).toHaveCount(0);
});

test("an open correction cannot replace newer figures, with Hindi recovery", async ({ app, page }) => {
  const ws = await app.workspace("Two screens");
  await post(app, ws, "Fitting guide", Date.UTC(2025, 10, 8));
  await app.open(page, "/posts?month=2025-11", ws);
  await page.getByText("Review post results", { exact: true }).click();
  await enter(page, true);
  const [saved] = (await app.call("social.results", { month: "2025-11", days: 7 }, ws)) as PostResult[];
  expect(saved?.owner_entered).toBe(true);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.reload();
  await page.getByText("पोस्ट के नतीजे देखें").click();
  await page.getByRole("button", { name: "नतीजे बदलें" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("टैग से जुड़ी पूछताछ").fill("9");
  await app.call(
    "social.save_result",
    {
      key: { id: saved!.post.id, revision: saved!.revision, days: 7 },
      reading: { ...saved!.reading!, counts: { ...saved!.reading!.counts, enquiries: 6 } },
    },
    ws,
  );
  await dialog.getByRole("button", { name: "नतीजे सहेजें" }).click();
  await expect(dialog.getByRole("alert")).toContainText("सहेजे हुए नतीजे बदल गए हैं");
  await page.keyboard.press("Escape");
  await expect(page.locator("dl div").filter({ hasText: "टैग से जुड़ी पूछताछ" })).toHaveText("टैग से जुड़ी पूछताछ6");
});
