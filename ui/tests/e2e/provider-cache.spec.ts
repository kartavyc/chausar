import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test as base, type Page } from "@playwright/test";
import type { Ops, Pairing, Provider, Workspace } from "../../src/contracts";
import { KEYS, StandInAi } from "./ai";
import { startEngine, type World } from "./engine";
import { listenLocal } from "./loopback";
import { caller } from "./seed";

const studio = "Paper studio";
const workshop = "Print workshop";
const press = { id: "provider_cache_press", name: "Anthropic · Press" };
const proofs = { id: "provider_cache_proofs", name: "Anthropic · Proofs" };
const claude = "Claude Code";
const initial = "5 minutes (default)";
const hour = "Request 1 hour";
const omit = "Do not request caching";
const operation = "providers.set_prompt_cache";
const settingsPath = "/settings/ai?show=ai-accounts";

type CacheInput = Ops[typeof operation]["input"];

function seedAccounts(home: string) {
  const db = new DatabaseSync(join(home, "chausar.sqlite"));
  try {
    // The native Anthropic capability is tied to its official address. Seed connected account
    // records without keys so the real engine can expose both accounts without contacting them.
    db.exec("BEGIN IMMEDIATE");
    db.exec("UPDATE providers SET disabled=1 WHERE id <> 'openai'");
    db.exec("UPDATE providers SET state='off' WHERE id='claude'");
    const insert = db.prepare(
      `INSERT INTO providers(id,name,kind,state,setup,connected_at,created_at,updated_at)
       VALUES(?,?,'api','ready',?,?,?,?)`,
    );
    const now = Date.now();
    for (const account of [press, proofs]) {
      const setup = { service: "anthropic", scoped: true, custom: true, client_id: account.id };
      insert.run(account.id, account.name, JSON.stringify(setup), now, now, now);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

const test = base.extend<{ cacheHost: { engine: World; first: string; second: string; ai: StandInAi } }>({
  // oxlint-disable-next-line no-empty-pattern
  cacheHost: async ({}, give) => {
    const bare = mkdtempSync(join(tmpdir(), "chausar-cache-fixture-"));
    const bin = join(bare, "bin");
    mkdirSync(bin);
    const ai = new StandInAi(0);
    const blocked = createServer((_req, res) => res.writeHead(502).end());
    blocked.on("connect", (_req, socket) => socket.end("HTTP/1.1 502 Bad Gateway\r\n\r\n"));
    let engine: World | undefined;
    try {
      const proxy = `http://127.0.0.1:${await listenLocal(blocked, 0)}`;
      await ai.start();
      engine = await startEngine(0, {
        ui: process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname,
        env: {
          HOME: bare,
          PATH: bin,
          SHELL: "/bin/sh",
          CHAUSAR_KEY: "file",
          HTTP_PROXY: proxy,
          HTTPS_PROXY: proxy,
          ALL_PROXY: proxy,
          http_proxy: proxy,
          https_proxy: proxy,
          all_proxy: proxy,
          NO_PROXY: "127.0.0.1",
          no_proxy: "127.0.0.1",
        },
      });
      const first = (
        (await engine.call("workspaces.create", { name: studio, kind: "business" })) as Workspace
      ).id;
      const second = (
        (await engine.call("workspaces.create", { name: workshop, kind: "business" })) as Workspace
      ).id;
      await engine.call("providers.connect", { id: "openai", base_url: ai.url, key: KEYS.good }, first);
      await engine.kill();
      seedAccounts(engine.home);
      await engine.restart();
      for (const ws of [first, second]) {
        for (const { id } of [press, proofs])
          await engine.call("providers.allow_work", { id, allowed: true }, ws);
      }
      await give({ engine, first, second, ai });
    } finally {
      await engine?.kill();
      engine?.stop();
      await ai.stop();
      blocked.closeAllConnections();
      blocked.close();
      rmSync(bare, { recursive: true, force: true });
    }
  },
});

test.describe.configure({ timeout: 60_000 });
test.use({ trace: "off", screenshot: "off", video: "off" });

// A desktop shell connection with a throwaway browser context. The engine serves the real settings UI.
async function openDesktop(page: Page, engine: World, workspace: string, token = engine.token) {
  await page.route(/.*/, (route) =>
    new URL(route.request().url()).origin === engine.url ? route.continue() : route.abort(),
  );
  const host = new URL(engine.url).host;
  await page.routeWebSocket(
    (url) => url.protocol !== "ws:" || url.host !== host,
    (socket) => socket.close(),
  );
  await page.addInitScript(
    ({ url, token, workspace }) => {
      if (location.origin !== url) return;
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      const key = "chausar.window-workspace." + new URL(url).host;
      if (!sessionStorage.getItem(key)) sessionStorage.setItem(key, workspace);
      if (!localStorage.getItem("chausar.prefs"))
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "en", lookedAround: [workspace] }));
    },
    { url: engine.url, token, workspace },
  );
  await page.goto(engine.url + settingsPath);
}

async function details(page: Page, ...names: string[]) {
  for (const name of names) {
    const summary = page.locator("summary").filter({ hasText: " · " + name });
    await expect(summary).toBeVisible();
    await summary.press("Enter");
  }
}

function choice(page: Page, name: string) {
  return page.getByRole("combobox", { name: `Prompt cache for ${name}`, exact: true });
}

async function pick(page: Page, name: string, label: string) {
  await choice(page, name).click();
  await page.getByRole("option", { name: label, exact: true }).click();
}

async function switchWorkspace(page: Page, engine: World, name: string) {
  await page.getByRole("button", { name: /^Workspace: / }).click();
  await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
  await expect(page.getByRole("button", { name: `Workspace: ${name}`, exact: true })).toBeVisible();
  await page.goto(engine.url + settingsPath);
}

async function cacheSetting(call: World["call"], workspace: string) {
  const providers = (await call("providers.list", {}, workspace)) as Provider[];
  return providers.find(({ id }) => id === press.id)?.prompt_cache;
}

test("desktop settings save separate cache choices by workspace and account and retain them after restart", async ({
  cacheHost: { engine, first },
  page,
}) => {
  await openDesktop(page, engine, first);
  await details(page, press.name, proofs.name, claude);
  const selected = choice(page, press.name);
  const other = choice(page, proofs.name);
  const host = choice(page, claude);
  await expect(selected).toHaveText(initial);
  await expect(selected).toHaveAccessibleDescription(/this account in Paper studio/);
  await expect(other).toHaveText(initial);
  await expect(host).toHaveText("Claude Code default");
  await expect(host).toHaveAccessibleDescription(/all workspaces on this host/);

  await pick(page, press.name, hour);
  await expect(selected).toHaveText(hour);
  await expect(other).toHaveText(initial);
  await host.click();
  await expect(page.getByRole("option", { name: omit, exact: true })).toHaveCount(0);
  await page.getByRole("option", { name: hour, exact: true }).click();
  await expect(host).toHaveText(hour);

  await switchWorkspace(page, engine, workshop);
  await details(page, press.name, proofs.name, claude);
  await expect(selected).toHaveText(initial);
  await expect(selected).toHaveAccessibleDescription(/this account in Print workshop/);
  await expect(host).toHaveText(hour);
  await pick(page, press.name, omit);
  await expect(selected).toHaveText(omit);
  await expect(other).toHaveText(initial);

  await engine.kill();
  await engine.restart();
  await page.reload();
  await details(page, press.name, proofs.name, claude);
  await expect(selected).toHaveText(omit);
  await expect(other).toHaveText(initial);
  await expect(host).toHaveText(hour);
  await switchWorkspace(page, engine, studio);
  await details(page, press.name, proofs.name, claude);
  await expect(selected).toHaveText(hour);
  await expect(other).toHaveText(initial);
  await expect(host).toHaveText(hour);
});

test("a stale desktop edit is refused and a paired owner can only read the saved cache choice", async ({
  cacheHost: { engine, first },
  browser,
  page,
  context,
}) => {
  const stale = await context.newPage();
  let pending: { input: CacheInput; workspace: string; send: () => void } | undefined;
  await stale.routeWebSocket(`${engine.url.replace("http:", "ws:")}/rpc`, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(raw.toString());
      if (frame.op === operation && !pending) {
        // Delay the first write while the other window saves. The engine gets the original frame.
        pending = { input: frame.input, workspace: frame.workspace, send: () => server.send(raw) };
      } else server.send(raw);
    });
  });
  await openDesktop(stale, engine, first);
  await openDesktop(page, engine, first);
  await details(page, press.name);
  await details(stale, press.name);
  const before = await cacheSetting(engine.call, first);
  expect(before?.revision).toBeTruthy();
  await expect(choice(stale, press.name)).toHaveText(initial);
  await expect(choice(page, press.name)).toHaveText(initial);
  await pick(stale, press.name, omit);
  await expect
    .poll(() => pending?.input)
    .toEqual({ id: press.id, mode: "no_request", revision: before?.revision });
  expect(pending?.workspace).toBe(first);
  await pick(page, press.name, hour);
  await expect(choice(page, press.name)).toHaveText(hour);
  pending?.send();
  const conflict = stale.getByText(
    "Prompt cache settings changed. Review the current setting and try again.",
  );
  await expect(conflict).toBeVisible();
  await expect(choice(stale, press.name)).toHaveText(hour);
  await pick(stale, press.name, omit);
  await expect(conflict).toBeHidden();
  await expect(choice(stale, press.name)).toHaveText(omit);

  const { code } = (await engine.call("devices.pair_start", { role: "owner" }, first)) as Pairing;
  const pairing = await fetch(engine.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Fictional paired desktop" }),
  });
  expect(pairing.ok).toBe(true);
  const {
    ok: { token },
  } = (await pairing.json()) as { ok: { token: string } };
  const paired = await browser.newPage();
  try {
    await openDesktop(paired, engine, first, token);
    await details(paired, press.name, "OpenAI");
    await expect(paired.getByText(`Prompt cache for ${press.name} · ${omit}`, { exact: true })).toBeVisible();
    await expect(choice(paired, press.name)).toHaveCount(0);
    await expect(paired.getByRole("combobox", { name: "Summary timing for OpenAI" })).toHaveCount(0);
    expect(await cacheSetting(caller(engine.url, token), first)).toEqual({
      kind: "anthropic_api",
      mode: "no_request",
    });

    const saved = await cacheSetting(engine.call, first);
    expect(saved?.revision).toBeTruthy();
    const refused = await paired.request.post(`${engine.url}/api/op/${operation}`, {
      headers: { authorization: `Bearer ${token}`, "x-chausar-workspace": first },
      data: { id: press.id, mode: "one_hour", revision: saved?.revision },
    });
    expect(refused.status()).toBe(403);
    expect(await refused.json()).toMatchObject({ error: { code: "denied" } });
    expect(await cacheSetting(engine.call, first)).toEqual(saved);
  } finally {
    await paired.close();
  }
});

for (const hindi of [false, true]) {
  test(`summary size follows only the reviewed account and can rejoin the workspace in ${hindi ? "Hindi" : "English"}`, async ({
    cacheHost: { engine, first, second, ai },
    page,
  }) => {
    // Unlike the cache-only fixtures, both accounts must actually be able to answer.
    const connect = (name: string) =>
      engine.call(
        "providers.add",
        {
          name,
          base_url: ai.url,
          protocol: "responses",
          key: KEYS.good,
          manual_model: ai.models[0],
        },
        first,
      ) as Promise<Provider>;
    const design = await connect("Design");
    const printing = await connect("Printing");
    await engine.call("providers.allow_work", { id: design.id, allowed: true }, second);
    ai.asked = [];
    if (hindi) {
      await page.addInitScript((workspace) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", lookedAround: [workspace] }));
      }, first);
    }
    await openDesktop(page, engine, first);
    await details(page, design.name, printing.name);
    const timing = (name: string) =>
      page.getByRole("combobox", {
        name: hindi ? `${name} के लिए सार कब बनाएँ` : `Summary timing for ${name}`,
        exact: true,
      });
    const get = (workspace: string) =>
      engine.call("conversations.context_policy", { provider_id: design.id }, workspace);
    const selected = timing(design.name);
    const other = timing(printing.name);
    const standard = hindi ? "कार्यस्थान की डिफ़ॉल्ट सेटिंग · सामान्य" : "Workspace default · Standard";
    const later = hindi ? "कार्यस्थान की डिफ़ॉल्ट सेटिंग · बाद में" : "Workspace default · Later";
    const early = hindi ? "पहले" : "Earlier";
    await expect(selected).toHaveText(standard);
    await expect(other).toHaveText(standard);
    await selected.click();
    await page.getByRole("option", { name: /^Earlier|^पहले/ }).click();
    await expect(selected).toHaveText(early);
    await expect(page.getByText(/65%.*24,000/)).toBeVisible();
    await expect(other).toHaveText(standard);
    expect(await get(first)).toMatchObject({ scope: "provider", history_tokens: 24000 });
    expect(await get(second)).toMatchObject({ scope: "inherited", history_tokens: 36000 });
    await engine.kill();
    await engine.restart();
    await page.reload();
    await details(page, design.name, printing.name);
    await expect(selected).toHaveText(early);
    await engine.call("conversations.set_context_policy", { previous: "standard", timing: "later" }, first);
    await expect(other).toHaveText(later);
    await expect(selected).toHaveText(early);
    await selected.click();
    await page.getByRole("option", { name: later, exact: true }).click();
    await expect(selected).toHaveText(later);
    await page.reload();
    await details(page, design.name, printing.name);
    await expect(selected).toHaveText(later);
    expect(await get(first)).toMatchObject({ scope: "inherited", history_tokens: 39000 });
    await selected.click();
    await page.getByRole("option", { name: /^Earlier|^पहले/ }).click();
    await expect(selected).toHaveText(early);
    await engine.call("providers.allow_work", { id: design.id, allowed: false }, first);
    await expect(selected).toHaveCount(0);
    await expect(other).toHaveText(later);
    await engine.call("providers.allow_work", { id: design.id, allowed: true }, first);
    await expect(selected).toHaveText(later);
    expect(await get(first)).toMatchObject({ scope: "inherited" });
    expect(ai.asked).toEqual([]);
  });
}
