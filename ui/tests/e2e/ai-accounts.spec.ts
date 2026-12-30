import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { createServer } from "node:http";
import { once } from "node:events";
import type { AddressInfo } from "node:net";
import type { Provider } from "../../src/contracts";
import { expect, test, KEYS } from "./fixtures";

// Intentionally no model discovery. A working gateway may only allow completion requests.
async function gateway() {
  const asked: string[] = [];
  const fixture = createServer(async (request, out) => {
    if (request.method !== "POST" || request.url !== "/v1/chat/completions") {
      out.writeHead(404).end();
      return;
    }
    let body = "";
    for await (const part of request) body += part;
    const { model } = JSON.parse(body);
    asked.push(model);
    if (model !== "studio/chat:7b" || request.headers.authorization !== "Bearer synthetic-server-key") {
      out
        .writeHead(401, { "content-type": "application/json" })
        .end(JSON.stringify({ error: { message: "Invalid key" } }));
      return;
    }
    const reply = {
      model,
      choices: [
        { index: 0, delta: { role: "assistant", content: "Reply from the studio" }, finish_reason: "stop" },
      ],
    };
    out
      .writeHead(200, { "content-type": "text/event-stream" })
      .end("data: " + JSON.stringify(reply) + "\n\ndata: [DONE]\n\n");
  });
  fixture.listen(0, "127.0.0.1");
  await once(fixture, "listening");
  const port = (fixture.address() as AddressInfo).port;
  return {
    url: "http://127.0.0.1:" + port + "/v1",
    asked,
    close: () => {
      fixture.close();
      fixture.closeAllConnections();
    },
  };
}
test("plan windows are compared without guessing stale or unreported usage or changing the chat", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Plan comparison");
  const server = await gateway();
  try {
    const add = async (name: string) =>
      app.call(
        "providers.add",
        { name, base_url: server.url, key: "synthetic-server-key", manual_model: "studio/chat:7b" },
        ws,
      ) as Promise<Provider>;
    const visible = await add("Editorial desk");
    const hidden = await add("Do not show this account");
    await app.call("providers.allow_work", { id: hidden.id, allowed: false }, ws);
    await app.call("providers.allow_work", { id: visible.id, allowed: true }, ws);
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    const now = Date.now();
    try {
      db.exec("PRAGMA busy_timeout=4000");
      db.prepare("UPDATE providers SET limits = ?, checked_at=? WHERE id = ?").run(
        JSON.stringify([
          { name: "5 hours", used_percent: 63, window_minutes: 300, resets_at: now + 3600000 },
          { name: "Weekly", used_percent: 81, window_minutes: 10080, resets_at: now + 3 * 86400000 },
          { name: "Old plan", used_percent: 99, resets_at: now - 5000 },
        ]),
        now,
        visible.id,
      );
    } finally {
      db.close();
    }
    const calls = server.asked.length;
    await app.open(page, "/chat/new", ws);
    const choose = page.getByRole("button", { name: /AI for this chat$/ });
    await choose.click();
    const dialog = page.getByRole("dialog", { name: "AI for this chat" });
    await dialog.getByRole("button", { name: /Compare plan limits/ }).click();
    const rows = dialog.getByRole("list", { name: "Account usage" });
    await expect(rows).toContainText("5 hours · 37% left");
    await expect(rows).toContainText("Weekly · 19% left");
    await expect(rows).toContainText("reset time has passed");
    await expect(rows).not.toContainText("1% left");
    await expect(rows).not.toContainText("Do not show this account");
    await expect(rows).toContainText("Usage not reported");
    await page.screenshot({ path: info.outputPath("limits.png"), animations: "disabled" });
    await rows.getByRole("button", { name: "Choose Editorial desk for this chat" }).click();
    await expect(dialog.getByRole("combobox", { name: "AI", exact: true })).toContainText("Editorial desk");
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(choose).not.toContainText("Editorial desk");
    expect(server.asked).toHaveLength(calls);
  } finally {
    server.close();
  }
});

test("a compatible server without a model list goes from settings into a real chat", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio");
  const server = await gateway();
  try {
    await app.open(page, "/settings/ai", ws);
    await page.getByRole("button", { name: "Add your own" }).click();
    const dialog = page.getByRole("dialog", { name: "Add your own AI" });
    await expect(dialog).toBeVisible();
    await dialog.getByLabel("Name", { exact: true }).fill("Studio gateway");
    await dialog.getByLabel("Address").fill(server.url + "/first");
    await dialog.getByLabel("Key").fill("synthetic-old-key");
    await dialog.getByLabel("Address").fill(server.url);
    await expect(dialog.getByLabel("Key")).toHaveValue("");
    await dialog.getByLabel("Model ID").fill("studio/chat:7b");
    await dialog.getByLabel("Key").fill("synthetic-server-key");
    await expect(dialog).toContainText("Only Studio can use");
    await page.screenshot({ path: info.outputPath("add.png"), animations: "disabled" });
    await dialog.getByRole("button", { name: "Add and test" }).click();
    await expect(dialog).toBeHidden();
    // Multiple accounts can offer the same model. Verify the name, price
    // notice and switch on the account that was just created.
    const studio = page.getByRole("listitem").filter({
      has: page.getByRole("button", { name: "More for Studio gateway", exact: true }),
    });
    await expect(studio).toHaveCount(1);
    await expect(studio.getByText("Model set by you · studio/chat:7b", { exact: true })).toBeVisible();
    await expect(studio.getByText(/Processing and charges/)).toBeVisible();
    const permission = studio.getByRole("switch", { name: /Allow Studio gateway/ });
    await expect(permission).toBeChecked();
    await permission.click();
    await expect(permission).not.toBeChecked();
    const list = async () => (await app.call("providers.list", {}, ws)) as Provider[];
    await expect
      .poll(async () => (await list()).find((x) => x.name === "Studio gateway")?.works_here)
      .toBe(false);
    await permission.click();
    await expect(permission).toBeChecked();
    expect((await list()).find((x) => x.id === "openai")?.default).toBe(true);
    await page.goto(app.url + "/chat/new");
    await page.getByRole("button", { name: /AI for this chat$/ }).click();
    const chat = page.getByRole("dialog", { name: "AI for this chat" });
    await chat.getByRole("combobox", { name: "AI", exact: true }).click();
    await page.getByRole("option", { name: "Studio gateway" }).click();
    await chat.getByRole("combobox", { name: "Model", exact: true }).click();
    await page.getByRole("option", { name: "studio/chat:7b" }).click();
    await page.screenshot({ path: info.outputPath("pick.png"), animations: "disabled" });
    await chat.getByRole("button", { name: "Use for this chat" }).click();
    const box = page.getByRole("textbox", { name: /Message Chausar/ });
    await box.fill("Which studio is ready?");
    await box.press("Enter");
    await expect(page.getByRole("article", { name: "Chausar said" })).toContainText("Reply from the studio");
    expect(server.asked).toEqual(["studio/chat:7b", "studio/chat:7b"]);
  } finally {
    server.close();
  }
});

test("a named account displays its scope and changing services clears the key before sending anything", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Shared office");
  await app.open(page, "/settings/ai", ws);
  await page.setViewportSize({ width: 390, height: 760 });
  await page.getByRole("button", { name: "Add account" }).click();
  const d = page.getByRole("dialog", { name: "Add account" });
  await expect(d).toContainText("Only Shared office can use");
  await d.getByLabel("Account label").fill("Design");
  const key = d.getByLabel("Key", { exact: true });
  await key.fill("invalid key with spaces");
  await d.getByRole("combobox", { name: "AI service" }).click();
  await page.getByRole("option", { name: "Anthropic" }).click();
  await expect(key).toHaveValue("");
  await page.screenshot({ path: info.outputPath("account.png"), animations: "disabled" });
  expect(await d.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await expect(d.getByRole("button", { name: "Add and test" })).toBeDisabled();
  await d.getByRole("button", { name: "Cancel" }).click();
});

test("an owner orders shared backups, can cancel changes and protects a single agent from switching", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Shared design");
  const server = await gateway();
  try {
    const connect = async (name: string) =>
      app.call(
        "providers.add",
        { name, base_url: server.url, key: "synthetic-server-key", manual_model: "studio/chat:7b" },
        ws,
      ) as Promise<Provider>;
    const a = await connect("Design");
    const b = await connect("Studio");
    await app.call(
      "providers.set_fallback",
      { providers: [{ id: a.id, model: a.manual_model }, { id: b.id }] },
      ws,
    );
    const saved = async () =>
      (await app.call("providers.choices", {}, ws)) as {
        fallback: { provider_id: string; model?: string }[];
      };
    const order = async () => (await saved()).fallback.map((c) => c.provider_id);
    await app.open(page, "/settings/ai", ws);
    await page.setViewportSize({ width: 390, height: 810 });
    await page.getByText("Whose account and limits apply?").click();
    await expect(page.getByRole("link", { name: "Gemini API" })).toHaveAttribute(
      "href",
      "https://ai.google.dev/gemini-api/terms",
    );
    const edit = page.getByRole("button", { name: "Edit backups" });
    await edit.click();
    const dialog = page.getByRole("dialog", { name: "Backup accounts" });
    await dialog.getByRole("button", { name: "Move Studio up" }).click();
    await page.screenshot({ path: info.outputPath("backup.png"), animations: "disabled" });
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await dialog.getByRole("button", { name: "Cancel" }).click();
    expect(await order()).toEqual([a.id, b.id]);
    await edit.click();
    await dialog.getByRole("button", { name: "Move Studio up" }).click();
    await dialog.getByRole("button", { name: "Save backups" }).click();
    await expect.poll(order).toEqual([b.id, a.id]);
    expect((await saved()).fallback[1]?.model).toBe(a.manual_model);
    const helper = (await app.call("agents.create", { name: "Aria" }, ws)) as { id: string };
    await page.goto(app.url + "/agents/" + helper.id + "?tab=details");
    await expect(page.getByText(/Available backups in order/)).toContainText("Studio → Design");
    const pin = page.getByRole("switch", { name: "Never switch accounts automatically" });
    await pin.click();
    await expect(pin).toBeChecked();
    await page.reload();
    await expect(pin).toBeChecked();
    const room = (await app.call("conversations.create", { agent_ids: [helper.id] }, ws)) as { id: string };
    await page.goto(app.url + "/chat/" + room.id);
    await page.getByRole("button", { name: /AI for this chat$/ }).click();
    await expect(page.getByText("Aria will not switch accounts automatically.")).toBeVisible();
    expect(server.asked).toHaveLength(2);
  } finally {
    server.close();
  }
});

test("a full Codex plan warns before sending and a stale check withdraws the warning", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Plan credits");
  const now = Date.now();
  const db = new DatabaseSync(join(fresh.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    const limits = [
      {
        name: "5 hours",
        used_percent: 100,
        window_minutes: 300,
        resets_at: now + 3600000,
        credits_available: true,
      },
    ];
    // Keep this account synthetic. Both usage and the last successful plan check
    // belong to this isolated engine. No system provider is launched.
    db.prepare(
      "UPDATE providers SET state='ready', disabled=0, connected_at=?, checked_at=?, limits=? WHERE id='codex'",
    ).run(now, now, JSON.stringify(limits));
    db.prepare(
      "INSERT OR REPLACE INTO settings(key,value,updated_at) VALUES ('account:review-plan:codex','true',?)",
    ).run(now);
    await fresh.call("providers.set_default", { id: "codex" }, ws);
    fresh.ai.asked = [];
    await fresh.open(page, "/chat/new", ws);
    const warning = page.getByText("May use credits", { exact: true });
    await expect(warning).toBeVisible();
    const choose = page.getByRole("button", { name: /AI for this chat$/ });
    await choose.click();
    const dialog = page.getByRole("dialog", { name: "AI for this chat" });
    const compare = dialog.getByRole("button", { name: /Compare plan limits/ });
    if ((await compare.getAttribute("aria-expanded")) === "false") await compare.click();
    await expect(dialog).toContainText("New replies may use your credits.");
    db.exec("DELETE FROM settings WHERE key='account:review-plan:codex'");
    await page.reload();
    await expect(choose).toContainText("Codex");
    await expect(warning).toHaveCount(0);
    expect(fresh.ai.asked).toEqual([]);
  } finally {
    db.close();
  }
});

for (const language of ["en", "hi"] as const) {
  test(`the account guide explains who can use an AI plan before a key is entered (${language})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Paper shop");
    await page.setViewportSize({ width: 360, height: 780 });
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    }, language);
    await app.open(page, "/settings/ai", ws);
    const label = language === "hi" ? "किसके खाते और सीमाएँ लागू होंगी?" : "Whose account and limits apply?";
    const guide = page.locator("details").filter({ has: page.getByText(label, { exact: true }) });
    await expect(guide).not.toHaveAttribute("open", "");
    await guide.getByText(label, { exact: true }).click();
    await expect(guide).toContainText(
      language === "hi" ? "अपना निजी खाता साझा न करें" : "Keep personal logins private",
    );
    await expect(guide).toContainText(language === "hi" ? "बिल अलग" : "its own bill");
    for (const [name, link] of [
      ["Codex", "https://developers.openai.com/codex/auth/"],
      ["Claude Code", "https://code.claude.com/docs/en/legal-and-compliance"],
      ["OpenCode Go", "https://opencode.ai/docs/console/go/"],
    ] as const) {
      const rule = guide.getByRole("link", { name, exact: true });
      await expect(rule).toHaveAttribute("href", link);
      await expect(rule).toHaveAttribute("rel", "noreferrer");
    }
    expect(await guide.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  });
}
