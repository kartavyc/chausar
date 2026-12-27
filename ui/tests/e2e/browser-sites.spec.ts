/**
 * What agents may do on a site is the owner's to say: on the tab, and in the profile. Real engine,
 * real browser, a page of this test's own. Nothing reaches a website.
 */
import { mkdirSync } from "node:fs";
import { type Server, createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const shots = process.env.PICS;
async function look(page: Page, name: string) {
  // Nothing is measured half faded in. The sign that something is under way never ends.
  await page.evaluate(() =>
    Promise.all(
      document
        .getAnimations()
        .filter((a) => a.effect?.getTiming().iterations !== Number.POSITIVE_INFINITY)
        .map((a) => a.finished.catch(() => {})),
    ),
  );
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  expect(
    violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`),
    name,
  ).toEqual([]);
  if (shots) {
    mkdirSync(shots, { recursive: true });
    await page.screenshot({ path: join(shots, `${name}.png`) });
  }
}

let site: Server;
let url = "";
test.beforeAll(async () => {
  site = createServer((_, res) => {
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(
      "<!doctype html><title>Job portal</title><body style='font:16px sans-serif;padding:24px'><h1>Welcome back, Ravi</h1><p>Three new openings for an accountant in Pune.</p>",
    );
  });
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
  url = `http://127.0.0.1:${(site.address() as AddressInfo).port}/`;
});
test.afterAll(() => site.close());

type Tab = { id: string; profile_id: string; standing: string };

test("the owner says on the tab and in the profile what agents may do on a site", async ({ page, app }) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Mehta Tea Traders 9");
  const { id } = (await app.call("browser.open", { url }, ws)) as Tab;
  const now = async () => (await app.call("browser.tab", { tab: id }, ws)) as Tab;
  await app.open(page, `/browser?tab=${id}`, ws);
  const view = page.getByRole("img", { name: /^Live view of/ });
  await expect(view).toBeVisible({ timeout: 20_000 });
  // Nobody was on it yet: there is nothing to say.
  await expect(page.getByText("agents only look")).toHaveCount(0);

  // The owner uses the page, so an account of theirs may be open there.
  await page.getByRole("button", { name: "Take over" }).click();
  await expect(page.getByRole("button", { name: "Hand back" })).toBeVisible();
  await view.click({ position: { x: 200, y: 200 } });
  await expect(page.getByText(/You may be signed in to 127\.0\.0\.1/)).toBeVisible();
  expect((await now()).standing).toBe("money");
  await look(page, "browser-site-look-1440");

  await page.getByRole("button", { name: "Let them work here" }).click();
  await expect(page.getByText(/Agents can send things here without asking/)).toBeVisible();
  expect((await now()).standing).toBe("work");
  await look(page, "browser-site-work-1440");
  await page.setViewportSize({ width: 390, height: 844 });
  await look(page, "browser-site-work-390");
  await page.setViewportSize({ width: 1440, height: 900 });

  // The same in the profile, where it can be taken back.
  await app.open(page, "/browser?view=profiles", ws);
  await page
    .getByRole("region", { name: "Browser profiles" })
    .getByRole("button", { name: "Shared", exact: true })
    .click();
  const choice = page.getByRole("combobox", { name: "What agents may do on 127.0.0.1" });
  await expect(choice).toContainText("Work");
  await expect(page.getByRole("dialog").getByText("127.0.0.1", { exact: true })).toBeVisible();
  await look(page, "browser-sites-profile-1440");
  // A click triggers precautions. It does not prove an account is signed in.
  await expect(
    page.getByRole("dialog").getByText(/^Chausar treats every site as if you might be signed in/),
  ).toBeVisible();
  await page.getByRole("button", { name: "Make it empty again" }).click();
  await expect(page.getByText(/Every sign-in goes, at|No site keeps a sign-in in it/)).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  await choice.click();
  await page.getByRole("option", { name: "Only look" }).click();
  await expect(choice).toContainText("Only look");
  expect((await now()).standing).toBe("money");
});
