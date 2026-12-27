import { createServer } from "node:http";
import { expect, test } from "./fixtures";
import { listenLocal } from "./loopback";

test("review a single site, cancel, then clear it in the selected profile", async ({ page, app }) => {
  test.setTimeout(90_000);
  const visits: boolean[] = [];
  const site = createServer((req, res) => {
    if (req.url === "/sample?private") {
      visits.push(!!req.headers.cookie);
      if (visits.length === 1) res.setHeader("Set-Cookie", "sample=yes; Path=/; HttpOnly");
    }
    res.setHeader("Content-Type", "text/html");
    res.end("<title>Sample site</title><h1>Local fixture</h1>");
  });
  const origin = "http://127.0.0.1:" + (await listenLocal(site, 0));
  const ws = await app.workspace("Sample workspace");
  try {
    const { id: profile } = (await app.call("browser.profile_create", { name: "Studio" }, ws)) as {
      id: string;
    };
    const { id: tab } = (await app.call(
      "browser.open",
      { profile, url: origin + "/sample?private" },
      ws,
    )) as { id: string };
    const resets: string[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        if (typeof payload === "string" && payload.includes("browser.site_reset")) {
          const request = JSON.parse(payload);
          if (request.op === "browser.site_reset") resets.push(request.input.review.target.tab);
        }
      }),
    );
    await app.open(page, "/browser?tab=" + tab, ws);
    const start = page.getByRole("button", { name: "Clear site data", exact: true });
    const dialog = page.getByRole("dialog", { name: "Clear site data?" });
    await start.click();
    await expect(dialog).toContainText(origin);
    await expect(dialog).toContainText("Studio");
    await expect(dialog).toContainText(profile);
    await expect(dialog).toContainText("all ports");
    await expect(dialog).not.toContainText("private");
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toHaveCount(0);
    expect(resets).toEqual([]);
    expect(visits).toEqual([false]);
    // The cookie is still present on an ordinary reload.
    await app.call("browser.reload", { tab }, ws);
    expect(visits).toEqual([false, true]);
    await page.setViewportSize({ width: 390, height: 844 });
    await start.click();
    await expect(dialog).toBeVisible();
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await dialog.getByRole("button", { name: "Clear site data" }).click();
    await expect.poll(() => visits).toEqual([false, true, false]);
    expect(resets).toEqual([tab]);
  } finally {
    await app.call("browser.stop", {}, ws);
    site.close();
  }
});
