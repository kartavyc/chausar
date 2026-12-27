/**
 * Pictures of the Files and Browser screens added for what the engine could already do, at 1440 and
 * 390, light and dark, English and Hindi, with axe. Invented shop, real engine, nothing leaves.
 *   PICS=../docs/verification/files npx playwright test -c tests/look/playwright.config.ts files-browser
 */
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "../e2e/fixtures";

const out = process.env.PICS ?? new URL("../../test-results/files-browser", import.meta.url).pathname;
const sizes = [
  [1440, 900],
  [390, 844],
] as const;

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`${language} ${colorScheme}`, async ({ page, app }) => {
      const tab = `tab_${language}_${colorScheme}`;
      const ws = await app.workspace("Mehta Tea Traders");
      await app.call("files.write", { path: "Quotes/tea.txt", text: "Assam 20\nDarjeeling 40\n" }, ws);
      await app.call("files.write", { path: "Quotes/old.txt", text: "Old price list" }, ws);
      await app.call("files.snapshot", { path: "Quotes", label: "Before the Diwali sale" }, ws);
      await app.call("files.write", { path: "Quotes/tea.txt", text: "Assam 35\nDarjeeling 40\n" }, ws);
      await app.call("files.remove", { path: "Quotes/old.txt" }, ws);
      await app.call("files.write", { path: "Site/index.html", text: "<h1>Shop</h1>\n" }, ws);
      const dir = join(app.home, "files", ws, "Site");
      const git = (...a: string[]) =>
        execFileSync("git", ["-c", "user.name=Meera", "-c", "user.email=meera@example.in", ...a], {
          cwd: dir,
        });
      git("init", "-q");
      git("add", "-A");
      git("commit", "-q", "-m", "First page");
      writeFileSync(join(dir, "index.html"), "<h1>Shop</h1>\n<p>Open Monday</p>\n");
      const f = (await app.call(
        "files.write",
        { path: "Downloads/invoice-114.txt", text: "Invoice 114" },
        ws,
      )) as { id: string };
      const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
      db.exec("PRAGMA busy_timeout = 4000");
      db.prepare(
        `INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at) VALUES('${tab}',?,'bprof_x','https://shop.example/cart','Your cart','closed',1,2)`,
      ).run(ws);
      db.prepare(
        `INSERT INTO browser_history(tab_id,workspace_id,url,title,at) VALUES('${tab}',?,'https://shop.example/cart','Your cart',1700000000000)`,
      ).run(ws);
      db.prepare(
        `INSERT INTO browser_downloads(id,tab_id,workspace_id,url,name,file_id,path,state,created_at,updated_at) VALUES('dl_${tab}','${tab}',?,'https://shop.example/i.pdf','invoice-114.txt',?,'Downloads/invoice-114.txt','saved',1700000000000,1700000000000)`,
      ).run(ws, f.id);
      const step = (op: string, input: object, at: number) =>
        db
          .prepare(
            `INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES('${tab}',?,?,'https://shop.example/cart','agent:agt_1',?)`,
          )
          .run(ws, JSON.stringify({ op, input }), at);
      step("browser.open", { url: "https://shop.example/cart" }, 1700000001000);
      step("browser.type", { target: { role: "textbox", name: "Coupon" }, text: "DIWALI" }, 1700000002000);
      step("browser.click", { target: { role: "button", name: "Apply" } }, 1700000003000);
      db.close();
      await app.call("browser.profile_create", { name: "Accounts bank" }, ws);
      const snaps = (await app.call("files.snapshots", {}, ws)) as { id: string }[];

      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await app.open(page, "/", ws);
      await page.evaluate((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      await page.reload();
      await expect(page.locator("main").first()).toBeVisible();
      const screens: [string, string][] = [
        ["earlier", `/files?path=Quotes&view=history&state=${snaps[0]!.id}`],
        ["changes", "/files?path=Site&view=changes&change=file%3Aindex.html"],
        ["browser-history", "/browser?view=history"],
        ["browser-downloads", "/browser?view=downloads"],
        ["browser-recordings", `/browser?view=recordings&recording=${tab}`],
        ["browser-profiles", "/browser?view=profiles"],
      ];
      mkdirSync(out, { recursive: true });
      for (const [name, path] of screens) {
        await page.evaluate((to) => {
          history.pushState(null, "", to);
          dispatchEvent(new PopStateEvent("popstate"));
        }, path);
        for (const [width, height] of sizes) {
          await page.setViewportSize({ width, height });
          await page.waitForTimeout(1500);
          const id = `${name}-${width}-${colorScheme}-${language}`;
          await page.screenshot({ path: join(out, `${id}.png`) });
          expect.soft(await page.evaluate(() => document.body.scrollWidth), id).toBeLessThanOrEqual(width);
          const { violations } = await new AxeBuilder({ page })
            .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
            .analyze();
          for (const v of violations)
            console.log(`${id}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
        }
      }
    });
