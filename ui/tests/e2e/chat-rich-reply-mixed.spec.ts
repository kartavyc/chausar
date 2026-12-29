import type { Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

const fence = (language: string, source: string) => "```" + language + "\n" + source + "\n```";
const code = 'const due = 12000 - 7500; // Meera\nconst note = "<img src=https://studio.invalid/track>";';
const destination = "https://studio.invalid/workshops/saturday?ref=private#details";

for (const hi of [false, true]) {
  test(
    "an owner checks a mixed reply by keyboard without fetching a preview " +
      (hi ? "in Hindi at 360px" : "in English at 1280px"),
    async ({ app, context, page }) => {
      await page.setViewportSize({ width: hi ? 360 : 1280, height: 820 });
      const outside: string[] = [];
      await context.route("**/*", async (route) => {
        const url = route.request().url();
        if (new URL(url).origin === app.url) return route.continue();
        outside.push(url);
        await route.abort();
      });
      await page.addInitScript((hi) => {
        localStorage.setItem(
          "chausar.prefs",
          JSON.stringify({ language: hi ? "hi" : "en", theme: hi ? "dark" : "light" }),
        );
        Object.defineProperty(navigator, "clipboard", {
          value: { writeText: async (text: string) => Reflect.set(window, "copiedListing", text) },
        });
      }, hi);
      const ws = await app.workspace("Studio classes");
      const chat = (await app.call(
        "conversations.create",
        { title: "Saturday workshop" },
        ws,
      )) as Conversation;
      const request = hi ? "शनिवार की बुकिंग और बकाया दिखाएँ।" : "Check Saturday bookings and balances.";
      const pageTitle = hi ? "समय और जगह" : "Time & venue";
      const chartTitle = hi ? "बुकिंग" : "Bookings";
      const headline = hi ? "शनिवार की कार्यशाला" : "Saturday workshop";
      const text = [
        hi ? "मीरा के ₹4,500 बाकी हैं।" : "Meera has ₹4,500 left to pay.",
        "Customer | Invoice | Billed | Received | Due | Seats | Receipt\n---|---|---:|---:|---:|---:|---\nMeera | STUDIO-2026-0091 | ₹12,000 | ₹7,500 | ₹4,500 | 12 | STUDIO-RECEIPT-2026-0091",
        "Share: $\\frac{7500}{12000} \\times 100\\%$",
        fence(
          "math",
          "\\text{Total amount billed} - \\text{Amount matched to receipts} = 12000 - 7500 = 4500",
        ),
        fence("js", code),
        fence("chart", "type: bar\ntitle: " + chartTitle + "\nDay,Seats\nFri,8\nSat,12"),
        fence(
          "html",
          "<title>" +
            pageTitle.replace("&", "&amp;") +
            '</title><p>Studio 2 · 10:00</p><script>window.ranReply=true</script><img src="https://studio.invalid/pixel"><iframe src="https://studio.invalid/frame"></iframe>',
        ),
        fence("poster", JSON.stringify([{ headline, subline: "Studio 2" }])),
        "[Studio guide](" + destination + ")",
        "[Blocked](http://127.0.0.1/private)",
        "![Room](https://studio.invalid/room.png)",
        fence("math", "\\includegraphics{https://studio.invalid/picture}"),
      ].join("\n\n");
      app.ai.turns.push({ when: request, steps: [() => ({ text })] });
      await app.call("messages.send", { conversation_id: chat.id, text: request }, ws);
      await app.open(page, "/chat/" + chat.id, ws);
      const reply = page.locator(".chat-prose").filter({ hasText: "STUDIO-2026-0091" });
      const table = reply.getByRole("region", { name: hi ? "तालिका" : "Table", exact: true });
      await expect(table.getByRole("cell", { name: "₹4,500" })).toBeVisible();
      await expect(table.getByRole("cell", { name: "₹4,500" })).toHaveCSS("text-align", "right");
      if (hi) {
        await table.press("ArrowRight");
        await expect.poll(() => table.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
      }
      await expect(reply.locator("math mfrac")).toHaveCount(1);
      const formula = reply.locator('math[display="block"]').locator("..");
      await expect(formula).toBeVisible();
      if (hi) {
        expect(await formula.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeGreaterThan(0);
        await formula.press("ArrowRight");
        await expect.poll(() => formula.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
      }
      const listing = reply.locator("pre").filter({ hasText: "const due" });
      expect(await listing.textContent()).toBe(code);
      expect(
        await listing.evaluate(
          (el) => new Set(Array.from(el.querySelectorAll("span"), (s) => getComputedStyle(s).color)).size,
        ),
      ).toBeGreaterThanOrEqual(3);
      await listing.press("Tab");
      await page.keyboard.press("Enter");
      await expect.poll(() => page.evaluate(() => Reflect.get(window, "copiedListing"))).toBe(code);
      await expect(reply.getByRole("heading", { name: chartTitle, exact: true })).toBeVisible();
      await expect(reply.locator("figure svg")).toBeVisible();
      await reply.getByRole("radio", { name: hi ? "आँकड़े" : "Data", exact: true }).press("Space");
      await expect(reply.getByRole("cell", { name: "Sat", exact: true })).toBeVisible();
      const heading = reply.getByRole("heading", { name: pageTitle, exact: true });
      await heading
        .locator("..")
        .getByRole("button", { name: hi ? "जवाब बड़ा करके देखें" : "Expand interactive reply" })
        .press("Enter");
      const dialog = page.getByRole("dialog", { name: pageTitle });
      await expect(dialog.getByText("Studio 2 · 10:00")).toBeVisible();
      await expect(dialog.locator("script,img,iframe,[src],[onerror]")).toHaveCount(0);
      await page.keyboard.press("Escape");
      await expect(dialog).toBeHidden();
      await expect(reply.getByRole("heading", { name: headline, exact: true })).toBeVisible();
      await expect(reply.getByRole("button", { name: hi ? "डिज़ाइन 1 चुनें" : "Choose design 1" })).toBeVisible();
      const guide = reply.getByRole("button", { name: "Studio guide (https://studio.invalid)", exact: true });
      await expect(guide).toContainText("/workshops/saturday");
      await expect(guide).not.toContainText("private");
      await expect(guide).toHaveAccessibleDescription("/workshops/saturday");
      await guide.press("Enter");
      const review = page.getByRole("dialog", { name: hi ? "चैट का लिंक खोलें?" : "Open link from chat?" });
      await expect(review).toContainText(destination);
      await page.keyboard.press("Escape");
      await expect(guide).toBeFocused();
      await expect(reply).toContainText(hi ? "लिंक रोक दिया गया" : "Link blocked");
      await expect(reply.locator("pre").filter({ hasText: "includegraphics" })).toBeVisible();
      expect(await reply.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
      expect(await page.evaluate(() => Reflect.get(window, "ranReply"))).toBeUndefined();
      expect(outside).toEqual([]);
    },
  );
}
