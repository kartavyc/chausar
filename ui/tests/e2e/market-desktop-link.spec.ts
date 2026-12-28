import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import type { MarketDetail, MarketPreviewCreated } from "@/contracts";
import { expect, test, type Stage } from "./fixtures";

const desktop = "http://tauri.localhost";
const root = new URL("../../../", import.meta.url).pathname;
const ui = process.env.CHAUSAR_UI ?? join(root, "ui/dist");
const csp = (
  JSON.parse(readFileSync(join(root, "apps/desktop/src-tauri/tauri.conf.json"), "utf8")) as {
    app: { security: { csp: string } };
  }
).app.security.csp;

const writeOp =
  /^(market\.(install|update|remove|rollback|import|source_add|source_remove|preview_link_create|preview_link_revoke)|mcp\.(add|add_account|test|sign_in|directory)|connections\.(start|finish|repair|test|remove|native_key)|playbooks\.install|messages\.send)$/;

type RpcCall = { op: string; input: unknown };

test.use({ serviceWorkers: "block", viewport: { width: 1360, height: 900 } });

async function mountDesktop(
  page: Page,
  app: Stage,
  ws: string,
  opts: {
    token?: string;
    language?: "en" | "hi";
    intercept?: (msg: RpcCall) => { error: { code: string; message: string; recovery?: string } } | undefined;
  } = {},
) {
  const token = opts.token ?? app.token;
  const language = opts.language ?? "en";
  const calls: RpcCall[] = [];
  const writes: RpcCall[] = [];
  const outside: string[] = [];
  const allowedOrigins = new Set([desktop, new URL(app.url).origin]);

  await page.context().route(`${desktop}/**`, async (route) => {
    const path = new URL(route.request().url()).pathname;
    await route.fulfill({
      path: join(ui, /\.\w+$/.test(path) ? path : "index.html"),
      headers: { "content-security-policy": csp },
    });
  });
  await page.context().grantPermissions(["local-network-access"], { origin: desktop });
  await page.route("**/*", (route) => {
    const parsed = new URL(route.request().url());
    if (!/^https?:$/.test(parsed.protocol) || allowedOrigins.has(parsed.origin)) return route.fallback();
    outside.push(route.request().url());
    return route.abort();
  });
  await page.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id?: number; op?: string; input?: unknown };
      if (msg.op) {
        const call = { op: msg.op, input: msg.input };
        calls.push(call);
        if (writeOp.test(msg.op)) writes.push(call);
        const failure = opts.intercept?.(call);
        if (failure && msg.id !== undefined) {
          socket.send(JSON.stringify({ id: msg.id, ...failure }));
          return;
        }
      }
      engine.send(raw);
    });
    engine.onMessage((raw) => socket.send(raw));
  });
  await page.addInitScript(
    ({ origin, url, token, ws, language }) => {
      if (location.origin !== origin) return;
      window.__CHAUSAR__ = { url, token, platform: "desktop" };
      window.__TAURI__ = {
        event: {
          listen: async (event, receive) => {
            const name = `test-native-${event}`;
            const deliver = (ev: Event) => receive({ payload: (ev as CustomEvent).detail });
            window.addEventListener(name, deliver);
            return () => window.removeEventListener(name, deliver);
          },
        },
      };
      sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, ws);
      if (!localStorage.getItem("chausar.servers"))
        localStorage.setItem("chausar.servers", JSON.stringify({ servers: [], current: null }));
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, lookedAround: [ws, url] }));
    },
    { origin: desktop, url: app.url, token, ws, language },
  );

  return { calls, writes, outside };
}

async function deliverDesktopLink(page: Page, path: string) {
  await page.evaluate(
    (detail) => window.dispatchEvent(new CustomEvent("test-native-navigate", { detail })),
    path,
  );
}

test("allowed desktop plugin and integration links open review without writes and recover from failures", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Link review studio");
  let failedOnce = false;
  const { calls, writes, outside } = await mountDesktop(page, app, ws, {
    intercept(call) {
      const input = call.input as { kind?: string; id?: string; source?: string } | undefined;
      if (
        !failedOnce &&
        call.op === "market.get" &&
        input?.kind === "mcp" &&
        input.id === "notion" &&
        input.source === "chausar"
      ) {
        failedOnce = true;
        return {
          error: {
            code: "internal",
            message: "Could not read package details.",
            recovery: "Try again.",
          },
        };
      }
      return undefined;
    },
  });

  await page.goto(`${desktop}/files`);
  await expect(page.getByRole("heading", { name: "Files", level: 1 })).toBeVisible();

  // Non-local payloads from the desktop event bridge are ignored.
  await deliverDesktopLink(page, "https://outside.invalid/market?panel=package:plugin/notion");
  await deliverDesktopLink(page, "//outside.invalid/market");
  await expect(page).toHaveURL(`${desktop}/files`);

  // Destination of chausar://plugins/notion, with an injected install flag ignored.
  await deliverDesktopLink(page, "/market?panel=package:plugin/notion&install=1");
  await expect(page).toHaveURL(`${desktop}/market?panel=package:plugin/notion&install=1`);
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByRole("alert")).toContainText("Could not read package details.");
  await expect(panel.getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await panel.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(panel.getByRole("heading", { name: "Notion", exact: true })).toBeVisible();
  await expect(panel).toContainText(
    "Lets agents search your Notion pages and databases, write pages and comment.",
  );
  await expect(panel.getByRole("heading", { name: "What it may do, worst first" })).toBeVisible();
  await expect(panel.getByRole("button", { name: "Install", exact: true })).toBeEnabled();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // Real locally missing plugin and malformed plugin identifier both fail closed.
  const unavailable = panel.getByRole("status").filter({
    hasText: "This exact package is unavailable. Check the marketplace for a current version.",
  });
  await deliverDesktopLink(page, "/market?panel=package:plugin/missing-local-plugin");
  await expect(unavailable).toBeVisible();
  await expect(panel.getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(
    calls.some(
      (c) => c.op === "market.get" && (c.input as { id?: string } | undefined)?.id === "missing-local-plugin",
    ),
  ).toBe(true);

  const callsBeforeMalformed = calls.length;
  await deliverDesktopLink(page, "/market?panel=package:plugin/notion@other");
  await expect(page).toHaveURL(`${desktop}/market?panel=package:plugin/notion@other`);
  await expect(unavailable).toBeVisible();
  await expect(panel.getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
  expect(
    calls
      .slice(callsBeforeMalformed)
      .some((c) => c.op === "market.get" && (c.input as { id?: string } | undefined)?.id === "notion@other"),
  ).toBe(false);

  // Missing integration link shows recoverable alert; allowed integration opens review dialog only.
  await deliverDesktopLink(page, "/market?view=apps&app=missing-local-app");
  const missingAlert = page
    .getByRole("alert")
    .filter({ hasText: "This app is not in the included directory." });
  await expect(missingAlert).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await missingAlert.getByRole("button", { name: "Dismiss", exact: true }).click();
  await expect(missingAlert).toHaveCount(0);
  await expect(page).toHaveURL(`${desktop}/market?view=apps`);
  await expect(page.getByRole("region", { name: "Included services" })).toBeVisible();

  // Destination of chausar://integrations/service-canva.
  await deliverDesktopLink(page, "/market?view=apps&app=service-canva");
  const review = page.getByRole("dialog", { name: "Canva" });
  await expect(review).toBeVisible();
  await expect(review).toContainText("Workspace · Link review studio");
  await expect(review).toContainText("https://mcp.canva.com/mcp");
  await expect(review.getByRole("button", { name: "Add to workspace" })).toBeEnabled();
  await expect(review.getByRole("button", { name: "Sign in", exact: true })).toHaveCount(0);
  await expect(review.getByRole("button", { name: "Check tools", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect(writes).toEqual([]);
  expect(outside).toEqual([]);
  await expect(app.call("market.installed", {}, ws)).resolves.toMatchObject({ items: [] });
  await expect(app.call("mcp.list", {}, ws)).resolves.toEqual([]);
});

test("a linked plugin installs only the reviewed listing after both Install presses", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Link install studio");
  const listing = (await app.call(
    "market.get",
    { kind: "mcp", id: "notion", source: "chausar" },
    ws,
  )) as MarketDetail;
  const { writes, outside } = await mountDesktop(page, app, ws);
  await page.goto(`${desktop}/files`);
  await expect(page.getByRole("heading", { name: "Files", level: 1 })).toBeVisible();

  await deliverDesktopLink(page, "/market?panel=package:plugin/notion");
  const panel = page.getByRole("complementary", { name: "Details" });
  const install = panel.getByRole("button", { name: "Install", exact: true });
  await install.click();
  const review = page.getByRole("dialog", { name: "Install Notion?" });
  await expect(review).toContainText("Installing allows only this, for exactly the files on its page:");
  await review.getByRole("button", { name: "Not now", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(writes).toEqual([]);
  await expect(app.call("mcp.list", {}, ws)).resolves.toEqual([]);

  await install.click();
  await review.getByRole("button", { name: "Install", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Notion is installed" })).toBeVisible();
  // One install of the reviewed files, and no sign in or connection check until it is asked for.
  expect(writes).toEqual([
    {
      op: "market.install",
      input: { kind: "mcp", id: "notion", source: "chausar", content: listing.content, values: {} },
    },
  ]);
  await expect(app.call("mcp.list", {}, ws)).resolves.toMatchObject([{ state: "added" }]);
  expect(outside).toEqual([]);
});

test("public preview desktop link opens package review without installing and fails closed after revocation", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Preview link studio");
  const detail = (await app.call(
    "market.get",
    { kind: "skill", id: "data-audit", source: "chausar" },
    ws,
  )) as MarketDetail;
  expect(detail.content).toBeTruthy();
  const created = (await app.call(
    "market.preview_link_create",
    { kind: "skill", id: "data-audit", source: "chausar", content: detail.content },
    ws,
  )) as MarketPreviewCreated;

  const response = await fetch(app.url + created.path);
  expect(response.status).toBe(200);
  const html = await response.text();
  expect(html).toContain(`href="chausar://market-preview/${created.link.id}"`);
  expect(html).not.toContain(created.path.split("/").pop()!);
  expect(html).not.toContain("Preview link studio");

  const { writes, outside } = await mountDesktop(page, app, ws);
  await page.goto(`${desktop}/files`);
  await expect(page.getByRole("heading", { name: "Files", level: 1 })).toBeVisible();

  // Destination of chausar://market-preview/<id>, with an injected install flag ignored.
  await deliverDesktopLink(page, `/market?panel=package:preview/${created.link.id}&install=1`);
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByRole("heading", { name: "Data audit", exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "Install", exact: true })).toBeEnabled();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await app.call("market.preview_link_revoke", { id: created.link.id }, ws);
  await deliverDesktopLink(page, "/files");
  await expect(page.getByRole("heading", { name: "Files", level: 1 })).toBeVisible();

  await deliverDesktopLink(page, `/market?panel=package:preview/${created.link.id}`);
  await expect(
    panel.getByRole("status").filter({ hasText: "This preview is unavailable. Ask for a new link." }),
  ).toBeVisible();
  await expect(panel.getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect(writes).toEqual([]);
  expect(outside).toEqual([]);
  await expect(app.call("market.installed", {}, ws)).resolves.toMatchObject({ items: [] });
});

test("a paired member cannot review linked plugins or integrations on desktop in Hindi", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("टीम कार्यक्षेत्र");
  const { code } = (await app.call("devices.pair_start", {
    name: "Member desk",
    role: "member",
    workspaces: [ws],
  })) as { code: string };
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Member desk" }),
  });
  expect(paired.ok).toBe(true);
  const { ok } = (await paired.json()) as { ok: { token: string } };

  const { calls, writes, outside } = await mountDesktop(page, app, ws, {
    token: ok.token,
    language: "hi",
  });
  await page.goto(`${desktop}/market`);
  await expect(page.getByRole("heading", { name: "बाज़ार", level: 1 })).toBeVisible();

  await deliverDesktopLink(page, "/market?panel=package:plugin/notion");
  const panel = page.getByRole("complementary", { name: "विवरण" });
  await expect(
    panel.getByRole("status").filter({
      hasText: "पैकेज का यह संस्करण उपलब्ध नहीं है। मौजूदा संस्करण के लिए मार्केटप्लेस देखें।",
    }),
  ).toBeVisible();
  await expect(panel.getByRole("button", { name: "इंस्टॉल करें", exact: true })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(
    calls.some((c) => c.op === "market.get" && (c.input as { id?: string } | undefined)?.id === "notion"),
  ).toBe(false);

  await deliverDesktopLink(page, "/market?view=apps&app=service-canva");
  await expect(
    page.getByRole("main").getByRole("status").filter({ hasText: "इस कार्यक्षेत्र में ऐप की जाँच उपलब्ध नहीं है।" }),
  ).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect(writes).toEqual([]);
  expect(outside).toEqual([]);
});
