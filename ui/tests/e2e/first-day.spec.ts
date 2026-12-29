/** What a first day showed was confusing (docs/reviews/first-day-critic.md), walked as a person would. */
import { expect, test, sendFromHome } from "./fixtures";

test("a picture from a service not connected yet offers to connect it, never to pay", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bela Garlands");
  await app.open(page, "/", ws);
  await sendFromHome(page, "Make an advert for the garlands");
  const card = page.getByRole("article", { name: /Generate a picture with Google Gemini images/ });
  await expect(
    card.getByText("Google Gemini is not connected yet. Connect it, and this is asked again with its price."),
  ).toBeVisible();
  await expect(card.getByRole("button", { name: /^Pay/ })).toHaveCount(0);
  await card.getByRole("button", { name: "Connect Google Gemini" }).click();
  await expect(page.getByRole("complementary").getByText("Google Gemini").first()).toBeVisible();
});

test("the services people know come first, and tool servers last", async ({ page, app }) => {
  const ws = await app.workspace("Bela Connections");
  await app.open(page, "/connections", ws);
  const main = page.getByRole("main");
  await expect(main.getByText("Gmail", { exact: true })).toBeVisible();
  const text = await main.innerText();
  expect(text.indexOf("Gmail")).toBeLessThan(text.indexOf("Discord"));
  expect(text.indexOf("Discord")).toBeLessThan(text.indexOf("Tool servers"));
});

test("a customer reads the same on Customers and Records, and the next ones can be shown", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bela Records");
  for (let i = 0; i < 230; i += 1)
    await app.call(
      "objects.create",
      { type: "customer", fields: { name: `Customer ${i}`, phone: "+919800000001" } },
      ws,
    );
  await app.open(page, "/records", ws);
  const main = page.getByRole("main");
  await main.getByRole("link", { name: "Customer fields and views" }).click();
  await expect(main.getByText("First 200 of 230")).toBeVisible();
  await expect(main.getByText("+91 98000 00001").first()).toBeVisible();
  await expect(main.getByText("Active").first()).toBeVisible();
  await main.getByRole("button", { name: "Show 30 more" }).click();
  await expect(main.getByText("230 records")).toBeVisible();
  await page.goto(`${app.url}/customers`);
  await expect(page.getByRole("main").getByText("+91 98000 00001").first()).toBeVisible();
  await expect(page.getByRole("main").getByText("Active").first()).toBeVisible();
});
