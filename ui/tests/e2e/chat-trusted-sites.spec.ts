import { realpathSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { BrowserContext, Page } from "@playwright/test";
import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, test, KEYS, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";

const site = "https://notes.example";
const otherSite = "https://other.example";
const brief = site + "/brief?fixture=private#part";
const followup = site + "/followup";
const reviewTitle = "Open link from chat?";
const settings = "/settings/privacy";

declare global {
  interface Window {
    chatLinkOpens: [string, string, string][];
  }
}

async function interceptLinks(context: BrowserContext, engine: string | string[]) {
  const external: string[] = [];
  const origins = typeof engine === "string" ? [engine] : engine;
  await context.route("**/*", async (route) => {
    const url = route.request().url();
    if (origins.includes(new URL(url).origin)) await route.continue();
    else {
      external.push(url);
      await route.abort();
    }
  });
  await context.addInitScript(() => {
    window.chatLinkOpens = [];
    window.open = (url, target, features) => {
      window.chatLinkOpens.push([String(url), String(target), String(features)]);
      return null;
    };
  });
  return external;
}

const opens = (page: Page) => page.evaluate(() => window.chatLinkOpens);
const opening = (href: string) => [href, "_blank", "noopener,noreferrer"];
const review = (page: Page) => page.getByRole("dialog", { name: reviewTitle });
const link = (page: Page, label: string, origin: string) =>
  page.getByRole("log").getByRole("button", { name: `${label} (${origin})`, exact: true });

async function chatWithLinks(app: Stage, workspace: string, text: string) {
  const agent = (await app.call("agents.lead", {}, workspace)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Reading list", kind: "group", agent_ids: [agent.id] },
    workspace,
  )) as Conversation;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    const now = Date.now();
    const id = "msg_links_" + chat.id;
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    db.prepare(
      `INSERT INTO messages(id, workspace_id, conversation_id, sender, agent_id, state, text, created_at, updated_at)
       VALUES (?, ?, ?, 'agent', ?, 'complete', ?, ?, ?)`,
    ).run(id, workspace, chat.id, agent.id, text, now, now);
    db.prepare("INSERT INTO message_parts(message_id, idx, body) VALUES (?,0,?)").run(
      id,
      JSON.stringify({ type: "text", text }),
    );
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return "/chat/" + chat.id;
}

test("reviews links before opening, remembers only the chosen origin, and revokes in another tab", async ({
  app,
  page,
  context,
}) => {
  const external = await interceptLinks(context, app.url);
  const workspace = await app.workspace("Studio reading");
  const chat = await chatWithLinks(
    app,
    workspace,
    `[Brief](${brief}) · [Follow-up](${followup}) · [Other](${otherSite}) · [Subdomain](https://docs.notes.example) · [Privacy settings](/settings/privacy)`,
  );
  await app.open(page, chat, workspace);
  const first = link(page, "Brief", site);
  await expect(first).toBeVisible();
  await expect(page.getByRole("button", { name: /4 links not checked/ })).toBeVisible();
  await first.click({ button: "middle" });
  expect(await opens(page)).toEqual([]);
  await first.press("Enter");
  await expect(review(page)).toContainText(brief);
  await expect(review(page).getByRole("button", { name: "Cancel", exact: true })).toBeFocused();
  expect(await opens(page)).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(first).toBeFocused();
  await first.click();
  await review(page).getByRole("button", { name: "Open once", exact: true }).click();
  expect(await opens(page)).toEqual([opening(brief)]);
  await first.click();
  await review(page).getByRole("button", { name: "Trust and open" }).click();
  expect(await opens(page)).toEqual([opening(brief), opening(brief)]);

  await page.reload();
  await link(page, "Follow-up", site).click();
  await expect(review(page)).toBeHidden();
  expect(await opens(page)).toEqual([opening(followup)]);
  for (const [label, origin] of [
    ["Other", otherSite],
    ["Subdomain", "https://docs.notes.example"],
  ]) {
    await link(page, label!, origin!).click();
    await expect(review(page)).toContainText(origin!);
    await page.keyboard.press("Escape");
  }
  expect(await opens(page)).toEqual([opening(followup)]);

  const prefs = await context.newPage();
  await app.open(prefs, settings, workspace);
  const list = prefs.getByRole("region", { name: "Trusted chat sites" });
  await expect(list.getByRole("listitem")).toHaveCount(1);
  await expect(list).not.toContainText("fixture=private");
  await list.getByRole("button", { name: "Remove trust for " + site }).press("Enter");
  await expect(list).toContainText("No trusted chat sites.");
  expect(await opens(prefs)).toEqual([]);
  await first.click();
  await expect(review(page)).toBeVisible();
  expect(await opens(page)).toEqual([opening(followup)]);
  await page.keyboard.press("Escape");
  await page.getByRole("log").getByRole("button", { name: "Privacy settings", exact: true }).click();
  await expect(page).toHaveURL(app.url + settings);
  await expect(page.getByRole("region", { name: "Trusted chat sites" })).toBeVisible();
  expect(await opens(page)).toEqual([opening(followup)]);
  expect(external).toEqual([]);
});

test("trust stays with the same workspace and login, even in one browser profile", async ({
  app,
  page,
  context,
}) => {
  const external = await interceptLinks(context, app.url);
  const studio = await app.workspace("First studio");
  const other = await app.workspace("Second studio");
  const text = `[Brief](${brief})`;
  const chat = await chatWithLinks(app, studio, text);
  const otherChat = await chatWithLinks(app, other, text);
  await app.open(page, chat, studio);
  await link(page, "Brief", site).click();
  await review(page).getByRole("button", { name: "Trust and open" }).click();
  expect(await opens(page)).toEqual([opening(brief)]);

  const second = await context.newPage();
  await app.open(second, otherChat, other);
  await link(second, "Brief", site).click();
  await expect(review(second)).toBeVisible();
  expect(await opens(second)).toEqual([]);
  await second.close();

  const { code } = (await app.call("devices.pair_start", {
    name: "Studio reader",
    role: "viewer",
    workspaces: [studio],
  })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Studio reader" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + settings);
  await expect(page.getByRole("region", { name: "Trusted chat sites" })).toContainText(
    "No trusted chat sites.",
  );
  await page.goto(app.url + chat);
  await link(page, "Brief", site).click();
  await expect(review(page)).toBeVisible();
  expect(await opens(page)).toEqual([]);
  expect(external).toEqual([]);
});

test("the desktop can remove a trusted site after its engine restarts on a fallback port", async ({
  fresh: app,
  page,
  context,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const workspace = await app.workspace("Restart reading");
  const chat = await chatWithLinks(app, workspace, `[Brief](${brief})`);
  const desktop = "http://tauri.localhost";
  const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
  const original = app.url;
  const allowed = [desktop, original];
  const external = await interceptLinks(context, allowed);
  await context.route(`${desktop}/**`, async (route) => {
    const path = new URL(route.request().url()).pathname;
    await route.fulfill({ path: join(ui, /\.\w+$/.test(path) ? path : "index.html") });
  });
  await context.grantPermissions(["local-network-access"], { origin: desktop });
  const local = {
    url: original,
    token: app.token,
    platform: "desktop",
    chatTrustHome: [...Buffer.from(realpathSync(app.home))],
  };
  // The installed page stays at the same origin. The shell replaces only its engine connection.
  await context.addInitScript(
    ({ local, workspace }) => {
      if (location.origin !== "http://tauri.localhost") return;
      const moved = sessionStorage.getItem("chausar.link");
      const host: typeof local = moved ? JSON.parse(moved) : local;
      window.__CHAUSAR__ = host;
      sessionStorage.setItem("chausar.window-workspace." + new URL(host.url).host, workspace);
    },
    { local, workspace },
  );
  const prefs = await context.newPage();
  const list = prefs.getByRole("region", { name: "Trusted chat sites" });
  await page.goto(desktop + chat);
  await link(page, "Brief", site).click();
  await review(page).getByRole("button", { name: "Trust and open" }).click();
  await prefs.goto(desktop + settings);
  const remove = list.getByRole("button", { name: "Remove trust for " + site });
  await expect(remove).toBeVisible();

  await app.kill();
  const firstPort = Number(new URL(original).port);
  const blocker = createServer((_, response) => response.writeHead(503).end());
  await listenLocal(blocker, firstPort);
  const move = async () => {
    for (const tab of [page, prefs]) {
      await tab.evaluate((connection) => sessionStorage.setItem("chausar.link", JSON.stringify(connection)), {
        ...local,
        url: app.url,
      });
      await tab.reload();
    }
  };
  try {
    await app.restart(0);
    expect(app.url).not.toBe(original);
    allowed.push(app.url);
    await move();
    await expect(remove).toBeVisible();
    await link(page, "Brief", site).click();
    expect(await opens(page)).toEqual([opening(brief)]);

    await remove.click();
    await expect(list).toContainText("No trusted chat sites.");
    await link(page, "Brief", site).click();
    await expect(review(page)).toBeVisible();
    expect(await opens(page)).toEqual([opening(brief)]);
  } finally {
    await new Promise<void>((done) => blocker.close(() => done()));
  }

  await app.kill();
  await app.restart(firstPort);
  await move();
  await expect(list).toContainText("No trusted chat sites.");
  await link(page, "Brief", site).click();
  await expect(review(page)).toBeVisible();
  expect(await opens(page)).toEqual([]);
  expect(external).toEqual([]);
});

test("blocks unsafe destinations and keeps alternate ports, HTTP, and IDNs reviewable in Hindi", async ({
  app,
  page,
  context,
}) => {
  const external = await interceptLinks(context, app.url);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const workspace = await app.workspace("Studio safety");
  const idn = new URL("https://नोट.example").origin;
  const entries = [
    "[Script](javascript:alert%281%29)",
    "[File](file:///tmp/fixture)",
    "[Private](https://0x7f000001/)",
    "[Workspace](https://desk.local/)",
    "[Internal](/api/example)",
    "[Ambiguous](//notes.example/)",
    "[Credentials](https://fixture-reader:embedded@other.example/)",
    `[Custom port](${site}:8443/)`,
    "[Unencrypted](http://notes.example/)",
    "[International](https://नोट.example/item)",
  ];
  const chat = await chatWithLinks(app, workspace, entries.join("\n\n"));
  await app.open(page, chat, workspace);
  for (const label of ["Script", "File", "Private", "Workspace", "Internal", "Ambiguous", "Credentials"]) {
    await expect(
      page.getByRole("log").getByText(label + " (लिंक रोक दिया गया)", { exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("log").getByRole("link", { name: label, exact: true })).toHaveCount(0);
  }
  const dialog = page.getByRole("dialog", { name: "चैट का लिंक खोलें?" });
  for (const [label, origin, message] of [
    ["Custom port", site + ":8443", "अलग पोर्ट"],
    ["Unencrypted", "http://notes.example", "बिना एन्क्रिप्शन"],
    ["International", idn, "अंतरराष्ट्रीय अक्षर"],
  ]) {
    await link(page, label!, origin!).click();
    await expect(dialog).toContainText(message!);
    await expect(dialog).toContainText(origin!);
    await expect(dialog.getByRole("button", { name: "भरोसा करें और खोलें" })).toHaveCount(0);
    await page.keyboard.press("Escape");
  }
  expect(await opens(page)).toEqual([]);
  expect(external).toEqual([]);
});
