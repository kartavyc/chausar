import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { KEYS, expect, test } from "./fixtures";

test("only the owner can open browser sessions from a direct link or a side panel", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Paper shop");
  await app.open(page, "/browser", ws);
  await expect(page.getByRole("button", { name: "New tab", exact: true })).toBeVisible();
  await expect(page.getByText(/Anyone in this workspace can see downloads/)).toBeVisible();
  for (const role of ["viewer", "member"]) {
    const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as { code: string };
    const response = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    });
    const { ok } = (await response.json()) as { ok: { token: string; role: string } };
    expect(ok.role).toBe(role);
    const tab = await browser.newPage();
    try {
      const calls: string[] = [];
      const check = (text: string) => {
        const name = text.match(/browser\.[a-z_]+/)?.[0];
        if (name) calls.push(name);
      };
      tab.on("websocket", (socket) => socket.on("framesent", ({ payload }) => check(String(payload))));
      tab.on("request", (r) => {
        if (r.url().includes("/api/op/")) check(r.url());
      });
      await tab.goto(app.url + "/#token=" + ok.token);
      await expect(tab.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
      for (const path of ["/browser?tab=tab_shop", "/?panel=browser-tab:tab_shop"]) {
        await tab.goto(app.url + path);
        await expect(tab.getByText("Only the owner can view browser sessions")).toBeVisible();
        await expect(tab.getByRole("button", { name: "New tab", exact: true })).toHaveCount(0);
        await tab.getByRole("button", { name: "Open Files", exact: true }).click();
        await expect(tab).toHaveURL(/\/files$/);
      }
      await tab.goto(app.url + "/settings/browser");
      await expect(tab.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
      await expect(tab.getByRole("link", { name: "Browser profiles" })).toHaveCount(0);
      await expect(tab.getByRole("button", { name: "New profile" })).toHaveCount(0);
      expect(calls).toEqual([]);
    } finally {
      await tab.close();
    }
  }
});

test("a private approval picture is temporary and the owner can still decline after restart", async ({
  fresh,
  page,
}) => {
  test.setTimeout(75_000);
  let sent = 0;
  const site = createServer((req, res) => {
    if (req.method === "POST") sent++;
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(
      '<!doctype html><title>Tea order</title><form method="post"><button>Send message</button></form>',
    );
  });
  await new Promise<void>((resolve) => site.listen(0, "127.0.0.1", resolve));
  const ws = await fresh.workspace("Test shop");
  try {
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    const url = `http://127.0.0.1:${(site.address() as AddressInfo).port}/`;
    const { id } = (await fresh.call("browser.open", { url }, ws)) as { id: string };
    const request = "Check the tea order";
    fresh.ai.turns.push({
      when: request,
      steps: [
        () => ({
          tool: {
            name: "browser.click",
            input: { tab: id, target: { role: "button", name: "Send message" } },
          },
        }),
      ],
    });
    await fresh.open(page, "/", ws);
    await page.getByRole("textbox").first().fill(request);
    await page.keyboard.press("Enter");
    const preview = page.getByRole("button", { name: "Open the picture of the page" });
    await expect(preview).toBeVisible({ timeout: 14_000 });
    await preview.click();
    const dialog = page.getByRole("dialog", { name: /Private preview until/ });
    await expect(dialog).toBeVisible();
    await expect
      .poll(() => dialog.getByRole("img").evaluate((img) => (img as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    const files = await fresh.call("files.list", {}, ws);
    expect(JSON.stringify(files)).not.toContain("Browser approvals");
    await fresh.call("browser.stop", {}, ws);
    fresh.kill();
    await fresh.restart();
    await page.goto(fresh.url + "/approvals");
    await expect(page.getByText(/The private preview is unavailable/)).toBeVisible();
    await expect(preview).toHaveCount(0);
    await page.getByRole("button", { name: "Check the current tab" }).click();
    await expect(page.getByRole("img", { name: /^Live view of/ })).toBeVisible({ timeout: 15_000 });
    await page.goto(fresh.url + "/approvals");
    await page.getByRole("button", { name: "No", exact: true }).click();
    await expect.poll(async () => fresh.call("approvals.list", { state: "pending" }, ws)).toEqual([]);
    expect(sent).toBe(0);
  } finally {
    await fresh.call("browser.stop", {}, ws).catch(() => {});
    site.close();
  }
});

test("a still page recovers a lost first frame, offers retry and stops watching on exit", async ({
  fresh,
  page,
}, info) => {
  const site = createServer((_req, res) => {
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end("<!doctype html><title>Check delivery</title><h1>Delivery notes</h1>");
  });
  await new Promise<void>((resolve) => site.listen(0, "127.0.0.1", resolve));
  const ws = await fresh.workspace("Test deliveries");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  let starts = 0,
    stops = 0,
    dropped = 0;
  try {
    const { id } = (await fresh.call(
      "browser.open",
      { url: "http://127.0.0.1:" + (site.address() as AddressInfo).port },
      ws,
    )) as { id: string };
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        const f = JSON.parse(String(raw));
        if (f.op === "browser.watch" && f.input.tab === id) {
          if (f.input.on) starts++;
          else stops++;
        }
        server.send(raw);
      });
      server.onMessage((raw) => {
        const f = JSON.parse(String(raw));
        if (f.signal?.channel === id && f.signal?.kind === "frame" && starts < 3) {
          dropped++;
          return;
        }
        socket.send(raw);
      });
    });
    await fresh.open(page, "/browser?tab=" + id, ws);
    await expect(page.getByText("The live view didn’t start.")).toBeVisible({ timeout: 15000 });
    expect(starts).toBe(2);
    expect(stops).toBe(1);
    expect(dropped).toBeGreaterThan(0);
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect(page.getByRole("img", { name: /^Live view of/ })).toBeVisible({ timeout: 10000 });
    await page.screenshot({ path: info.outputPath("recovered.png") });
    await page.getByRole("link", { name: "Home", exact: true }).click();
    await expect.poll(() => stops).toBe(starts);
  } finally {
    await fresh.call("browser.stop", {}, ws).catch(() => {});
    site.close();
  }
});
