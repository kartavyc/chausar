import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, test } from "./fixtures";
import { caller } from "./seed";

test.skip(process.platform === "win32", "Private tabs require Chrome’s pipe transport.");

for (const hindi of [false, true]) {
  test(
    "temporary browser stays outside profiles and history " + (hindi ? "Hindi phone" : "desktop"),
    async ({ app, page }, info) => {
      test.setTimeout(60000);
      const ws = await app.workspace("Notebook studio");
      const visits: string[] = [];
      const site = createServer((req, res) => {
        visits.push(req.url ?? "");
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(`<!DOCTYPE html><html lang=en><title>Studio archive</title>
        <style>
        body{margin:0;background:#fbf7ef;color:#332115;font:24px system-ui}
        header{display:flex;justify-content:space-between;padding:28px 72px;border-bottom:1px solid #deceba}
        article{margin:85px 72px}small{letter-spacing:4px}h1{font:72px Georgia;margin:24px 0}
        input,button{font:inherit;padding:14px;border:1px solid #256348;border-radius:4px}
        button{background:#235a42;color:white}
        </style>
        <header><b>Birch Paper Co.</b> Collection guide</header>
        <article><small>STUDIO ARCHIVE</small><h1>${req.url?.startsWith("/matches") ? "Matching papers" : "Find a paper sample"}</h1>
        <p>Look up a colour or a paper weight.</p><form action="/matches"><input name="sample" placeholder="Paper name" autofocus> <button>Search</button></form></article></html>`);
      });
      await new Promise<void>((resolve) => site.listen(0, "127.0.0.1", resolve));
      try {
        if (hindi) {
          await page.setViewportSize({ width: 375, height: 740 });
          await page.addInitScript(() =>
            localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
          );
        }
        const url = "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/temporary-visit";
        const calls: string[] = [];
        page.on("websocket", (ws) =>
          ws.on("framesent", ({ payload }) => {
            const op = JSON.parse(String(payload)).op;
            if (typeof op === "string" && op.startsWith("browser.")) calls.push(op);
          }),
        );
        const create = hindi ? "नया टैब" : "New tab";
        const title = hindi ? "निजी टैब" : "Private tab";
        const address = hindi ? "पता" : "Address";
        await app.open(page, "/browser", ws);
        const newTab = page.getByRole("button", { name: create, exact: true });
        await newTab.press("Enter");
        const dialog = page.getByRole("dialog", { name: create });
        const choice = dialog.getByRole("switch", { name: new RegExp(title) });
        await expect(choice).not.toBeChecked();
        await choice.press("Space");
        const entry = dialog.getByLabel(address, { exact: true });
        await entry.fill(url);
        await page.screenshot({ path: info.outputPath("offer.png"), animations: "disabled" });
        expect(visits).toHaveLength(0);
        await entry.press("Enter");
        const viewer = page.getByRole("dialog", { name: title, exact: true });
        const frame = viewer.getByRole("img", { name: hindi ? "निजी पेज" : "Private page" });
        const location = viewer.getByLabel(address, { exact: true });
        await expect(location).toHaveValue(url, { timeout: 15000 });
        await expect.poll(() => frame.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(1160);
        await page.screenshot({
          path: info.outputPath(hindi ? "phone.png" : "desktop.png"),
          animations: "disabled",
        });
        expect(await viewer.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
        if (!hindi) {
          const box = (await frame.boundingBox())!;
          await frame.click({ position: { x: box.width * 0.15, y: box.height * 0.56 } });
          await page.keyboard.type("cotton");
          await page.keyboard.press("Enter");
          await expect.poll(() => visits.filter((v) => v.includes("sample=cotton"))).toHaveLength(1);
          await expect(location).toHaveValue(/matches\?sample=cotton/);
          await viewer.getByRole("button", { name: "Back", exact: true }).click();
          await expect(location).toHaveValue(url);
          await viewer.getByRole("button", { name: "Forward", exact: true }).click();
          await expect(location).toHaveValue(/matches\?sample=cotton/);
          await viewer.getByRole("button", { name: "Actual size" }).click();
          await expect(viewer.getByRole("button", { name: "Fit page" })).toBeVisible();
          await viewer.getByRole("button", { name: "Close private tab" }).click();
        } else await page.keyboard.press("Escape");
        await expect(viewer).toHaveCount(0);
        await expect.poll(() => calls.filter((op) => op === "browser.private_close")).toHaveLength(1);
        expect(
          calls.filter((op) =>
            ["browser.open", "browser.navigate", "browser.watch", "browser.input"].includes(op),
          ),
        ).toEqual([]);
        expect(await app.call("browser.tabs", {}, ws)).toEqual([]);
        expect(await app.call("browser.history", {}, ws)).toEqual([]);
        expect(await app.call("browser.profiles", {}, ws)).toEqual([]);
        expect(
          await page.evaluate(() => JSON.stringify([localStorage, sessionStorage, window.location.href])),
        ).not.toMatch(/temporary-visit|sample=cotton/);
        await newTab.click();
        await expect(entry).toHaveValue("");
        await expect(choice).not.toBeChecked();
        if (!hindi) {
          await choice.click();
          await entry.fill(url);
          await choice.click();
          await expect(entry).toHaveValue("");
          await choice.click();
          await entry.fill(url);
          await entry.press("Enter");
          await expect(location).toHaveValue(url, { timeout: 15000 });
          await page.evaluate(() => {
            Object.defineProperty(document, "visibilityState", { configurable: true, value: "hidden" });
            document.dispatchEvent(new Event("visibilitychange"));
          });
          await expect.poll(() => calls.filter((op) => op === "browser.private_close")).toHaveLength(2);
          await expect(viewer).toHaveCount(0);
          await page.evaluate(() => {
            Reflect.deleteProperty(document, "visibilityState");
            document.dispatchEvent(new Event("visibilitychange"));
          });
          await expect(dialog).toHaveCount(0);
        } else await page.keyboard.press("Escape");
      } finally {
        await app.call("browser.stop", {}, ws);
        site.close();
      }
    },
  );
}

test("a paired owner can use regular profiles but cannot start a temporary session", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Second desk");
  const { code } = (await app.call("devices.pair_start", { role: "owner", every: true })) as { code: string };
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { token } = (await r.json()).ok;
  const call = caller(app.url, token);
  expect(await call("browser.status", {}, ws)).toMatchObject({ private_available: false });
  await expect(call("browser.private_open", { url: "http://127.0.0.1/" }, ws)).rejects.toThrow(
    /Only the owner/,
  );
  await page.goto(app.url + "/#token=" + token);
  await expect(page.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
  await page.goto(app.url + "/browser");
  await page.getByRole("button", { name: "New tab", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New tab" });
  await expect(dialog.getByRole("combobox", { name: "Browser profile" })).toBeEnabled();
  await expect(dialog.getByRole("switch", { name: /Private tab/ })).toHaveCount(0);
});
