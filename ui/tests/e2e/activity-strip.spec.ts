import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

// Only the UI bridge is simulated. No Mac window, screen capture or credentials.
async function mac(page: Page, app: Stage, host: boolean) {
  await page.addInitScript(
    ({ url, token, host }) => {
      Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      let enabled = false;
      const listeners = new Map<string, Set<(event: { payload: unknown }) => void>>();
      const fire = (key: string, payload: unknown) => listeners.get(key)?.forEach((f) => f({ payload }));
      Object.assign(window, {
        __CHAUSAR__: host ? { url, token, platform: "desktop" } : undefined,
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label: "main" }) },
          event: {
            listen: async (key: string, fn: (event: { payload: unknown }) => void) => {
              const current = listeners.get(key) ?? new Set();
              current.add(fn);
              listeners.set(key, current);
              return () => current.delete(fn);
            },
          },
          core: {
            invoke: async (name: string, args: { server: string; expected?: boolean; enabled?: boolean }) => {
              if (name !== "activity_strip") throw Error("unsupported");
              if (args.server !== url || "token" in args) throw Error("wrong local target");
              sessionStorage.setItem("heard", "yes");
              if (args.enabled !== undefined) {
                if (args.expected !== enabled) throw "changed";
                enabled = args.enabled;
              }
              return enabled;
            },
          },
        },
      });
      window.addEventListener("hide-strip", () => {
        enabled = false;
        fire("activity-strip-changed", null);
      });
      window.addEventListener("review-strip", () => fire("app-menu", "mac-review"));
      window.addEventListener("stale-strip", () => {
        enabled = !enabled;
      });
    },
    { url: app.url, token: app.token, host },
  );
}

test("a local owner can show activity, follow a native hide and choose when to navigate", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local owner");
  await mac(page, app, true);
  await app.open(page, "/settings/this-device", ws);
  const show = page.getByRole("switch", { name: /Show activity above other windows/ });
  await expect(show).not.toBeChecked();
  await expect(page.getByText(/some apps can still capture it/)).toBeVisible();
  await show.press("Space");
  await expect(show).toBeChecked();
  await page.evaluate(() => window.dispatchEvent(new Event("hide-strip")));
  await expect(show).not.toBeChecked();
  await page.evaluate(() => window.dispatchEvent(new Event("stale-strip")));
  await show.click();
  await expect(page.getByText(/Check the activity strip setting again/)).toBeVisible();
  await expect(show).toBeChecked();
  await page.evaluate(() => window.dispatchEvent(new Event("review-strip")));
  await expect(page.getByText("Review this workspace on Home", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/settings\/this-device$/);
  await page.getByRole("button", { name: "Go to Home", exact: true }).click();
  await expect(page).toHaveURL(app.url + "/");
});

test("a browser session reading the same workspace is not the installed host", async ({ app, page }) => {
  await mac(page, app, false);
  await app.open(page, "/settings/this-device", await app.workspace("Web session"));
  await expect(page.getByText("Look", { exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: /Show activity above other windows/ })).toHaveCount(0);
  expect(await page.evaluate(() => sessionStorage.getItem("heard"))).toBeNull();
  await page.evaluate(() => window.dispatchEvent(new Event("review-strip")));
  await expect(page.getByText("Review this workspace on Home")).toHaveCount(0);
  await expect(page).toHaveURL(/\/settings\/this-device$/);
});

test("navigating to another screen invalidates the previous review action", async ({ page, app }) => {
  const ws = await app.workspace("First workspace");
  await mac(page, app, true);
  await app.open(page, "/settings/this-device", ws);
  const strip = page.getByRole("switch", { name: /Show activity above other windows/ });
  await expect(strip).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("review-strip")));
  const action = page.getByRole("button", { name: "Go to Home", exact: true });
  await expect(action).toBeVisible();
  await page.getByRole("link", { name: "Shortcuts", exact: true }).click();
  await expect(action).toHaveCount(0);
  await expect(page).toHaveURL(/\/settings\/shortcuts$/);
});

test("a paired viewer cannot enable host activity or get a review action", async ({ app, page }) => {
  const ws = await app.workspace("A limited team");
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    workspaces: [ws],
    name: "Shared device",
  })) as { code: string };
  const pairing = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(pairing.ok).toBe(true);
  const { ok } = (await pairing.json()) as { ok: { token: string } };
  // Even if a shell hands the app the same paired account, it lacks the owner's role.
  await mac(page, { ...app, token: ok.token }, true);
  await page.goto(app.url + "/settings/this-device");
  await expect(page.getByText("Look", { exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: /Show activity above other windows/ })).toHaveCount(0);
  expect(await page.evaluate(() => sessionStorage.getItem("heard"))).toBeNull();
  await page.evaluate(() => window.dispatchEvent(new Event("review-strip")));
  await expect(page.getByText("Review this workspace on Home")).toHaveCount(0);
  await expect(page).toHaveURL(/\/settings\/this-device$/);
});
