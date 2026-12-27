import AxeBuilder from "@axe-core/playwright";
import { test, expect } from "./fixtures";
import type { Page } from "@playwright/test";

const box = (page: Page) => page.locator("textarea[data-message]").first();

test("Home previews each question before opening a draft and leaves other workspaces alone", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Spring studio");
  await app.workspace("Private work");
  await page.setViewportSize({ width: 1280, height: 800 });
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  const earn = main.getByRole("button", { name: /Find out how I could earn/ });
  const testWeek = main.getByRole("button", { name: /Describe my business/ });
  const cv = main.getByRole("button", { name: /Start from my CV/ });
  await earn.focus();
  await expect(earn).toHaveAccessibleDescription(/first customer/);
  await expect(main.getByText(/Ask about my skills and time/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("home-first.png"), animations: "disabled" });
  await earn.press("Tab");
  await expect(testWeek).toBeFocused();
  await expect(main.getByText(/Help me grow the business/)).toBeVisible();
  await expect(main.getByText(/Ask about my skills and time/)).toBeHidden();
  await expect(box(page)).toHaveValue("");
  let picked = 0;
  page.on("filechooser", () => picked++);
  await cv.hover();
  await expect(main.getByText(/Here is my CV/)).toBeVisible();
  expect(picked).toBe(0);
  await expect(app.call("conversations.list", {}, ws)).resolves.toEqual([]);
  const axe = await new AxeBuilder({ page })
    .include("main")
    .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
    .analyze();
  expect(axe.violations.map((v) => v.id)).toEqual([]);
  await testWeek.focus();
  const text = await main.getByText(/Help me grow the business/).textContent();
  await testWeek.press("Enter");
  await expect(box(page)).toBeFocused();
  await expect(box(page)).toHaveValue(text!);
  await cv.click();
  await expect(main.getByText("Your current draft is unchanged.")).toBeVisible();
  expect(picked).toBe(0);
  await main.getByRole("button", { name: "Dismiss", exact: true }).click();
  await expect(box(page)).toHaveValue(text!);
  await main.getByRole("button", { name: "Other ways to begin" }).click();
  await expect(main.getByRole("button", { name: /Start from my LinkedIn/ })).toBeVisible();
  await page.goto(app.url + "/chat/new");
  await page.getByRole("button", { name: "Who can read this chat?" }).click();
  await page
    .getByRole("region", { name: "Switch workspace" })
    .getByRole("button", { name: "Private work" })
    .click();
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect(box(page)).toHaveValue("");
  await expect(main.getByText("Your current draft is unchanged.")).toHaveCount(0);
  await expect(app.call("runs.list", {}, ws)).resolves.toEqual([]);
});

test("a pricing question fits a phone and the new-chat file shortcut waits for consent when a file is attached", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Ceramics shop");
  await page.setViewportSize({ width: 1360, height: 820 });
  await app.open(page, "/chat/new", ws);
  const pricing = page.getByRole("button", { name: "Test my pricing" });
  await pricing.hover();
  const prompt = page.getByText(/Help me test a price/);
  await expect(prompt).toBeVisible();
  await expect(pricing).toHaveAccessibleDescription(/price, costs, demand/);
  await page.screenshot({ path: info.outputPath("chat-pricing.png"), animations: "disabled" });
  await page.setViewportSize({ width: 390, height: 844 });
  await pricing.focus();
  await expect(prompt).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.screenshot({ path: info.outputPath("chat-pricing-mobile.png"), animations: "disabled" });
  const text = await prompt.textContent();
  await pricing.press("Enter");
  await expect(box(page)).toHaveValue(text!);
  await expect(box(page)).toBeFocused();
  await box(page).fill("");
  await page.setViewportSize({ width: 1360, height: 820 });
  const picker = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach files", exact: true }).click();
  await (
    await picker
  ).setFiles({ name: "pricing.txt", mimeType: "text/plain", buffer: Buffer.from("Synthetic product costs") });
  await expect(page.getByRole("button", { name: "Remove pricing.txt" })).toBeVisible();
  let choosers = 0;
  page.on("filechooser", () => choosers++);
  await page.getByRole("button", { name: "Review a file", exact: true }).click();
  await expect(page.getByText("Your current draft is unchanged.")).toBeVisible();
  expect(choosers).toBe(0);
  await expect(box(page)).toHaveValue("");
  const requested = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add and choose a file", exact: true }).click();
  await (await requested).setFiles([]);
  expect(choosers).toBe(1);
  await expect(box(page)).toHaveValue(/Summarise the attached file/);
  await expect(page.getByRole("button", { name: "Remove pricing.txt" })).toBeVisible();
  await expect(app.call("conversations.list", {}, ws)).resolves.toEqual([]);
});
