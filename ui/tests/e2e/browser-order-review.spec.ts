import { createServer } from "node:http";
import type { Approval, Conversation, Tab } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

for (const language of ["en", "hi"] as const) {
  test(`a changed basket needs a fresh decision before the local shop sees an order (${language})`, async ({
    app,
    page,
  }, info) => {
    test.setTimeout(90_000);
    const hi = language === "hi";
    if (hi) {
      await page.setViewportSize({ width: 390, height: 780 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    const ws = await app.workspace("Ira Furniture");
    const call = (op: string, input: object) => app.call(op, input, ws);
    let quantity = 1;
    const orders: number[] = [];
    const shop = createServer((req, res) => {
      res.setHeader("Content-Type", "text/html; charset=utf-8");
      if (req.url === "/order" && req.method === "POST") {
        orders.push(quantity);
        return res.end("<title>Order received</title><p>Order received</p>");
      }
      if (req.url !== "/basket") return res.writeHead(404).end();
      res.end(`<!doctype html><title>Fixture furniture</title>
      <p>${quantity} ${quantity === 1 ? "chair" : "chairs"}</p><p>Total Rs ${(quantity * 500).toLocaleString("en-IN")}</p>
      <form method="post" action="/order"><button>Place order</button></form>`);
    });
    const port = await listenLocal(shop, 0);
    try {
      const { id: tab } = (await call("browser.open", { url: `http://127.0.0.1:${port}/basket` })) as Tab;
      const chat = (await call("conversations.create", { title: "Furniture order" })) as Conversation;
      const when = "Review the order for the studio.";
      app.ai.turns.push({
        when,
        steps: [
          () => ({
            tool: { name: "browser.click", input: { tab, target: { role: "button", name: "Place order" } } },
          }),
          () => ({ text: "Review the furniture order." }),
        ],
      });
      const pending = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
      await call("messages.send", { conversation_id: chat.id, text: when });
      await expect.poll(pending, { timeout: 18000 }).toHaveLength(1);
      const [first] = await pending();
      expect(first!.facts.bound).toBeTruthy();
      await app.open(page, "/approvals", ws);
      const card = page.getByRole("article").filter({ hasText: "Place order" });
      await expect(card).toContainText("1 chair");
      await expect(card).toContainText("Total Rs 500");
      const pay = card.getByRole("button", {
        name: hi ? "संभावित भुगतान की अनुमति दें" : "Allow possible payment",
        exact: true,
      });
      await expect(pay).toBeEnabled();
      const preview = () => call("browser.approval_picture", { id: first!.id });
      expect(await preview()).toBeTruthy();
      expect(orders).toEqual([]);
      // The price changes after the owner read the first version.
      quantity = 40;
      await call("browser.reload", { tab });
      await pay.click();
      const comparison = card.locator("dl").and(page.getByLabel(hi ? "खरीद में बदलाव" : "Checkout comparison"));
      await expect(comparison).toBeVisible();
      await expect(comparison.locator("dd")).toHaveText([
        "1 chair Total Rs 500",
        "40 chairs Total Rs 20,000",
      ]);
      await expect(
        card.getByRole("button", { name: hi ? "पेज की तस्वीर खोलें" : "Open the picture of the page" }),
      ).toHaveCount(0);
      await expect(
        card.getByRole("button", { name: hi ? "मौजूदा टैब देखें" : "Check the current tab" }),
      ).toBeVisible();
      await expect(card).not.toContainText("preview_");
      expect(await card.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
      await expect(card).toContainText("40 chairs");
      await expect(card).toContainText("Total Rs 20,000");
      expect(orders).toEqual([]);
      await expect(pay).toBeEnabled();
      // Reopening the same approval in another window must not restore
      // the old basket picture under the new details.
      expect(await preview()).toBeNull();
      await pay.scrollIntoViewIfNeeded();
      await page.screenshot({ path: info.outputPath("recheck-order-" + language + ".png") });
      await pay.click();
      await expect
        .poll(async () => ((await call("approvals.get", { id: first!.id })) as Approval).state, {
          timeout: 18000,
        })
        .toBe("done");
      expect(orders).toEqual([40]);
      await page.reload();
      await expect.poll(pending).toHaveLength(0);
      expect(orders).toEqual([40]);
    } finally {
      await call("browser.stop", {}).catch(() => {});
      await closeLocal(shop);
    }
  });
}
