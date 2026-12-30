import { chromium } from "playwright";
import assert from "node:assert/strict";
import { join, resolve } from "node:path";
const dir = resolve("../target/demo");
const browser = await chromium.launch();
try {
  for (const width of [360, 1280]) {
    const page = await browser.newPage({
      viewport: { width, height: 800 },
      colorScheme: width === 360 ? "dark" : "light",
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("console", (e) => {
      if (e.type() === "error") errors.push(e.text());
    });
    await page.route("**/*", (route) => {
      const url = new URL(route.request().url());
      if (
        url.origin !== "https://demo.invalid" ||
        !(url.pathname === "/" || url.pathname.startsWith("/assets/"))
      ) {
        errors.push(url.href);
        return route.abort();
      }
      return route.fulfill({ path: join(dir, url.pathname === "/" ? "index.html" : url.pathname) });
    });
    await page.goto("https://demo.invalid/");
    const press = (name) => page.getByRole("button", { name, exact: true }).click({ timeout: 4000 });
    await press("Keep Oriole instead");
    await press("Review drafts");
    assert.match(await page.locator("li").nth(1).innerText(), /09:30 works/);
    await press("हिन्दी");
    await press("फिर से आज़माएँ");
    await press("शाम");
    assert.match(await page.getByRole("status").innerText(), /^0 /);
    assert.equal(await page.evaluate(() => document.querySelector("main").scrollWidth <= innerWidth), true);
    assert.deepEqual(errors, []);
    await page.close();
  }
} finally {
  await browser.close();
}
