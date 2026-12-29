import { existsSync } from "node:fs";
import { createServer } from "node:http";
import { chromium, type Page } from "@playwright/test";
import type { LocationStatus, Tab } from "../../src/contracts";
import { type Stage, expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";
import { caller } from "./seed";

test.use({ trace: "off", permissions: [], actionTimeout: 10000 });
// Use the same disposable test browser installation for the engine. Its normal
// discovery falls back to installed desktop browsers if an override is absent.
const previousChrome = process.env.CHAUSAR_CHROME;
test.beforeAll(() => {
  const executable = chromium.executablePath();
  if (!existsSync(executable)) throw new Error("This test needs the local Playwright Chromium installation.");
  process.env.CHAUSAR_CHROME = executable;
});
test.afterAll(() => {
  if (previousChrome === undefined) delete process.env.CHAUSAR_CHROME;
  else process.env.CHAUSAR_CHROME = previousChrome;
});

const fix = { latitude: -1.23456789, longitude: 2.34567891, accuracy: 7 };

async function pair(app: Stage, ws: string, role: "owner" | "member") {
  const invite = role === "owner" ? { role, every: true } : { role, workspaces: [ws] };
  const { code } = (await app.call("devices.pair_start", invite)) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Paper shop " + role }),
  });
  const { token } = (await response.json()).ok;
  return { token, call: caller(app.url, token) };
}

async function site() {
  const replies: unknown[] = [];
  // The shop only calls Chausar's top-page bridge. A missing bridge must
  // fail the request assertion without invoking native geolocation.
  const server = createServer((req, res) => {
    if (req.method === "POST") {
      let data = "";
      req.on("data", (chunk) => (data += chunk));
      req.on("end", () => {
        replies.push(JSON.parse(data));
        res.end();
      });
      return;
    }
    res.setHeader("Content-Type", "text/html; charset=utf-8");
    res.end(`<!doctype html><title>Paper shop</title><h1>Find a pickup point</h1>
      <button onclick="ask()">Find again</button>
      <button onclick="ask()">Update distance</button>
      <button onclick="ask()">Refresh map</button>
      <button onclick="ask(450)">Quick check</button>
      <script>
        function ask(timeout) {
          if (typeof window.__chausarLocationAnswer !== "function" ||
              !Object.hasOwn(navigator.geolocation, "getCurrentPosition")) return;
          const reply = value => fetch("/result", {method:"POST",body:JSON.stringify(value)});
          navigator.geolocation.getCurrentPosition(
            ({coords: {latitude, longitude, accuracy}}) => reply({latitude, longitude, accuracy}),
            error => reply(error.code), {timeout});
        }
        ask();
      </script>`);
  });
  const origin = "http://127.0.0.1:" + (await listenLocal(server, 0));
  return { origin, replies, close: () => closeLocal(server) };
}

async function desktop(page: Page, app: Stage, ws: string, token: string, tab: string, hindi = false) {
  // No permission is granted to Chromium. Both the permission change event
  // and the sensor belong to the disposable paired UI document.
  let reads = 0;
  let hold = false;
  let release: () => void = () => {};
  await page.exposeFunction("syntheticFix", async () => {
    const latitude = fix.latitude + reads++;
    if (hold)
      await new Promise<void>((resolve) => {
        release = resolve;
      });
    return { ...fix, latitude };
  });
  await page.addInitScript(
    ({ ws, hindi }) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: hindi ? "hi" : "en" }));
      localStorage.setItem("chausar.workspace", JSON.stringify({ [location.host]: ws }));
      sessionStorage.setItem("chausar.window-workspace." + location.host, ws);
      Object.defineProperty(navigator, "geolocation", {
        value: {
          getCurrentPosition(ok: PositionCallback) {
            const device = window as unknown as Window & { syntheticFix(): Promise<GeolocationCoordinates> };
            void device.syntheticFix().then((coords) => ok({ coords } as GeolocationPosition));
          },
        },
      });
      const permission = Object.assign(new EventTarget(), { state: "granted" });
      window.addEventListener("remove-permission", () => {
        permission.state = "denied";
        permission.dispatchEvent(new Event("change"));
      });
      const query = navigator.permissions.query.bind(navigator.permissions);
      navigator.permissions.query = (descriptor) =>
        descriptor.name === "geolocation"
          ? Promise.resolve(permission as PermissionStatus)
          : query(descriptor);
    },
    { ws, hindi },
  );
  await page.goto(app.url + "/#token=" + token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/browser?tab=" + tab);
  return {
    reads: () => reads,
    pause: () => {
      hold = true;
    },
    resume: () => {
      hold = false;
      release();
    },
  };
}

async function askAgain(app: Stage, ws: string, tab: string, name = "Find again") {
  const { items } = (await app.call("browser.elements", { tab }, ws)) as {
    items: { label: string; ref: string }[];
  };
  const button = items.find((item) => item.label === name);
  expect(button).toBeDefined();
  await app.call("browser.click", { tab, ref: button!.ref }, ws);
}

async function shopVisit(app: Stage, page: Page, hindi = false) {
  const ws = await app.workspace("Paper shop");
  const owner = await pair(app, ws, "owner");
  const shop = await site();
  try {
    const { id: tab } = (await app.call("browser.open", { url: shop.origin }, ws)) as Tab;
    const state = () => owner.call("browser.location", { tab }, ws) as Promise<LocationStatus>;
    await expect.poll(state).toMatchObject({ origin: shop.origin, request: expect.any(String) });
    const sensor = await desktop(page, app, ws, owner.token, tab, hindi);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const remember = button(hindi ? "इस टैब में पाँच मिनट के लिए साझा करें" : "Share in this tab for five minutes");
    await expect(remember).toBeVisible({ timeout: 15000 });
    return { ws, owner, shop, tab, state, sensor, remember, button };
  } catch (error) {
    await Promise.all([app.call("browser.stop", {}, ws), shop.close()]);
    throw error;
  }
}

test("five-minute consent expires on the paired desktop", async ({ app, page }) => {
  test.skip(process.env.CHAUSAR_LOCATION_EXPIRY !== "1", "Opt in to the real five-minute clock");
  test.setTimeout(350000);
  const { ws, owner, shop, tab, state, sensor, remember, button } = await shopVisit(app, page);
  try {
    await remember.click();
    await expect.poll(() => shop.replies).toEqual([fix]);
    const { grant } = await state();
    expect(grant).toBeTruthy();
    const start = Date.now();
    await expect.poll(async () => (await state()).grant, { timeout: 315000, intervals: [5000] }).toBeNull();
    expect(Date.now() - start).toBeGreaterThan(290000);
    await expect(button("Stop sharing location in this tab")).toHaveCount(0);
    await askAgain(app, ws, tab);
    await expect(remember).toBeVisible();
    const { request } = await state();
    expect(request).toBeTruthy();
    await expect(
      owner.call(
        "browser.location_answer",
        { tab, origin: shop.origin, request, choice: "reuse", position: fix, grant },
        ws,
      ),
    ).rejects.toThrow(/changed or expired/);
    expect(sensor.reads()).toBe(1);
    await button("Don’t share").click();
    await expect.poll(() => shop.replies).toEqual([fix, 1]);
  } finally {
    await app.call("browser.stop", {}, ws);
    await shop.close();
  }
});

for (const hindi of [false, true]) {
  test(
    "paired owner shares fresh readings only with this tab and can stop in " + (hindi ? "Hindi" : "English"),
    async ({ app, page }) => {
      test.setTimeout(60000);
      const { ws, shop, owner, tab, state, sensor, remember, button } = await shopVisit(app, page, hindi);
      const stop = button(hindi ? "इस टैब में जगह साझा करना बंद करें" : "Stop sharing location in this tab");
      const deny = button(hindi ? "साझा न करें" : "Don’t share");
      const once = button(hindi ? "एक बार साझा करें" : "Share once");
      try {
        await expect(page.locator("bdi").filter({ hasText: shop.origin })).toBeVisible();
        await expect(
          page.getByText(
            hindi ? "इस पेज को इस डिवाइस की जगह बताएँ?" : "Share this device’s location with this page?",
            { exact: true },
          ),
        ).toBeVisible();
        await expect(page.getByText(hindi ? /साइट इसे सहेज सकती है/ : /The site may keep it/)).toBeVisible();
        expect(sensor.reads()).toBe(0);
        expect((await state()).origin_scope).toBeNull();
        await once.click();
        await expect.poll(() => shop.replies).toEqual([fix]);
        expect(await state()).toMatchObject({ request: null, grant: null });
        await askAgain(app, ws, tab);
        await remember.click();
        const next = { ...fix, latitude: fix.latitude + 1 };
        await expect.poll(() => shop.replies).toEqual([fix, next]);
        await expect(stop).toBeVisible();
        const { grant } = await state();
        expect(grant).toBeTruthy();
        await askAgain(app, ws, tab, "Update distance");
        const readings = [fix, next, { ...fix, latitude: fix.latitude + 2 }];
        await expect.poll(() => shop.replies).toEqual(readings);
        sensor.pause();
        await askAgain(app, ws, tab, "Refresh map");
        await expect.poll(sensor.reads).toBe(4);
        const { request } = await state();
        expect(request).toBeTruthy();
        await stop.click();
        await expect(remember).toBeVisible();
        sensor.resume();
        await expect(
          owner.call(
            "browser.location_answer",
            { tab, origin: shop.origin, request, choice: "reuse", position: fix, grant },
            ws,
          ),
        ).rejects.toThrow(/changed or expired/);
        await deny.click();
        await expect.poll(() => shop.replies).toEqual([...readings, 1]);
        expect(sensor.reads()).toBe(4);
        expect(await state()).toMatchObject({ request: null, grant: null });
      } finally {
        sensor.resume();
        await app.call("browser.stop", {}, ws);
        await shop.close();
      }
    },
  );
}

test("a member cannot read or answer and another paired owner cannot reuse this device's grant", async ({
  app,
  page,
}) => {
  const { ws, owner, shop, tab, state, sensor, remember, button } = await shopVisit(app, page);
  try {
    const member = await pair(app, ws, "member");
    const other = await pair(app, ws, "owner");
    const initial = await state();
    const once = { tab, origin: shop.origin, request: initial.request, choice: "once", position: fix };
    await expect(member.call("browser.location", { tab }, ws)).rejects.toThrow();
    await expect(member.call("browser.location_answer", once, ws)).rejects.toThrow();
    await expect(owner.call("browser.location_answer", { ...once, position: null }, ws)).rejects.toThrow(
      /Allow location/,
    );
    expect(await state()).toEqual(initial);
    await remember.click();
    await expect.poll(() => shop.replies).toEqual([fix]);
    const { grant } = await state();
    expect(grant).toBeTruthy();
    sensor.pause();
    await askAgain(app, ws, tab);
    await expect.poll(sensor.reads).toBe(2);
    const { request } = await state();
    expect(request).toBeTruthy();
    expect(await other.call("browser.location", { tab }, ws)).toMatchObject({ grant: null, request });
    await expect(
      other.call("browser.location_answer", { ...once, choice: "reuse", grant, request }, ws),
    ).rejects.toThrow(/changed or expired/);
    await page.evaluate(() => window.dispatchEvent(new Event("remove-permission")));
    await expect.poll(state).toMatchObject({ request, grant: null });
    sensor.resume();
    await button("Don’t share").click();
    await expect.poll(() => shop.replies).toEqual([fix, 1]);
  } finally {
    sensor.resume();
    await app.call("browser.stop", {}, ws);
    await shop.close();
  }
});

test("changing ports discards a late fix and a short site timeout clears the new prompt", async ({
  app,
  page,
}) => {
  const { ws, owner, shop, tab, state, sensor, button } = await shopVisit(app, page);
  const other = await site();
  try {
    const { request } = await state();
    sensor.pause();
    await button("Share once").click();
    await expect.poll(sensor.reads).toBe(1);
    await app.call("browser.navigate", { tab, url: other.origin }, ws);
    await expect
      .poll(state)
      .toMatchObject({ origin: other.origin, request: expect.any(String), grant: null });
    const current = await state();
    expect(current.request).not.toBe(request);
    await expect(page.locator("bdi").filter({ hasText: other.origin })).toBeVisible();
    sensor.resume();
    for (const stale of [
      { origin: shop.origin, request: current.request },
      { origin: other.origin, request },
    ]) {
      await expect(
        owner.call("browser.location_answer", { tab, ...stale, choice: "once", position: fix }, ws),
      ).rejects.toThrow(/changed or expired/);
    }
    await button("Don’t share").click();
    await expect.poll(() => other.replies).toEqual([1]);
    await askAgain(app, ws, tab, "Quick check");
    await expect.poll(() => other.replies).toEqual([1, 3]);
    await expect.poll(state).toMatchObject({ request: null, grant: null });
    expect(sensor.reads()).toBe(1);
    expect(shop.replies).toEqual([]);
  } finally {
    sensor.resume();
    await app.call("browser.stop", {}, ws);
    await Promise.all([shop.close(), other.close()]);
  }
});

test("the paired owner can limit reuse to a viewed tab for the same site and agent", async ({
  app,
  page,
}) => {
  test.setTimeout(80000);
  const ws = await app.workspace("Map desk");
  const owner = await pair(app, ws, "owner");
  const shop = await site();
  const other = await site();
  try {
    const { id: agent } = (await app.call(
      "agents.create",
      { name: "Leela", provider_id: "openai", autonomy: "autonomous" },
      ws,
    )) as { id: string };
    const { id: chat } = (await app.call(
      "conversations.create",
      { title: "Find shops", agent_ids: [agent] },
      ws,
    )) as { id: string };
    const urls = [shop.origin + "/north", shop.origin + "/south", other.origin + "/west"];
    const when = "Open these pickup maps";
    app.ai.turns = [
      {
        when,
        steps: [
          ...urls.map((url) => () => ({ tool: { name: "browser.open", input: { url, keep: true } } })),
          () => ({ text: "Opened the maps." }),
        ],
      },
    ];
    await app.call("messages.send", { conversation_id: chat, text: when + " " + urls.join(" ") }, ws);
    const tabs = () => app.call("browser.tabs", {}, ws) as Promise<Tab[]>;
    await expect.poll(tabs, { timeout: 30000 }).toHaveLength(3);
    const opened = await tabs();
    const [first, second, third] = urls.map(
      (url) => opened.find((tab) => tab.url === url && tab.agent_id === agent)!.id,
    ) as [string, string, string];
    const state = (tab: string) => owner.call("browser.location", { tab }, ws) as Promise<LocationStatus>;
    await expect.poll(() => state(third)).toMatchObject({ request: expect.any(String) });
    const sensor = await desktop(page, app, ws, owner.token, first, true);
    await expect(page.getByText(/Leela .*के दूसरे टैब/)).toBeVisible();
    await page.getByRole("button", { name: "इस एजेंट के टैब में पाँच मिनट के लिए साझा करें" }).click();
    await expect.poll(() => shop.replies).toEqual([fix]);
    const grant = (await state(first)).origin_scope?.grant;
    expect(grant).toBeTruthy();
    const waiting = await state(second);
    expect(waiting).toMatchObject({
      grant: null,
      origin_scope: { grant },
      request: expect.any(String),
    });
    await expect(
      owner.call(
        "browser.location_answer",
        {
          tab: second,
          origin: shop.origin,
          agent_id: "another-agent",
          request: waiting.request,
          choice: "reuse",
          grant,
          across_tabs: true,
          position: fix,
        },
        ws,
      ),
    ).rejects.toThrow(/changed or expired/);
    expect(await state(third)).toMatchObject({ origin_scope: { grant: null }, request: expect.any(String) });
    expect(sensor.reads()).toBe(1);
    await page.goto(app.url + "/browser?tab=" + third);
    await expect(page.locator("bdi").filter({ hasText: other.origin })).toBeVisible();
    await page.getByRole("button", { name: "साझा न करें", exact: true }).click();
    await expect.poll(() => other.replies).toEqual([1]);
    await page.goto(app.url + "/browser?tab=" + second);
    await expect.poll(() => shop.replies).toEqual([fix, { ...fix, latitude: fix.latitude + 1 }]);
    await page.getByRole("button", { name: "इस एजेंट के टैब में जगह साझा करना बंद करें" }).click();
    await expect.poll(() => state(first)).toMatchObject({ origin_scope: { grant: null } });
    await askAgain(app, ws, second);
    await page.getByRole("button", { name: "साझा न करें", exact: true }).click();
    await expect.poll(() => shop.replies).toEqual([fix, { ...fix, latitude: fix.latitude + 1 }, 1]);
    expect(sensor.reads()).toBe(2);
  } finally {
    await app.call("browser.stop", {}, ws);
    await Promise.all([shop.close(), other.close()]);
  }
});

test("a page request expires after one minute even while the paired device is finding a fix", async ({
  app,
  page,
}) => {
  test.skip(process.env.CHAUSAR_LOCATION_EXPIRY !== "1", "Opt in to the real one-minute clock");
  test.setTimeout(95000);
  const started = Date.now();
  const { ws, owner, shop, tab, state, sensor, button } = await shopVisit(app, page);
  try {
    const { request } = await state();
    sensor.pause();
    await button("Share once").click();
    await expect.poll(sensor.reads).toBe(1);
    await expect.poll(() => shop.replies, { timeout: 68000, intervals: [1000] }).toEqual([3]);
    expect(Date.now() - started).toBeGreaterThanOrEqual(59000);
    await expect.poll(state).toMatchObject({ request: null, grant: null });
    await expect(button("Share once")).toHaveCount(0);
    sensor.resume();
    await expect(
      owner.call(
        "browser.location_answer",
        { tab, origin: shop.origin, request, choice: "once", position: fix },
        ws,
      ),
    ).rejects.toThrow(/changed or expired/);
    await askAgain(app, ws, tab);
    await button("Don’t share").click();
    await expect.poll(() => shop.replies).toEqual([3, 1]);
  } finally {
    sensor.resume();
    await app.call("browser.stop", {}, ws);
    await shop.close();
  }
});
