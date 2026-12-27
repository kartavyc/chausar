/**
 * The numbers of the job-search service, with the invented people of the other careers tests: each
 * figure opens the people behind it, no share is given over two people, what is not known says so,
 * and a weekly report is read as the person gets it. By keys alone where it matters.
 */
import { waiting } from "./careers-story";
import { expect, test } from "./fixtures";

test("the numbers open the people behind them, and say what is not known", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar numbers");
  const ready = await waiting(app.call, ws);
  await waiting(app.call, ws, "told", { name: "Meera Iyer", phone: "+91 98450 11202" });
  await app.call("careers.report", { candidate_id: ready.person }, ws);

  await app.open(page, "/careers/numbers", ws);
  const main = page.getByRole("main");
  await expect(main.getByRole("heading", { name: "People by stage" })).toBeVisible();

  // Both were invited and both agreed: two of two, and two people are too few for a share.
  const row = main.getByRole("listitem").filter({ hasText: /Invited, then agreed to take part/ });
  const step = row.getByRole("button", { name: /Invited, then agreed to take part/ });
  await expect(row).toContainText("2 of 2");
  await expect(row).toContainText("Too few people for a share");
  await expect(main.getByText("%")).toHaveCount(0);

  // Opened from the keyboard: the people behind the figure.
  await step.focus();
  await page.keyboard.press("Enter");
  const panel = page.getByRole("complementary").or(page.getByRole("dialog")).last();
  await expect(panel.getByText("Aarav Kulkarni")).toBeVisible();
  await expect(panel.getByText("Meera Iyer")).toBeVisible();
  await page.keyboard.press("Escape");

  // Money: nothing invented.
  await expect(main.getByText("No price decided yet")).toBeVisible();
  await expect(
    main.getByText("Fees are unknown. Linked payment records still need provider verification."),
  ).toBeVisible();
  await expect(main.getByText("Not known until the fees are known.")).toBeVisible();

  // The weekly report, as Aarav gets it; Meera has none and none is made by looking.
  await main.getByRole("button", { name: /Aarav Kulkarni/ }).click();
  await expect(panel.getByText("As the person gets it")).toBeVisible();
  await expect(panel.getByText(/Your week/)).toBeVisible();
  await page.keyboard.press("Escape");
  await main.getByRole("button", { name: /Meera Iyer/ }).click();
  await expect(panel.getByText("No report has been made for this person yet.")).toBeVisible();
  const made = (await app.call("careers.reports", { candidate_id: ready.person }, ws)) as unknown[];
  expect(made).toHaveLength(1);
});
