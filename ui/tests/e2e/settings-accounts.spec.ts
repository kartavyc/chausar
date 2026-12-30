import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Choices, Provider } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test.use({ trace: "off" });

// Model two imported labels, which need not be distinct even though the
// add form normally requires a unique one. Both servers are the local fixture.
for (const hi of [false, true]) {
  test(
    "review a same-name account and return to chat in " + (hi ? "Hindi" : "English"),
    async ({ page, fresh }, info) => {
      test.setTimeout(60_000);
      const shop = await fresh.workspace("Paper shop");
      const second = await fresh.workspace("Ink shop");
      const add = (name: string) =>
        fresh.call(
          "providers.add",
          {
            name,
            base_url: fresh.ai.url,
            key: KEYS.good,
            manual_model: "small-test-1",
            protocol: "responses",
          },
          shop,
        ) as Promise<Provider>;
      const first = await add("North");
      const other = await add("South");
      await fresh.call("providers.set_default", { id: first.id, model: first.manual_model }, shop);
      const db = new DatabaseSync(join(fresh.home, "chausar.sqlite"));
      try {
        db.exec("PRAGMA busy_timeout=5000");
        db.prepare("UPDATE providers SET name='Studio',account='Ira' WHERE id IN (?,?)").run(
          first.id,
          other.id,
        );
      } finally {
        db.close();
      }
      const saved = async () => ((await fresh.call("providers.choices", {}, shop)) as Choices).default;
      const access = async (where: string) =>
        ((await fresh.call("providers.list", {}, where)) as Provider[]).find((p) => p.id === other.id)!;
      const before = fresh.ai.seen.length;
      const label = (p: Provider) => "Studio · " + p.id.slice(-6);
      const location = new URL(fresh.url);
      await page.route(/.*/, (r) =>
        new URL(r.request().url()).origin === location.origin ? r.continue() : r.abort(),
      );
      await page.routeWebSocket(
        (url) => url.protocol !== "ws:" || url.host !== location.host,
        (s) => s.close(),
      );
      const writes: string[] = [];
      let release: (() => void) | undefined;
      let hold = !hi;
      await page.routeWebSocket(fresh.url.replace("http:", "ws:") + "/rpc", (socket) => {
        const server = socket.connectToServer();
        socket.onMessage((raw) => {
          const frame = JSON.parse(String(raw));
          if (frame.op === "providers.set_default") {
            writes.push(frame.input.reviewed);
            if (hold) {
              hold = false;
              release = () => server.send(raw);
              return;
            }
          }
          server.send(raw);
        });
      });
      await page.setViewportSize({ width: hi ? 360 : 1280, height: 820 });
      await page.addInitScript(
        ({ hi, shop }) =>
          localStorage.setItem(
            "chausar.prefs",
            JSON.stringify({ language: hi ? "hi" : "en", lookedAround: [shop] }),
          ),
        { hi, shop },
      );
      await fresh.open(page, "/settings/ai", shop);
      const usual = page.locator("#setting-default-ai");
      const chosen = usual.getByRole("combobox", { name: "AI", exact: true });
      const start = usual.getByRole("link", { name: hi ? "चैट शुरू करें" : "Start a chat" });
      await expect(chosen).toHaveText(label(first));
      await expect(usual).toContainText("Paper shop");
      await expect(start).toBeVisible();
      await page.screenshot({ path: info.outputPath("overview.png") });
      const jump = page.getByRole("button", { name: hi ? "कनेक्शन खोजें" : "Find a connection", exact: true });
      await jump.press("Enter");
      await page
        .getByRole("menuitem")
        .filter({ hasText: label(other) })
        .press("Enter");
      const row = page.locator('[id="connection-' + other.id + '"]');
      await expect(row).toBeFocused();
      await expect(row).toContainText(label(other));
      await expect(row.getByRole("switch")).toBeChecked();
      await expect(row.getByRole("link")).toContainText(other.id.slice(-6));
      const details = row.locator("summary");
      await details.press("Enter");
      await expect(row.getByRole("combobox")).toHaveAccessibleName(new RegExp(other.id.slice(-6)));
      await expect(row.getByRole("combobox")).toHaveAccessibleDescription(/Paper shop/);
      await expect(row.getByRole("meter")).toHaveCount(0);
      await page.screenshot({ path: info.outputPath("details.png") });
      await details.press("Enter");
      const dialog = page.getByRole("dialog");
      const save = dialog.getByRole("button", { name: hi ? "डिफ़ॉल्ट बनाएँ" : "Set as default", exact: true });
      const open = async () => {
        // After a stale review the selector stays disabled until the refreshed account list arrives.
        await expect(chosen).toBeEnabled();
        await chosen.press("Enter");
        const option = page.getByRole("option", { name: label(other), exact: true });
        await expect(page.getByRole("option", { name: label(first), exact: true })).toBeFocused();
        await page.keyboard.press("End");
        await expect(option).toBeFocused();
        await page.keyboard.press("Enter");
        await expect(dialog).toContainText(other.id.slice(-6));
        await expect(dialog).toContainText("Paper shop");
        await expect(dialog).toContainText("Ira");
        await expect(save).toBeEnabled();
      };
      await open();
      await page.keyboard.press("Escape");
      expect((await saved())?.provider_id).toBe(first.id);
      expect(writes).toEqual([]);
      if (!hi) {
        // Delay the write itself, not a result. Regrant before the old request
        // arrives so merely testing today's access cannot make it pass.
        await open();
        await save.press("Enter");
        await expect.poll(() => !!release).toBe(true);
        for (const allowed of [false, true])
          await fresh.call("providers.allow_work", { id: other.id, allowed }, shop);
        release!();
        await expect(dialog.getByRole("alert")).toContainText("Choose again");
        await expect(save).toHaveCount(0);
        await page.keyboard.press("Escape");
        await expect(dialog).toHaveCount(0);
        expect((await saved())?.provider_id).toBe(first.id);
      }
      const reviewed = (await access(shop)).backup_revision;
      await open();
      await page.screenshot({ path: info.outputPath("review.png") });
      await save.press("Enter");
      await expect(dialog).toHaveCount(0);
      expect(writes.at(-1)).toBe(reviewed);
      await expect(chosen).toHaveText(label(other));
      expect((await saved())?.provider_id).toBe(other.id);
      expect((await access(second)).works_here).toBe(false);
      expect(fresh.ai.seen).toHaveLength(before);
      await expect(row).toBeVisible();
      expect(await row.evaluate((el) => el.scrollWidth <= el.clientWidth + 8)).toBe(true);
      await row.getByRole("link").press("Enter");
      const plans = page.getByRole("region", { name: hi ? "प्लान की सीमाएँ" : "Plan limits" });
      await expect(plans).toContainText(other.id.slice(-6));
      await expect(plans.getByRole("meter")).toHaveCount(0);
      await page.getByRole("link", { name: new RegExp(other.id.slice(-6)) }).press("Enter");
      await expect(row).toBeFocused();
      await expect(chosen).toHaveText(label(other));
      await start.press("Enter");
      await expect(page).toHaveURL(/\/chat\/new/);
      expect(fresh.ai.seen).toHaveLength(before);
    },
  );
}
