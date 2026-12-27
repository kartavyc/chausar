import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

const site = createServer((_req, res) => {
  res.setHeader("content-type", "text/html");
  res.end(
    '<!doctype html><title>Fixture heading</title><body style="margin:0;background:#008833;height:3200px"><div style="height:970px;background:#aa0022"></div>',
  );
});
test.beforeAll(async () => {
  await new Promise<void>((ok) => site.listen(0, "127.0.0.1", ok));
});
test.afterAll(() => site.close());

async function fixture(app: Stage, page: Page, host = true, hi = false) {
  const ws = await app.workspace("Synthetic browser");
  const url = "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/fixture";
  const { id } = (await app.call("browser.open", { url }, ws)) as { id: string };
  await page.addInitScript(
    ({ token, hi, host, origin, url, id, ws }) => {
      Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      if (hi) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
      const report = {
        starts: 0,
        stops: 0,
        frames: 0,
        red: false,
        green: false,
        unexpected: false,
        session: "",
        hindi: false,
      };
      type Listener = (e: { payload: { session: string; dock: boolean } }) => void;
      const listeners = new Set<Listener>();
      Object.assign(window, {
        __CHAUSAR__: host ? { url: origin, token, platform: "desktop" } : undefined,
        picture: report,
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label: "main" }) },
          event: {
            listen: async (name: string, fn: Listener, opts: { target?: string }) => {
              if (name === "picture-ended") {
                if (opts?.target !== "main") report.unexpected = true;
                listeners.add(fn);
              }
              return () => listeners.delete(fn);
            },
          },
          core: {
            invoke: async (
              name: string,
              packet: {
                session: string;
                server: string;
                change: { kind: string; state?: string; jpeg?: string; hindi?: boolean };
              },
            ) => {
              if (name !== "browser_picture") throw Error("unsupported");
              const { session, server, change } = packet;
              if (
                server !== origin ||
                [token, url, id, ws, "Fixture heading"].some((x) => JSON.stringify(packet).includes(x))
              )
                report.unexpected = true;
              if (change.kind === "start") {
                report.session = session;
                report.hindi = !!change.hindi;
                report.starts++;
              }
              if (change.kind === "stop" && report.session === session) report.stops++;
              if (change.kind === "update" && change.jpeg) {
                if (report.session !== session || report.stops) report.unexpected = true;
                const img = new Image();
                img.src = "data:image/jpeg;base64," + change.jpeg;
                await img.decode();
                const ctx = new OffscreenCanvas(1, 1).getContext("2d")!;
                ctx.drawImage(img, 0, 0, 1, 1);
                const [r, g] = ctx.getImageData(0, 0, 1, 1).data;
                if (r! > g!) report.red = true;
                if (g! > r!) report.green = true;
                report.frames++;
              }
            },
          },
        },
      });
      window.addEventListener("test-dock", () =>
        listeners.forEach((f) => f({ payload: { session: report.session, dock: true } })),
      );
      window.addEventListener("old-dock", () =>
        listeners.forEach((f) => f({ payload: { session: "old", dock: true } })),
      );
    },
    { token: app.token, hi, host, origin: app.url, url, id, ws },
  );
  await app.open(page, "/browser?tab=" + id, ws);
  return { ws, id };
}
const picture = (page: Page) =>
  page.evaluate(
    () =>
      (
        window as unknown as {
          picture: {
            starts: number;
            stops: number;
            red: boolean;
            green: boolean;
            unexpected: boolean;
            hindi: boolean;
            session: string;
          };
        }
      ).picture,
  );
const float = (page: Page) => page.getByRole("button", { name: "Float this tab" });

test("the same floating page updates over Chat and docks without driving or closing the tab", async ({
  app,
  page,
}, info) => {
  test.setTimeout(60000);
  const { ws, id } = await fixture(app, page);
  await expect(float(page)).toBeEnabled({ timeout: 18000 });
  await float(page).click();
  await expect(page.getByText(/Some screen capture tools/)).toBeVisible();
  await page.screenshot({ animations: "disabled", path: info.outputPath("review.png") });
  await page.keyboard.press("Escape");
  expect((await picture(page)).starts).toBe(0);
  await float(page).click();
  await page.getByRole("button", { name: "Float tab", exact: true }).click();
  await expect
    .poll(() => picture(page))
    .toMatchObject({ starts: 1, red: true, unexpected: false, hindi: false });
  await page.getByRole("link", { name: "Chat", exact: true }).click();
  await expect(page.getByRole("textbox", { name: /Message/ }).last()).toBeVisible();
  await app.call("browser.scroll", { tab: id, dy: 1200 }, ws);
  await expect.poll(() => picture(page)).toMatchObject({ green: true, unexpected: false });
  await page.evaluate(() => window.dispatchEvent(new Event("old-dock")));
  await expect(page).not.toHaveURL(/panel=/);
  await page.evaluate(() => window.dispatchEvent(new Event("test-dock")));
  await expect.poll(() => picture(page)).toMatchObject({ stops: 1, unexpected: false });
  await expect(page.getByRole("button", { name: "Take over" })).toBeVisible();
  expect(new URL(page.url()).searchParams.get("panel")).toBe("browser-tab:" + id);
  const snapshot = await picture(page);
  expect(
    await page.evaluate(
      (key) =>
        [localStorage, sessionStorage].some((s) =>
          Object.values(s).some((v) => String(v).includes(key) || String(v).includes("/9j/")),
        ),
      snapshot.session,
    ),
  ).toBe(false);
  expect(await app.call("browser.tab", { tab: id }, ws)).toMatchObject({ id, state: "agent" });
  await app.call("browser.stop", {}, ws);
});

test("moving between workspaces closes the picture and ignores delayed Dock", async ({ app, page }) => {
  const { ws } = await fixture(app, page);
  const other = "Picture on another desk";
  await app.workspace(other);
  await expect(float(page)).toBeEnabled({ timeout: 18000 });
  await float(page).press("Enter");
  await page.getByRole("button", { name: "Float tab", exact: true }).press("Enter");
  await expect.poll(() => picture(page)).toMatchObject({ red: true });
  await page.getByRole("link", { name: "Chat", exact: true }).click();
  await page.getByRole("button", { name: "Who can read this chat?" }).click();
  await page.getByRole("region", { name: "Switch workspace" }).getByRole("button", { name: other }).click();
  await expect.poll(() => picture(page)).toMatchObject({ stops: 1, unexpected: false });
  await page.evaluate(() => window.dispatchEvent(new Event("test-dock")));
  await expect(page).not.toHaveURL(/panel=/);
  await app.call("browser.stop", {}, ws);
});

test("a Hindi picture closes when the watched tab closes", async ({ app, page }, info) => {
  const { ws, id } = await fixture(app, page, true, true);
  await page.setViewportSize({ width: 390, height: 800 });
  const start = page.getByRole("button", { name: "इस टैब को अलग दिखाएँ" });
  await expect(start).toBeEnabled({ timeout: 18000 });
  await start.click();
  await expect(page.getByText(/स्क्रीन रिकॉर्ड करने वाले/)).toBeVisible();
  await page.screenshot({ animations: "disabled", path: info.outputPath("hindi.png") });
  await page.getByRole("button", { name: "अलग दिखाएँ", exact: true }).click();
  await expect.poll(() => picture(page)).toMatchObject({ red: true, hindi: true });
  await app.call("browser.close", { tab: id }, ws);
  await expect.poll(() => picture(page)).toMatchObject({ stops: 1, unexpected: false });
  await app.call("browser.stop", {}, ws);
});

test("another connection to the engine cannot float an owner page", async ({ app, page }) => {
  const { ws } = await fixture(app, page, false);
  await expect(page.getByRole("img", { name: /Live view of/ })).toBeVisible({ timeout: 18000 });
  await expect(float(page)).toHaveCount(0);
  expect((await picture(page)).starts).toBe(0);
  await app.call("browser.stop", {}, ws);
});

test("viewing a different browser profile closes the previous picture without following it", async ({
  app,
  page,
}) => {
  test.setTimeout(45000);
  const { ws } = await fixture(app, page);
  await expect(float(page)).toBeEnabled({ timeout: 18000 });
  await float(page).click();
  await page.getByRole("button", { name: "Float tab", exact: true }).click();
  await expect.poll(() => picture(page)).toMatchObject({ red: true });
  const { id: profile } = (await app.call(
    "browser.profile_create",
    { name: "Isolated trial", headless: true },
    ws,
  )) as { id: string };
  await app.call(
    "browser.open",
    { profile, url: "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/second" },
    ws,
  );
  await page
    .getByRole("button", { name: /Isolated trial/ })
    .first()
    .click();
  await expect.poll(() => picture(page)).toMatchObject({ starts: 1, stops: 1, unexpected: false });
  await expect(float(page)).toBeEnabled();
  await app.call("browser.stop", {}, ws);
});
