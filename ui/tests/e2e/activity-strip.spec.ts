import type { Page } from "@playwright/test";
import { desktopComputers, linkComputer } from "./computers";
import { seedKernel } from "./engine";
import { expect, test, type Stage } from "./fixtures";

// Only the UI bridge is simulated. No Mac window, screen capture or credentials.
async function mac(page: Page, app: Stage, host: boolean) {
  await page.addInitScript(
    ({ url, token, host }) => {
      Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      type Size = "compact" | "standard" | "large";
      type Filter = "local" | "all" | { computer: number[] };
      type Request =
        | { kind: "set_filter"; filter: Filter; expected: Filter }
        | { kind: "report"; revision: number; totals: unknown; started: number }
        | { kind: "read" }
        | { kind: "set_haptics"; haptics: boolean; expected: boolean }
        | { kind: "set_enabled"; enabled: boolean; expected: boolean }
        | { kind: "set_size"; size: Size; expected: Size };
      const saved = sessionStorage.getItem("synthetic-strip-preference");
      let preference: { enabled: boolean; size: Size; filter: Filter; revision: number; haptics: boolean } =
        saved
          ? JSON.parse(saved)
          : { enabled: false, size: "standard", filter: "local", revision: 0, haptics: false };
      const listeners = new Map<string, Set<(event: { payload: unknown }) => void>>();
      const fire = (key: string, payload: unknown) => listeners.get(key)?.forEach((f) => f({ payload }));
      const persist = (change: Partial<typeof preference>) => {
        if ("enabled" in change || "filter" in change) {
          preference.revision++;
          sessionStorage.removeItem("strip-report");
        }
        preference = { ...preference, ...change };
        sessionStorage.setItem("synthetic-strip-preference", JSON.stringify(preference));
        fire("activity-strip-changed", null);
      };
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
            invoke: async (name: string, args: { server: string; request?: Request }) => {
              if (name !== "activity_strip") throw Error("unsupported");
              if (args.server !== url || "token" in args) throw Error("wrong local target");
              sessionStorage.setItem("heard", "yes");
              const request = args.request;
              if (!request) return preference.enabled;
              if (request.kind === "report") {
                if (
                  !preference.enabled ||
                  preference.filter === "local" ||
                  request.revision !== preference.revision
                )
                  throw "changed";
                sessionStorage.setItem("strip-report", JSON.stringify(request));
              } else if (request.kind === "set_haptics") {
                if (request.expected !== preference.haptics) throw "changed";
                persist({ haptics: request.haptics });
              } else if (request.kind === "set_filter") {
                if (JSON.stringify(request.expected) !== JSON.stringify(preference.filter)) throw "changed";
                persist({ filter: request.filter });
              } else if (request.kind === "set_enabled") {
                if (request.expected !== preference.enabled) throw "changed";
                persist({ enabled: request.enabled });
              } else if (request.kind === "set_size") {
                if (request.expected !== preference.size) throw "changed";
                persist({ size: request.size });
              }
              return { ...preference };
            },
          },
        },
      });
      window.addEventListener("hide-strip", () => persist({ enabled: false }));
      window.addEventListener("review-strip", () => fire("app-menu", "mac-review"));
      window.addEventListener("stale-strip", () => {
        preference.enabled = !preference.enabled;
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

test("trackpad feedback is opt-in and survives hiding the strip and reopening the app", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Trackpad");
  await mac(page, app, true);
  await app.open(page, "/settings/this-device", ws);
  const show = page.getByRole("switch", { name: "Show activity above other windows" });
  const feedback = page.getByRole("switch", { name: "Feel a tap on the trackpad" });
  await expect(show).not.toBeChecked();
  await expect(feedback).toHaveCount(0);
  await show.click();
  await expect(feedback).not.toBeChecked();
  await feedback.press("Space");
  await expect(feedback).toBeChecked();
  await page.evaluate(() => window.dispatchEvent(new Event("hide-strip")));
  await expect(feedback).toHaveCount(0);
  await page.reload();
  await expect(show).not.toBeChecked();
  await show.click();
  await expect(feedback).toBeChecked();
  await feedback.click();
  await expect(feedback).not.toBeChecked();
  await expect(show).toBeChecked();
});

test("size choices persist across reload and a resize keeps the strip off", async ({ app, page }) => {
  const ws = await app.workspace("Local size choices");
  await mac(page, app, true);
  await app.open(page, "/settings/this-device", ws);
  const show = page.getByRole("switch", { name: "Show activity above other windows" });
  const sizes = page.getByRole("radiogroup", { name: "Activity strip size" });
  const standard = sizes.getByRole("radio", { name: "Standard" });
  const large = sizes.getByRole("radio", { name: "Large" });
  const compact = sizes.getByRole("radio", { name: "Compact" });
  await expect(standard).toBeChecked();
  await expect(show).not.toBeChecked();
  await standard.press("ArrowRight");
  await expect(large).toBeChecked();
  await expect(show).not.toBeChecked();
  await show.click();
  await expect(show).toBeChecked();
  await page.reload();
  await expect(show).toBeChecked();
  await expect(large).toBeChecked();
  await compact.click();
  await expect(compact).toBeChecked();
  await page.evaluate(() => window.dispatchEvent(new Event("hide-strip")));
  await page.reload();
  await expect(show).not.toBeChecked();
  await expect(compact).toBeChecked();
});

test("a browser session reading the same workspace is not the installed host", async ({ app, page }) => {
  await mac(page, app, false);
  await app.open(page, "/settings/this-device", await app.workspace("Web session"));
  await expect(page.getByRole("heading", { name: "Language and appearance", exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: /Show activity above other windows/ })).toHaveCount(0);
  await expect(page.getByRole("radiogroup", { name: "Activity strip size" })).toHaveCount(0);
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
  await expect(page.getByRole("heading", { name: "Language and appearance", exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: /Show activity above other windows/ })).toHaveCount(0);
  await expect(page.getByRole("radiogroup", { name: "Activity strip size" })).toHaveCount(0);
  expect(await page.evaluate(() => sessionStorage.getItem("heard"))).toBeNull();
  await page.evaluate(() => window.dispatchEvent(new Event("review-strip")));
  await expect(page.getByText("Review this workspace on Home")).toHaveCount(0);
  await expect(page).toHaveURL(/\/settings\/this-device$/);
});

async function twoComputers(page: Page, app: Stage, second: Stage, name = "Workshop") {
  await mac(page, app, true);
  await desktopComputers(page, app, await app.workspace("Orchard"), [
    { id: new URL(second.url).host, url: second.url, token: second.token, name },
  ]);
  await page.goto("http://tauri.localhost/settings/this-device");
}

const report = (page: Page) =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem("strip-report") ?? "null"));
const totals = (page: Page) => expect.poll(async () => (await report(page))?.totals);

test("filter by keyboard, count a second owner’s work beyond Settings, and clear a disconnected reading", async ({
  app,
  second,
  page,
}) => {
  const { approvals } = await seedKernel(second.home, second.call);
  await twoComputers(page, app, second);
  const filters = page.getByRole("group", { name: "Count activity from" });
  const local = filters.getByRole("radio", { name: "This Mac only" });
  const other = filters.getByRole("radio", { name: /Workshop/ });
  const all = filters.getByRole("radio", { name: "All computers" });
  const show = page.getByRole("switch", { name: "Show activity above other windows" });
  await expect(local).toBeChecked();
  await local.press("ArrowRight");
  await expect(other).toBeChecked();
  await expect(show).not.toBeChecked();
  expect(await report(page)).toBeNull();
  const saved = await page.evaluate(() => sessionStorage.getItem("synthetic-strip-preference"));
  expect(saved).not.toContain("Workshop");
  expect(saved).not.toContain(second.url);
  expect(saved).not.toContain(second.token);
  await show.click();
  await totals(page).toMatchObject({ online: 1, unavailable: 0, approvals: approvals.length });
  const reading = await report(page);
  expect(Object.keys(reading).sort()).toEqual(["kind", "revision", "started", "totals"]);
  expect(Object.keys(reading.totals).sort()).toEqual([
    "approvals",
    "online",
    "running",
    "unavailable",
    "waiting",
  ]);
  await page.reload();
  await expect(other).toBeChecked();
  await totals(page).toMatchObject({ online: 1, approvals: approvals.length });
  await other.press("ArrowRight");
  await expect(all).toBeChecked();
  await totals(page).toMatchObject({ online: 1, approvals: approvals.length });
  await local.click();
  await expect(local).toBeChecked();
  expect(await report(page)).toBeNull();
  await all.click();
  await totals(page).toMatchObject({ online: 1 });
  await page.getByRole("link", { name: "Shortcuts", exact: true }).click();
  await expect(filters).toHaveCount(0);
  await second.kill();
  await totals(page).toEqual({ online: 0, unavailable: 1, running: 0, waiting: 0, approvals: 0 });
  await second.restart();
  await totals(page).toMatchObject({ online: 1, approvals: approvals.length });
  await page.evaluate(() => window.dispatchEvent(new Event("hide-strip")));
  await expect.poll(() => report(page)).toBeNull();
});

test("a forgotten computer disappears from the narrow Hindi setting without falling back to another login", async ({
  app,
  second,
  page,
}) => {
  await page.setViewportSize({ width: 370, height: 790 });
  await twoComputers(page, app, second, "PeachOrchard".repeat(6));
  await page.getByRole("radio", { name: "हिन्दी", exact: true }).click();
  const filters = page.getByRole("group", { name: "कहाँ की गतिविधि गिनें" });
  const remote = filters.getByRole("radio", { name: /PeachOrchard/ });
  await remote.check();
  await expect(remote).toBeChecked();
  expect(await filters.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.getByRole("switch", { name: /दूसरी विंडो के ऊपर गतिविधि/ }).click();
  await totals(page).toMatchObject({ online: 1, approvals: 0 });
  await page.evaluate((url) => {
    const key = "chausar.servers";
    const saved = JSON.parse(localStorage.getItem(key)!);
    saved.servers = saved.servers.filter((s: { url: string }) => s.url !== url);
    localStorage.setItem(key, JSON.stringify(saved));
    window.dispatchEvent(new StorageEvent("storage", { key, storageArea: localStorage }));
  }, second.url);
  await expect(remote).toHaveCount(0);
  await expect(filters).not.toContainText("PeachOrchard");
  await expect(filters.getByRole("status")).toContainText("वह कंप्यूटर उपलब्ध नहीं है");
  await totals(page).toBeNull();
  await filters.getByRole("radio", { name: "सभी कंप्यूटर" }).check();
  await totals(page).toMatchObject({ online: 0, unavailable: 0 });
  await filters.getByRole("radio", { name: "सिर्फ़ यह Mac" }).click();
  expect(
    await page.evaluate(() => JSON.parse(sessionStorage.getItem("synthetic-strip-preference")!).filter),
  ).toBe("local");
  await expect(filters).toHaveCount(0);
});

test("a second computer shared only for viewing cannot contribute its private totals", async ({
  app,
  second,
  page,
}) => {
  const sharing = await second.workspace("Public garden");
  await seedKernel(second.home, second.call);
  const link = await linkComputer(second, sharing, "viewer");
  await twoComputers(page, app, { ...second, token: link.token });
  await page.getByRole("radio", { name: "All computers" }).check();
  await page.getByRole("switch", { name: "Show activity above other windows" }).click();
  await totals(page).toEqual({ online: 0, unavailable: 1, running: 0, waiting: 0, approvals: 0 });
});

test("private addresses only keeps a blocked computer out of both the choices and the count", async ({
  app,
  second,
  page,
}) => {
  await mac(page, app, true);
  await page.addInitScript(() => localStorage.setItem("chausar.desktop.privateOnly", "on"));
  const blocked = "bookshop.invalid";
  const attempted: string[] = [];
  await page.route("https://bookshop.invalid/**", (route) => {
    attempted.push("request");
    return route.abort();
  });
  await page.routeWebSocket("wss://bookshop.invalid/**", (socket) => {
    attempted.push("socket");
    void socket.close();
  });
  await desktopComputers(page, app, await app.workspace("Market"), [
    { id: new URL(second.url).host, name: "Workshop", url: second.url, token: second.token },
    { id: blocked, name: "Private label", url: "https://" + blocked, token: "cd_fictional" },
  ]);
  await page.goto("http://tauri.localhost/settings/this-device");
  const filters = page.getByRole("group", { name: "Count activity from" });
  await expect(filters.getByRole("radio")).toHaveCount(3);
  await expect(filters).not.toContainText("Private label");
  await filters.getByRole("radio", { name: "All computers" }).check();
  await page.getByRole("switch", { name: "Show activity above other windows" }).click();
  await totals(page).toMatchObject({ online: 1, unavailable: 0 });
  expect(attempted).toEqual([]);
});
