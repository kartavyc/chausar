import type { Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

const products = [
  {
    title: "Fern desk lamp",
    price: "₹800",
    store: "Fern shop",
    detail: "Adjustable shade",
    href: "https://store.example/fern",
    images: [
      "https://photo.example/fern.png",
      "https://catalog.example/fern.webp",
      "https://localhost/hidden",
    ],
  },
  { title: "Oak desk lamp", price: "₹920", in_stock: false },
  { title: "Willow desk lamp", price: "₹1,000", images: ["https://127.0.0.1/hidden.svg"] },
];

test("compare listing cards and keep quantities in the thread cart across an engine restart", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Lamp studio");
  const chat = (await app.call("conversations.create", { title: "Desk lighting" }, ws)) as Conversation;
  const prompt = "Compare three desk lamps.";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ text: "Three options for the desk.\n\n```products\n" + JSON.stringify(products) + "\n```" }),
    ],
  });
  const web: string[] = [];
  const photoCalls: string[] = [];
  page.on("websocket", (socket) => {
    socket.on("framesent", ({ payload }) => {
      if (payload.toString().includes('"messages.product_photo"')) photoCalls.push(payload.toString());
    });
  });
  page.on("request", (request) => {
    if (new URL(request.url()).hostname.endsWith(".example")) web.push(request.url());
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const draft = page.locator("textarea[data-message]");
  await draft.fill(prompt);
  await draft.press("Enter");

  const comparison = page.getByRole("region", { name: "Product comparison" });
  const fern = comparison.getByRole("article", { name: "Fern desk lamp" });
  const oak = comparison.getByRole("article", { name: "Oak desk lamp" });
  const willow = comparison.getByRole("article", { name: "Willow desk lamp" });
  await expect(fern.getByText("₹800")).toBeVisible();
  await expect(oak.getByText("Out of stock")).toBeVisible();
  await expect(oak.getByRole("button", { name: /Add .* to cart/ })).toHaveCount(0);
  await expect(willow.getByRole("button", { name: /Load photo/ })).toHaveCount(0);

  const photos = fern.getByRole("combobox", { name: "Choose product photo" });
  await expect(photos.locator("option")).toHaveCount(2);
  await photos.selectOption("1");
  await expect(fern.getByRole("button", { name: "Load photo from catalog.example" })).toBeVisible();
  await expect(fern.getByRole("img")).toHaveCount(0);
  expect(web).toEqual([]);
  expect(photoCalls).toEqual([]);

  await fern.getByRole("button", { name: "Add Fern desk lamp to cart" }).click();
  await page.getByRole("button", { name: "Thread cart (1)" }).click();
  const cart = page.getByRole("dialog", { name: "Thread cart" });
  await expect(cart.getByText("Fern desk lamp", { exact: true })).toBeVisible();
  await cart.getByRole("button", { name: "Increase quantity" }).click();
  await expect
    .poll(async () => {
      const entries = (await app.call("conversations.cart", { conversation_id: chat.id }, ws)) as {
        quantity: number;
      }[];
      return entries[0]?.quantity;
    })
    .toBe(2);
  await expect(cart.getByRole("button", { name: /checkout|pay/i })).toHaveCount(0);

  await app.kill();
  await app.restart();
  await page.reload();
  await page.getByRole("button", { name: "Thread cart (2)" }).click();
  await expect(cart.getByText("Fern desk lamp", { exact: true })).toBeVisible();
  await cart.getByRole("button", { name: "Show source message" }).click();
  await expect(fern).toBeVisible();
  await expect(cart).toHaveCount(0);

  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  await expect(page.getByRole("region", { name: "उत्पादों की तुलना" })).toBeVisible();
  await page.getByRole("button", { name: "चैट की कार्ट (2)" }).click();
  const hindiCart = page.getByRole("dialog", { name: "चैट की कार्ट" });
  await hindiCart.getByRole("button", { name: "Fern desk lamp कार्ट से हटाएँ" }).click();
  await expect(hindiCart.getByText("आपकी कार्ट खाली है।")).toBeVisible();
  expect(web).toEqual([]);
  expect(photoCalls).toEqual([]);
});
