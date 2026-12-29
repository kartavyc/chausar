import { createServer } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { NoticesNow, Watched } from "../../src/contracts";
import { expect, test, KEYS } from "./fixtures";
import { listenLocal } from "./loopback";

const title = "Product variant back in stock";
const hindiTitle = "उत्पाद का चुना गया विकल्प फिर स्टॉक में है";
const subject = "Walking boots";
const variant = "RED-L";

test("desktop watches an exact variant, shows its local alert, and can stop after restart", async ({
  fresh,
  page,
}) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 1280, height: 820 });
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Boot stock");
  const call = <T>(op: string, input: object = {}) => fresh.call(op, input, ws) as Promise<T>;
  await call("briefings.settings_save", {
    morning: false,
    morning_at: "08:00",
    evening: false,
    evening_at: "18:00",
    quiet_from: "00:00",
    quiet_to: "00:00",
  });
  let stock: string | null = "OutOfStock";
  const reads: { method?: string; path?: string; authenticated: boolean }[] = [];
  const shop = createServer((req, res) => {
    reads.push({
      method: req.method,
      path: req.url,
      authenticated: Boolean(req.headers.authorization || req.headers.cookie),
    });
    res.setHeader("content-type", "text/html; charset=utf-8");
    const data = {
      "@type": "ProductGroup",
      hasVariant: [
        { "@type": "Product", sku: variant, offers: { availability: stock } },
        { "@type": "Product", sku: "RED-LL", offers: { availability: "InStock" } },
      ],
    };
    res.end(`<script type="application/ld+json">${JSON.stringify(data)}</script>
      <form action="/checkout" method="post"><button>Buy now</button></form>`);
  });
  const port = await listenLocal(shop, 0);
  try {
    const url = `http://127.0.0.1:${port}/boots?variant=red`;
    await fresh.call("settings.set", { key: "connect.private_hosts", value: [`127.0.0.1:${port}`] });
    const shown: { title: string; body: string }[] = [];
    await page.exposeFunction("recordStockNotice", (n: (typeof shown)[number]) => shown.push(n));
    await page.addInitScript(() => {
      const key = "chausar.prefs";
      localStorage.setItem(
        key,
        JSON.stringify({
          ...JSON.parse(localStorage.getItem(key) ?? "{}"),
          desktopNotices: true,
          noticePreviews: true,
        }),
      );
      document.hasFocus = () => false;
      Object.assign(window, {
        Notification: class {
          static permission = "granted";
          onclick?: () => void;
          constructor(title: string, { body }: NotificationOptions) {
            Object.assign(window, { openStockNotice: () => this.onclick?.() });
            void (
              window as unknown as { recordStockNotice: (n: unknown) => Promise<number> }
            ).recordStockNotice({
              title,
              body,
            });
          }
          close() {}
        },
      });
    });
    await fresh.open(page, "/settings", ws);
    await page.getByRole("button", { name: "Work and apps", exact: true }).click();
    await page.getByRole("link", { name: "Watching", exact: true }).click();
    await page.getByRole("button", { name: "Watch something" }).click();
    const dialog = page.getByRole("dialog", { name: "Watch something" });
    await dialog.getByRole("radio", { name: "A product variant" }).click();
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill(subject);
    await dialog.getByRole("textbox", { name: "Web address" }).fill(url);
    await dialog.getByRole("textbox", { name: "Exact variant" }).fill(variant);
    await dialog.getByRole("button", { name: "Watch", exact: true }).click();
    await expect(dialog).toBeHidden();
    const row = page.getByRole("listitem").filter({ hasText: subject });
    await expect(row).toContainText("The watched variant is out of stock.");
    await expect(row).toContainText(`Variant ${variant}`);
    expect(reads).toHaveLength(1);
    const [watch] = await call<Watched[]>("watches.list");
    expect(watch).toMatchObject({ kind: "restock", state: "watching", url, query: variant });
    const notices = async (language: "en" | "hi" = "en") =>
      (await call<NoticesNow>("notices.list", { language })).list.filter(
        (n) => n.path === "/settings/watching",
      );

    // Make the completed fixture read due without waiting a real hour. The UI still invokes
    // the real operation and the guarded reader still makes the request to the fixture.
    async function look(state: string | null, note: string) {
      stock = state;
      const db = new DatabaseSync(join(fresh.home, "chausar.sqlite"));
      try {
        db.exec("PRAGMA busy_timeout = 4000");
        db.prepare(
          "UPDATE watches SET last_checked_at=last_checked_at-3600000 WHERE id=? AND workspace_id=?",
        ).run(watch!.id, ws);
      } finally {
        db.close();
      }
      await row.getByRole("button", { name: "Look now" }).click();
      await expect(row).toContainText(note);
    }

    await look(null, "Could not verify stock for this variant.");
    expect(await notices()).toEqual([]);
    await look("InStock", "The watched variant is in stock.");
    const english = await notices();
    expect(english).toMatchObject([{ title, body: `${subject} · ${variant}` }]);
    expect(await notices("hi")).toMatchObject([{ title: hindiTitle, things: english[0]?.things }]);
    await expect
      .poll(() => shown.filter((n) => n.title === title))
      .toEqual([{ title, body: `${subject} · ${variant}` }]);
    await page.getByRole("link", { name: "Home", exact: true }).click();
    await expect(page.getByText(title, { exact: true })).toBeVisible();
    await page.evaluate(() => (window as unknown as { openStockNotice: () => void }).openStockNotice());
    await expect(page).toHaveURL(fresh.url + "/settings/watching");

    await fresh.kill();
    await fresh.restart();
    await page.evaluate(() => {
      const key = "chausar.prefs";
      localStorage.setItem(
        key,
        JSON.stringify({ ...JSON.parse(localStorage.getItem(key) ?? "{}"), language: "hi" }),
      );
    });
    await fresh.open(page, "/settings/watching", ws);
    await expect(row).toContainText("चुना गया विकल्प स्टॉक में है।");
    expect(await notices()).toEqual(english);
    expect(shown.filter((n) => n.title === title || n.title === hindiTitle)).toHaveLength(1);
    expect(reads).toEqual(
      Array.from({ length: 3 }, () => ({
        method: "GET",
        path: "/boots?variant=red",
        authenticated: false,
      })),
    );
    await row.getByRole("button", { name: "और", exact: true }).click();
    await page.getByRole("menuitem", { name: "देखना बंद करें", exact: true }).click();
    await expect(row).toHaveCount(0);
    expect(await call("watches.list")).toEqual([]);
    expect(await notices()).toEqual([]);
    expect(await call("receipts.list")).toEqual([]);
  } finally {
    shop.close();
    shop.closeAllConnections();
  }
});
