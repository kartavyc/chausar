import { expect, test } from "./fixtures";

test("a guest sees only the reviewed marketplace summary and revoking disables both links", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Private workshop");
  await app.open(page, "/market?panel=package:skill%2Fdata-audit%40chausar", ws);
  await page.getByRole("button", { name: "Share a public preview" }).click();
  const review = page.getByRole("dialog", { name: "Share a public preview" });
  await expect(review).toContainText("Data audit");
  await expect(review).toContainText("only on this computer");
  await review.getByRole("button", { name: "Create one-hour link" }).click();
  const link = review.getByLabel("Preview link", { exact: true });
  await expect(link).toBeVisible();
  const url = new URL(await link.inputValue());
  expect(url.origin).toBe(new URL(app.url).origin);
  expect(url.pathname).toMatch(/^\/market-preview\/[0-9a-f]{64}$/);
  const guest = await browser.newPage();
  try {
    const res = await guest.goto(url.href);
    expect(res?.status()).toBe(200);
    expect(res?.headers()["cache-control"]).toContain("no-store");
    expect(res?.headers()["referrer-policy"]).toBe("no-referrer");
    await expect(guest.getByRole("heading")).toHaveText("Data audit");
    await expect(guest.locator("body")).not.toContainText("Private workshop");
    await expect(guest.locator("body")).not.toContainText("Establish the unit of one row");
    const gotoReview = await guest.getByRole("link", { name: /Review in Chausar/ }).getAttribute("href");
    expect(gotoReview).toMatch(/^\/market\?panel=package:preview\/[0-9a-f]{32}$/);
    expect(gotoReview).not.toContain(url.pathname.split("/").pop()!);
    await review.getByRole("button", { name: "Done" }).click();
    await app.open(page, gotoReview + "&install=1", ws);
    await expect(page.getByRole("button", { name: "Install", exact: true })).toBeVisible();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await app.open(page, "/market?view=shared", ws);
    const revoke = page.getByRole("button", { name: "Revoke link" });
    await revoke.click();
    await expect(revoke).toHaveCount(0);
    expect((await guest.reload())?.status()).toBe(404);
    await expect(guest.locator("body")).not.toContainText("Data audit");
    await app.open(page, gotoReview!, ws);
    await expect(page.getByText("This preview is unavailable. Ask for a new link.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
  } finally {
    await guest.close();
  }
});
