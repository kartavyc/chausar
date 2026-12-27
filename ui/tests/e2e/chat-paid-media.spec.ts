/**
 * Stopping a chat does not stop a provider. The real engine orders from a stand-in that speaks fal's
 * queue on this computer, with a made-up key, so nothing here can reach a real account or charge one.
 */
import { createServer } from "node:http";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import type { Approval, Generation, Message, Receipt } from "../../src/contracts";
import { KEYS, expect, test, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";
import { png } from "./pictures";

/** An order stays in progress until the test says how it ends. Every order it was sent is kept. */
async function falStandIn() {
  const orders: string[] = [];
  let end: "COMPLETED" | "FAILED" | null = null;
  let url = "";
  const server = createServer(async (q, r) => {
    let body = "";
    for await (const d of q) body += String(d);
    const say = (status: number, out: object) => {
      r.writeHead(status, { "content-type": "application/json" });
      r.end(JSON.stringify(out));
    };
    const path = new URL(q.url ?? "/", url).pathname;
    if (path === "/out.png") {
      r.writeHead(200, { "content-type": "image/png" });
      return r.end(Buffer.from(png(64, 64, 40), "base64"));
    }
    if (q.headers.authorization !== "Key fictional-key") return say(401, { detail: "Invalid key" });
    if (q.method === "POST") {
      const id = `order-${orders.push((JSON.parse(body) as { prompt: string }).prompt)}`;
      return say(200, {
        request_id: id,
        status_url: `${url}/jobs/${id}/status`,
        response_url: `${url}/jobs/${id}`,
      });
    }
    // The free key check asks about a request that does not exist.
    if (path.includes("/requests/")) return say(404, { detail: "Request not found" });
    if (path.endsWith("/status")) return say(200, { status: end ?? "IN_PROGRESS" });
    return say(200, {
      actual_cost: { minor: 2, currency: "USD" },
      images: [{ url: `${url}/out.png` }],
    });
  });
  url = `http://127.0.0.1:${await listenLocal(server, 0)}`;
  return {
    url,
    orders,
    finish: (how: "COMPLETED" | "FAILED") => (end = how),
    async stop() {
      server.closeAllConnections();
      await new Promise<void>((done) => server.close(() => done()));
    },
  };
}

async function studio(app: Stage, base: string) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Gulmohar Studio");
  // The probe and the paid adapter each have their own address setting.
  const key = "content.provider.fal.base_url";
  await app.call("settings.set", { key, value: base });
  expect(await app.call("settings.get", { key })).toBe(base);
  const { connection_id } = (await app.call(
    "connections.start",
    { connector: "fal", config: { base_url: base } },
    ws,
  )) as { connection_id: string };
  await app.call("connections.finish", { connection_id, values: { token: "fictional-key" } }, ws);
  return ws;
}

const words = {
  en: {
    request: "Order a picture of the marigold stall",
    prompt: "A marigold stall at first light",
    card: /Generate a picture/,
    approve: "Approve order",
    approved: "Order approved",
    quote: "Estimated $0.01 USD",
    send: "Send",
    stop: "Stop",
    warning: "The provider may still finish them and charge you. Nothing will be ordered again",
    order: "Paid order: ",
    estimate: "Estimated $0.01 USD. Actual charge not known.",
    pending: "Still pending",
    end: "Delivered",
    finalCost: "Charged $0.02 USD",
    reason: null,
  },
  hi: {
    request: "गेंदे की दुकान की तस्वीर मँगवाओ",
    prompt: "सुबह की पहली रोशनी में गेंदे की दुकान",
    card: /तस्वीर/,
    approve: "ऑर्डर मंज़ूर करें",
    approved: "ऑर्डर मंज़ूर हुआ",
    quote: "अनुमानित $0.01 USD",
    send: "भेजें",
    stop: "रोकें",
    warning: "प्रदाता इन्हें फिर भी पूरा करके शुल्क ले सकता है। कुछ भी दोबारा ऑर्डर नहीं होगा",
    order: "शुल्क वाला ऑर्डर: ",
    estimate: "अनुमानित $0.01 USD। असल शुल्क पता नहीं है।",
    pending: "अभी बाकी है",
    end: "काम नहीं हुआ",
    finalCost: "अनुमानित $0.01 USD। असल शुल्क पता नहीं है।",
    reason: "सेवा ने इसे बनाना रोक दिया",
  },
};

async function generationRecords(app: Stage, ws: string) {
  const generations = (await app.call("content.generations", {}, ws)) as Generation[];
  const receipts = (await app.call("receipts.list", {}, ws)) as Receipt[];
  return { generations, receipts: receipts.filter((r) => r.tool === "content.generate") };
}

async function fits(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
}

for (const { language, outcome, width } of [
  { language: "en", outcome: "COMPLETED", width: 1280 },
  { language: "hi", outcome: "FAILED", width: 390 },
] as const) {
  const w = words[language];
  const how = outcome === "COMPLETED" ? "delivery" : "failure";
  test(`${language}: a stopped paid order warns in its chat and tells its ${how} there once across restarts`, async ({
    page,
    fresh: app,
  }, info) => {
    test.setTimeout(60_000);
    const provider = await falStandIn();
    const log = page.getByRole("log");
    try {
      const ws = await studio(app, provider.url);
      app.ai.turns.push(
        {
          when: w.request,
          steps: [
            () => ({
              tool: {
                name: "content.generate",
                input: { kind: "image", provider: "fal", prompt: w.prompt, confirm_cost: true },
              },
            }),
          ],
        },
        // The agent is still at work after the yes, so there is something to stop.
        { when: "The owner said yes", steps: [() => new Promise<never>(() => {})] },
      );
      await page.setViewportSize({ width, height: 844 });
      await page.addInitScript(
        (language) => localStorage.setItem("chausar.prefs", JSON.stringify({ language })),
        language,
      );
      await app.open(page, "/", ws);
      await page.getByRole("textbox").first().fill(w.request);
      // Enter only breaks the line on a narrow screen.
      await page.getByRole("button", { name: w.send, exact: true }).click();

      const card = page.getByRole("article", { name: w.card });
      const approve = card.getByRole("button", { name: w.approve, exact: true });
      await expect(approve).toBeVisible();
      await expect(card.getByText(w.quote, { exact: true })).toBeVisible();
      await expect(card.getByText(w.prompt, { exact: true })).toBeVisible();
      await fits(page);
      const [asked] = (await app.call("approvals.list", {}, ws)) as Approval[];
      expect(asked).toMatchObject({
        tool: "content.generate",
        effect: "spend",
        facts: { amount: { minor: 1, currency: "USD" } },
        input: { provider: "fal", prompt: w.prompt },
      });
      expect(asked?.facts.shown).toContainEqual(
        expect.objectContaining({ label: "Sent to", text: provider.url }),
      );
      expect(provider.orders).toEqual([]);
      await approve.click();
      await expect
        .poll(async () => (await generationRecords(app, ws)).generations[0]?.state)
        .toBe("submitted");
      // A yes placed the order. Nothing says it was paid: the charge is not known.
      await expect(card.getByText(w.approved, { exact: true })).toBeVisible();

      await page.getByRole("button", { name: w.stop, exact: true }).click();
      const order = log.getByRole("region", { name: w.order + w.prompt });
      await expect(order).toHaveCount(1);
      await expect(order).toContainText(w.estimate);
      await expect(order).toContainText(w.pending);
      await expect(log.getByText(w.warning)).toBeVisible();
      await fits(page);
      await page.screenshot({ path: info.outputPath("pending.png") });

      // The order ends while Chausar is not running.
      await app.kill();
      provider.finish(outcome);
      await app.restart();
      await page.reload();
      // The stop notice follows the order, and one new message tells its end.
      await expect(order).toHaveCount(2, { timeout: 20_000 });
      for (const row of await order.all()) {
        await expect(row).toContainText(w.end);
        await expect(row).toContainText(w.finalCost);
      }
      if (w.reason) {
        await expect(order.last()).toContainText(w.reason);
      } else {
        const image = log.getByRole("img", { name: /marigold stall/i });
        await expect(image).toBeVisible();
        await expect.poll(() => image.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(64);
      }
      await fits(page);
      await order.last().scrollIntoViewIfNeeded();
      await page.screenshot({ path: info.outputPath(`${how}.png`) });
      const axe = await new AxeBuilder({ page })
        .include('[role="log"]')
        .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
        .analyze();
      expect(axe.violations.map((v) => v.id)).toEqual([]);

      const { generations, receipts } = await generationRecords(app, ws);
      expect(generations).toMatchObject([
        outcome === "COMPLETED"
          ? { state: "done", charge: { source: "provider", amount: { minor: 2, currency: "USD" } } }
          : { state: "failed", charge: null, asset_ids: [] },
      ]);
      expect(receipts).toMatchObject([{ id: generations[0]!.receipt_id, state: "confirmed", attempts: 1 }]);
      const run = asked?.actor.kind === "agent" ? asked.actor.run_id : "";
      const { conversation_id } = (await app.call("runs.get", { id: run }, ws)) as {
        conversation_id: string;
      };
      const told = async () =>
        ((await app.call("messages.list", { conversation_id }, ws)) as Message[])
          .flatMap((m) => m.parts)
          .flatMap((p) => (p.type === "paid_media" ? [p.media.stage] : []))
          .sort();
      const once = ["pending", outcome === "COMPLETED" ? "delivered" : "failed"].sort();
      expect(await told()).toEqual(once);

      // Another restart says nothing again and orders nothing again.
      await app.kill();
      await app.restart();
      await page.reload();
      await expect(order).toHaveCount(2);
      expect(await told()).toEqual(once);
      expect((await generationRecords(app, ws)).receipts).toEqual(receipts);
      expect(provider.orders).toEqual([w.prompt]);
    } finally {
      await provider.stop();
    }
  });
}
