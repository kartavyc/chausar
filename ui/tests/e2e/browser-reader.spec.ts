import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, test } from "./fixtures";

const server = createServer((req, res) => {
  res.setHeader("content-type", "text/html; charset=utf-8");
  const long = req.url?.startsWith("/long");
  res.end(
    "<!doctype html><title>Local news</title><nav>Secret menu</nav><main><h1>Market notes</h1>" +
      "<p>Three listings opened in Pune this week.</p><h2>अगला कदम</h2><p>Plan a walkthrough.</p>" +
      "<div hidden>Hidden detail</div><textarea>Unsent reply</textarea><aside>Sponsored</aside>" +
      "<p>[Read more](https://example.invalid/) &lt;img src=blocked&gt;</p>" +
      (long ? "<p>" + "क".repeat(65000) + "missing-tail</p>" : "") +
      "</main>",
  );
});
test.beforeAll(async () => {
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
});
test.afterAll(() => server.close());
function url() {
  return "http://127.0.0.1:" + (server.address() as AddressInfo).port;
}

test("read and export a page without copying forms, loading links or sharing it", async ({
  page,
  app,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Field notes");
  const { id: tab } = (await app.call("browser.open", { url: url() + "/news?source=private" }, ws)) as {
    id: string;
  };
  const watches: boolean[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (typeof payload !== "string" || !payload.includes("browser.watch")) return;
      const msg = JSON.parse(payload);
      if (msg.op === "browser.watch" && msg.input.tab === tab && msg.input.after === undefined)
        watches.push(msg.input.on);
    }),
  );
  await app.open(page, "/browser?tab=" + tab, ws);
  const live = page.getByRole("img", { name: /Live view of/ });
  await expect(live).toBeVisible();
  await page.getByRole("button", { name: "Read page", exact: true }).click();
  const reader = page.getByRole("dialog", { name: "Page reader" });
  await expect(reader.getByRole("heading", { name: "Market notes" })).toBeVisible();
  await expect(reader).not.toContainText(/Secret menu|Hidden detail|Unsent reply|Sponsored|source=private/);
  await expect(reader.locator("a, img, iframe")).toHaveCount(0);
  await expect.poll(() => watches).toEqual([true, false]);
  await page.screenshot({ path: info.outputPath("read.png") });
  const find = reader.getByLabel("Find in article");
  await find.fill("अगला");
  await expect(reader.getByText("One matching passage")).toBeVisible();
  await expect(reader.getByText("Market notes")).toHaveCount(0);
  await find.fill("Nothing here");
  await expect(reader.getByText(/No matching text/)).toBeVisible();
  await find.fill("");
  await reader.getByRole("button", { name: "Read again" }).click();
  await expect(reader.getByText("Market notes")).toBeVisible();
  const download = page.waitForEvent("download");
  await reader.getByRole("button", { name: "Download article" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("Chausar-127.0.0.1.md");
  const text = readFileSync(await file.path(), "utf8");
  expect(text).toContain("# Market notes");
  expect(text).toContain("## अगला कदम");
  expect(text).toContain("&lt;img src=blocked&gt;");
  expect(text).toContain("\\[Read more\\]\\(");
  expect(text).not.toMatch(/<img|Secret menu|Hidden detail|Unsent reply|Sponsored|source=private/);
  await page.setViewportSize({ width: 390, height: 790 });
  await expect(reader.getByText("Market notes")).toBeVisible();
  expect(await reader.evaluate((x) => x.scrollWidth <= x.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("reader-narrow.png") });
  await page.keyboard.press("Escape");
  await expect(reader).toHaveCount(0);
  await expect(live).toBeVisible();
  expect(watches).toEqual([true, false, true]);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await app.call("browser.stop", {}, ws);
});

test("an oversized article is capped and marked incomplete", async ({ app }) => {
  const ws = await app.workspace("Bounded pages");
  const { id: tab } = (await app.call("browser.open", { url: url() + "/long" }, ws)) as { id: string };
  const data = (await app.call("browser.reader", { tab }, ws)) as {
    untrusted: boolean;
    truncated: boolean;
    blocks: { text: string }[];
  };
  expect(data.truncated).toBe(true);
  expect(data.untrusted).toBe(true);
  const text = data.blocks.map((b) => b.text).join("");
  expect(text.length).toBeLessThanOrEqual(48000);
  expect(text).not.toContain("missing-tail");
  await app.call("browser.stop", {}, ws);
});
