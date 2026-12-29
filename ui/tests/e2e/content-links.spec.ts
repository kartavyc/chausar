import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const site = "https://northstar.test";
const coaching = site + "/book/interview-coaching";
const workshop = site + "/interview-workshop";
const guide = site + "/guides/interview-preparation";
const checklist = site + "/guides/interview-checklist";
const linked = site + "/guides/mock-interview";
const pages = [
  "\uFEFFTop pages,Clicks,Impressions,CTR,Position",
  `"${guide}",318,5240,6.07%,4.2`,
  `${linked},209,4130,5.06%,6.5`,
  `${checklist},147,2860,5.14%,7.1`,
  `${workshop},92,1590,5.79%,3.6`,
].join("\r\n");

async function pick(page: Page, label: string, name: string, body: string) {
  await page.getByLabel(label, { exact: true }).setInputFiles({
    name,
    mimeType: name.endsWith(".xml") ? "application/xml" : "text/csv",
    buffer: Buffer.from(body),
  });
}
function review(page: Page) {
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const dest = page.getByRole("combobox", { name: "Destination page" });
  const row = (url: string) => page.getByRole("article").filter({ hasText: url });
  return {
    button,
    dest,
    row,
    include: (url: string) => row(url).getByRole("checkbox", { name: "Include in plan" }),
    anchor: (url: string) => row(url).getByLabel("Link text"),
    reason: (url: string) => row(url).getByLabel("Reader’s next step"),
    download: button("Download plan"),
  };
}

test("SEO review keeps each destination separate and skips existing body links", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Northstar Careers");
  const { button, dest, row, include, anchor, reason, download } = review(page);
  // Refuse remote requests even if a future import starts resolving links.
  const leaks: string[] = [];
  await page.route(/^https?:\/\//, (route) => {
    const request = route.request();
    if (
      new URL(request.url()).origin !== new URL(app.url).origin ||
      request.url().includes("northstar.test") ||
      request.postData()?.includes("northstar.test")
    ) {
      leaks.push("HTTP");
      return route.abort();
    }
    return route.continue();
  });
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (String(payload).includes("northstar.test")) leaks.push("socket");
    }),
  );
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/content", ws);
  await page.getByRole("button", { name: "More tools" }).click();
  await button("SEO link review").click();
  await expect(page).toHaveURL(/\/content\/links(?:[?#]|$)/);
  await pick(page, "Search Console pages", "Pages.csv", pages);
  await pick(
    page,
    "Sitemap or URL list",
    "sitemap.xml",
    `<?xml version="1.0"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
      <url><loc>${guide}</loc></url>
      <url><loc>${coaching}</loc></url>
    </urlset>`,
  );
  await pick(
    page,
    "Existing links",
    "all_inlinks.csv",
    [
      "Type,Source,Destination,Anchor Text,Link Position",
      `Hyperlink,${linked},${coaching},"Book a session, today",Content`,
      `Hyperlink,${linked},${coaching},Coaching,Footer`,
      `Hyperlink,${guide},${coaching},Coaching,Navigation`,
    ].join("\r\n"),
  );
  await button("Review pages").click();
  await dest.selectOption(coaching);
  await expect(row(guide)).toHaveCount(1);
  await expect(row(guide)).toContainText("Navigation link only");
  await expect(row(linked)).toHaveCount(0);
  await expect(row(coaching)).toHaveCount(0);
  await expect(include(guide)).not.toBeChecked();
  await expect(download).toBeDisabled();
  await include(guide).check();
  await anchor(guide).fill("");
  await expect(download).toBeDisabled();
  await page.getByRole("searchbox", { name: "Find a source page" }).fill("checklist");
  await expect(row(guide)).toHaveCount(0);
  await button("Show missing text").click();
  await expect(anchor(guide)).toBeFocused();
  await page.getByRole("checkbox", { name: "Selected only" }).uncheck();
  const text = "Book an interview coaching session";
  const why = "After the practice exercise, offer a personal mock interview with feedback.";
  await anchor(guide).fill(text);
  await reason(guide).fill(why);
  await expect(download).toBeEnabled();
  await dest.selectOption(workshop);
  await expect(row(linked)).toBeVisible();
  await expect(include(guide)).not.toBeChecked();
  await expect(download).toBeDisabled();
  await dest.selectOption(coaching);
  await expect(include(guide)).toBeChecked();
  await expect(anchor(guide)).toHaveValue(text);
  await expect(reason(guide)).toHaveValue(why);
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.screenshot({ path: info.outputPath("link-review-1440.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await include(guide).scrollIntoViewIfNeeded();
  await expect(include(guide)).toBeInViewport();
  expect(await row(guide).evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.screenshot({ path: info.outputPath("link-review-390.png") });
  await button("Change files").click();
  await pick(
    page,
    "Sitemap or URL list",
    "sitemap-index.xml",
    `<sitemapindex><sitemap><loc>${site}/part-1.xml</loc></sitemap></sitemapindex>`,
  );
  await button("Review pages").click();
  await expect(page.getByText(/A sitemap index lists other files/)).toBeVisible();
  await button("Return to review").click();
  await expect(dest).toHaveValue(coaching);
  await expect(anchor(guide)).toHaveValue(text);
  await expect(include(guide)).toBeChecked();
  expect(leaks).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});

test("a local link plan exports only checked edits and never guesses traffic", async ({ app, page }) => {
  const ws = await app.workspace("Northstar Editorial");
  const { button, dest, row, include, anchor, reason, download } = review(page);
  await app.open(page, "/content/links", ws);
  await pick(page, "Search Console pages", "Pages.csv", pages);
  await button("Review pages").click();
  await dest.selectOption(workshop);
  await expect(page.getByText("Existing links not checked", { exact: false }).first()).toBeVisible();
  await include(guide).check();
  await include(checklist).check();
  await include(checklist).uncheck();
  await anchor(guide).fill('Interview practice, "पहला कदम"');
  await reason(guide).fill("=2+3");
  const exportPlan = async () => {
    const waiting = page.waitForEvent("download");
    await download.click();
    const result = await waiting;
    expect(result.suggestedFilename()).toMatch(/\.csv$/i);
    return (await readFile(await result.path(), "utf8")).trim().split(/\r?\n/);
  };
  const lines = await exportPlan();
  expect(lines).toHaveLength(2);
  expect(lines[0]).toMatch(/Source.*Destination.*Link text.*Clicks.*Impressions.*Evidence/i);
  expect(lines[1]).toContain(`"${guide}","${workshop}","Interview practice, ""पहला कदम""","'=2+3"`);
  expect(lines[1]).toMatch(/,"?318"?,"?5240"?,/);
  expect(lines[1]).not.toContain(checklist);
  expect(lines[1]).not.toContain(linked);

  // Same URLs, fresh review. No old plan, click counts or edited words may carry over.
  await button("Change files").click();
  await pick(page, "Sitemap or URL list", "urls.csv", [guide, workshop].join("\n"));
  await button("Review pages").click();
  await dest.selectOption(workshop);
  await expect(row(guide)).toBeVisible();
  await expect(include(guide)).not.toBeChecked();
  await expect(reason(guide)).not.toHaveValue("=2+3");
  await expect(download).toBeDisabled();
  await include(guide).check();
  await anchor(guide).fill("Try the workshop");
  await reason(guide).fill("Choose a practice date");
  const fresh = await exportPlan();
  expect(fresh).toHaveLength(2);
  expect(fresh[1]).toContain('"Choose a practice date","","","","",');
});
