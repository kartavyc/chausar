import { expect, test } from "./fixtures";

test("the AI goes away in the middle of an answer, comes back, and the work goes on", async ({
  page,
  fresh,
}) => {
  test.setTimeout(90_000);
  await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
  await fresh.open(page);
  await page.getByRole("textbox").first().fill("Make me a long list of ideas");
  await page.keyboard.press("Enter");

  const said = page.getByRole("article", { name: "Chausar said" });
  await expect(said.first()).toContainText("Line 6 of the list");
  // Opened while it was being written: every word is there, in order.
  await expect(said.first()).toContainText(/Line 1 of the list you asked for\. Line 2 of the list you asked/);
  await fresh.ai.stop();

  // The stand-in uses a configured loopback address. Losing that endpoint
  // offers address settings, unlike a general provider service outage.
  const retry = page.getByRole("status").filter({
    hasText: "Check the AI server address. Chausar will try again.",
  });
  await expect(retry).toBeVisible();
  await expect(said.first()).toContainText("Cut off here");
  // It is tried again by itself, so it does not ask for the owner.
  await expect(page.getByText("Needs you", { exact: true })).toBeHidden();
  await expect(retry.getByRole("button", { name: "AI settings", exact: true })).toBeVisible();

  await fresh.ai.start();
  await expect(said.last()).toContainText("Line 60 of the list", { timeout: 60_000 });
  await expect(retry).toBeHidden();
  // Said once: the first try is folded away, and still there for whoever wants it.
  const first = page.getByRole("log").getByText(/Line 1 of the list you asked for/);
  await expect(first).toHaveCount(1);
  await page.getByRole("button", { name: "Cut off, then written again" }).first().click();
  await expect(first).toHaveCount(2);
});
