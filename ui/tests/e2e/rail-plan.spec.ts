import { expect, test } from "@playwright/test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Provider, Workspace } from "../../src/contracts";
import { codexStandIn } from "./codex-program";
import { startEngine } from "./engine";
import { testPort } from "./loopback";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
test.use({ trace: "off" });

for (const language of ["en", "hi"]) {
  test(
    "desktop plan checks follow the selected login with Tools closed in " + language,
    async ({ page }, info) => {
      test.setTimeout(60_000);
      const hi = language === "hi";
      const home = mkdtempSync(join(tmpdir(), "rail-plan-"));
      const bin = join(home, "bin");
      mkdirSync(bin);
      writeFileSync(join(bin, "codex"), codexStandIn(home), { mode: 0o755 });
      const app = await startEngine(testPort(85 + info.workerIndex), {
        ui,
        env: {
          HOME: home,
          PATH: bin + ":/usr/bin:/bin",
          SHELL: "/bin/sh",
          CHAUSAR_KEY: "file",
        },
      }).catch((e) => {
        rmSync(home, { recursive: true, force: true });
        throw e;
      });
      try {
        const ws = (
          (await app.call("workspaces.create", { name: "Ink Studio", kind: "business" })) as Workspace
        ).id;
        const file = (id: string, suffix: string) => join(home, id + "." + suffix);
        const read = (id: string, suffix = "limit-reads") => readFileSync(file(id, suffix), "utf8").length;
        const reset = Math.floor(Date.now() / 1000) + 7200;
        function report(id: string, used: number) {
          writeFileSync(
            file(id, "json"),
            JSON.stringify({
              email: id === "codex" ? "asha@example.test" : "ira@example.test",
              rateLimits: {
                primary: { usedPercent: used, windowDurationMins: 300, resetsAt: reset },
                secondary: { usedPercent: 88, windowDurationMins: 10080, resetsAt: reset + 86400 },
              },
            }),
          );
        }
        const connect = async (id: string, used: number) => {
          report(id, used);
          writeFileSync(file(id, "signed"), "yes");
          const p = (await app.call("providers.connect", { id }, ws)) as Provider;
          expect(p.state).toBe("ready");
        };
        await connect("codex", 14);
        const other = (await app.call(
          "providers.add",
          { codex_account: true, name: "Studio" },
          ws,
        )) as Provider;
        const id = other.id;
        await connect(id, 57);
        const named = ((await app.call("providers.list", {}, ws)) as Provider[]).find((p) => p.id === id)!;
        await app.call("providers.allow_work", { id, allowed: true, reviewed: named.work_revision }, ws);
        const before = [read("codex"), read(id)];
        const turns = [read("codex", "asked"), read(id, "asked")];
        // Make just this login due on the real engine clock, then hold the
        // desktop offline while it receives its initial loopback snapshot.
        const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
        try {
          db.exec("PRAGMA busy_timeout=5000");
          db.prepare("UPDATE providers SET checked_at=? WHERE id=?").run(Date.now() - 310_000, id);
        } finally {
          db.close();
        }
        report(id, 64);
        const { host, origin } = new URL(app.url);
        await page.route(/.*/, (r) =>
          new URL(r.request().url()).origin === origin ? r.continue() : r.abort(),
        );
        await page.routeWebSocket(
          (u) => u.protocol !== "ws:" || u.host !== host,
          (s) => s.close(),
        );
        await page.addInitScript(
          ({ url, token, language, ws }) => {
            if (location.origin !== url) return;
            Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
            Object.defineProperty(navigator, "onLine", { configurable: true, value: false });
            sessionStorage.setItem("chausar.window-workspace." + location.host, ws);
            localStorage.setItem(
              "chausar.prefs",
              JSON.stringify({ language, lookedAround: [ws], sidebar: language === "hi" ? "rail" : "open" }),
            );
          },
          { url: app.url, token: app.token, language, ws },
        );
        await page.setViewportSize({ width: 1280, height: 800 });
        await page.goto(app.url + "/settings/usage?provider=" + id);
        const nav = page.getByRole("navigation", { name: hi ? "मुख्य" : "Main", exact: true });
        const main = page.getByRole("main");
        await expect(main).toContainText(hi ? "43% बाकी" : "43% left");
        await expect(nav.getByRole("meter")).toHaveCount(0);
        expect([read("codex"), read(id)]).toEqual(before);
        await page.evaluate(() => {
          Object.defineProperty(navigator, "onLine", { configurable: true, value: true });
          window.dispatchEvent(new Event("online"));
        });
        const short = nav.getByRole("meter", { name: hi ? /5 घंटे/ : /5 hours/ });
        await expect(short).toHaveAttribute("aria-valuenow", "36");
        await expect(nav.getByRole("meter", { name: hi ? /हफ़्ते भर/ : /Weekly/ })).toHaveAttribute(
          "aria-valuenow",
          "12",
        );
        await expect(nav.getByRole("button", { name: hi ? "टूल" : "Tools", exact: true })).toHaveAttribute(
          "aria-expanded",
          "false",
        );
        await expect(nav).toContainText(hi ? "5घं" : "5 hours");
        await expect(nav).toContainText(hi ? "7दि" : "Weekly");
        const card = nav.getByRole("button", { name: /ira@example.test/ });
        await expect(card).toHaveAccessibleName(/36%.*12%/);
        await expect(card).toBeInViewport();
        expect(await nav.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
        await expect(main).toContainText(hi ? "36% बाकी" : "36% left");
        await page.screenshot({ path: info.outputPath("rail.png") });
        await card.press("Enter");
        const dialog = page.getByRole("dialog", { name: hi ? "प्लान की सीमाएँ" : "Plan limits" });
        const row = dialog.getByRole("listitem").filter({ hasText: "ira@example.test" });
        report(id, 100);
        await row.getByRole("button", { name: hi ? "सीमाएँ फिर जाँचें" : "Refresh limits" }).click();
        await expect(row).toContainText(hi ? "0% बाकी" : "0% left");
        await page.keyboard.press("Escape");
        await expect(card).toBeFocused();
        await expect(short).toHaveAttribute("aria-valuenow", "0");
        await main
          .getByRole("button", { name: /ira@example.test/ })
          .first()
          .click();
        await expect(nav.getByRole("button", { name: /asha@example.test/ })).toBeVisible();
        await expect(short).toHaveAttribute("aria-valuenow", "86");
        await main
          .getByRole("button", { name: /ira@example.test/ })
          .first()
          .click();
        await expect(short).toHaveAttribute("aria-valuenow", "0");
        // Reviewing this account must not switch the sidebar to the workspace default.
        await main.getByRole("link", { name: /ira@example.test/ }).click();
        await expect(page).toHaveURL(app.url + "/settings/ai?program=" + id);
        await expect(card).toBeVisible();
        await expect(short).toHaveAttribute("aria-valuenow", "0");
        await page.goBack();
        await expect(page).toHaveURL(app.url + "/settings/usage?provider=" + id);
        await app.call("providers.allow_work", { id, allowed: false }, ws);
        await expect(main.getByRole("alert")).toBeVisible();
        await expect(nav.getByRole("meter")).toHaveCount(0);
        await expect(nav).not.toContainText("ira@example.test");
        expect([read("codex"), read(id)]).toEqual([before[0], before[1]! + 2]);
        expect([read("codex", "asked"), read(id, "asked")]).toEqual(turns);
      } finally {
        app.stop();
        rmSync(home, { recursive: true, force: true });
      }
    },
  );
}
