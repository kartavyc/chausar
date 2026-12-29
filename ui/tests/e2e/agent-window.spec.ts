import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import { test, expect, type Stage } from "./fixtures";

// The real pages, storage, events, permissions and engine stay intact.
// Only the shell's native window activation is simulated.
async function desktop(page: Page, app: Pick<Stage, "token" | "url">, workspace: string) {
  await page.context().addInitScript(
    ({ url, token, workspace }) => {
      const query = new URLSearchParams(location.search);
      const key = query.get("fixtureWindow");
      const label = key ? "compact-" + key : query.has("compact") ? "compact" : "main";
      sessionStorage.setItem(
        "chausar.window-workspace." + new URL(url).host,
        query.get("fixtureWorkspace") ?? workspace,
      );
      const events = new Map<string, Set<() => void>>();
      const channel = new BroadcastChannel("test-window");
      const fire = (event: string) => events.get(event)?.forEach((fn) => fn());
      channel.onmessage = (e) => {
        if (e.data === label) fire("dock-shown");
      };
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label }) },
          core: {
            invoke: async (name: string, args: { action: string; key?: string }) => {
              if (name !== "agent_dock") return;
              if (args.action === "open" && args.key) {
                sessionStorage.setItem("fixture.open", args.key);
                channel.postMessage("compact-" + args.key);
              }
              if (args.action === "close") sessionStorage.setItem("fixture.closed", label);
              if (args.action === "hide") fire("dock-hidden");
            },
          },
          event: {
            listen: async (name: string, cb: () => void, options?: { target?: string }) => {
              if (options?.target && options.target !== label) return () => {};
              const listeners = events.get(name) ?? new Set();
              listeners.add(cb);
              events.set(name, listeners);
              return () => listeners.delete(cb);
            },
          },
        },
      });
    },
    { url: app.url, token: app.token, workspace },
  );
}
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const editor = (page: Page) => page.locator("textarea[data-message]");
async function openChat(page: Page, agentName?: string) {
  await page.evaluate(() => sessionStorage.removeItem("fixture.open"));
  await button(page, agentName ? "Arrange " + agentName : "More for this conversation").click();
  await page.getByRole("menuitem", { name: "Open in agent window" }).click();
  await expect
    .poll(() => page.evaluate(() => sessionStorage.getItem("fixture.open")))
    .toMatch(/^[a-f0-9]{64}$/);
  return page.evaluate(() => sessionStorage.getItem("fixture.open")!);
}
async function loadAgent(page: Page, dock: Page, workspace?: string) {
  const key = await page.evaluate(() => sessionStorage.getItem("fixture.open")!);
  const query = new URLSearchParams({ compact: "1", fixtureWindow: key });
  if (workspace) query.set("fixtureWorkspace", workspace);
  await dock.goto(new URL("/?" + query, page.url()).href);
}
async function agent(app: Stage, ws: string, name: string) {
  return ((await app.call("agents.create", { name }, ws)) as { id: string }).id;
}
async function chat(app: Stage, ws: string, agent: string, title: string) {
  return ((await app.call("conversations.create", { agent_ids: [agent], title }, ws)) as { id: string }).id;
}

test("independent agent windows keep one draft writer, sync with the desk and reopen the right chat", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Pine studio");
  const ira = await agent(app, ws, "Ira");
  const dev = await agent(app, ws, "Dev");
  const current = await chat(app, ws, ira, "Interview shortlist");
  const earlier = await chat(app, ws, ira, "Earlier enquiry");
  const separate = await chat(app, ws, dev, "Lesson plan");
  await desktop(page, app, ws);
  await page.goto(app.url + "/chat/" + current);
  await editor(page).fill("Please check the short list");
  await editor(page).dispatchEvent("keydown", { code: "KeyS", key: "Ы", altKey: true, shiftKey: true });
  await expect(page).toHaveURL(app.url + "/chat/" + current);
  const chooser = page.waitForEvent("filechooser");
  await button(page, "Attach files").click();
  await (
    await chooser
  ).setFiles({ name: "brief.txt", mimeType: "text/plain", buffer: Buffer.from("Fixture") });
  await expect(button(page, "Remove brief.txt")).toBeVisible();
  await expect(button(page, "Send")).not.toHaveAttribute("aria-disabled", "true");
  const firstKey = await openChat(page);
  const dock = await page.context().newPage();
  await dock.setViewportSize({ width: 370, height: 570 });
  await loadAgent(page, dock);
  await expect(dock.getByRole("heading", { level: 1, name: "Ira", exact: true })).toBeVisible();
  await expect(editor(dock)).toHaveCount(0);
  await button(dock, "Continue writing here").click();
  await expect(editor(dock)).toHaveValue("Please check the short list");
  await expect(button(dock, "Remove brief.txt")).toBeVisible();
  await expect(editor(page)).toHaveCount(0);
  await editor(dock).fill("Reviewed in the dock");
  await dock.screenshot({ path: info.outputPath("writer.png") });
  await dock.getByRole("button", { name: /Switch chat/ }).click();
  await dock.getByText("Earlier enquiry", { exact: true }).click();
  await expect(editor(dock)).toHaveValue("");
  await editor(dock).fill("Earlier draft");
  await expect(editor(page)).toHaveValue("Reviewed in the dock");
  await page.goto(app.url + "/chat/" + separate);
  const secondKey = await openChat(page);
  expect(secondKey).not.toBe(firstKey);
  const second = await page.context().newPage();
  await loadAgent(page, second);
  await expect(second.getByRole("heading", { level: 1, name: "Dev", exact: true })).toBeVisible();
  await expect(button(second, "Choose an agent")).toHaveCount(0);
  await button(second, "Continue writing here").click();
  await editor(second).fill("A task for Dev");
  await expect(editor(dock)).toHaveValue("Earlier draft");
  await expect(dock.getByRole("heading", { level: 1, name: "Ira", exact: true })).toBeVisible();
  await page.goto(app.url + "/chat/" + current);
  await expect(editor(page)).toHaveValue("Reviewed in the dock");
  await button(page, "Send").click();
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  await expect(editor(second)).toHaveValue("A task for Dev");
  expect(await openChat(page)).toBe(firstKey);
  await expect(dock.getByRole("article", { name: "You said" })).toContainText("Reviewed in the dock");
  await expect(dock.getByRole("article", { name: "You said" })).toHaveCount(1);
  await page.goto(app.url + "/chat/" + earlier);
  await expect(editor(page)).toHaveValue("Earlier draft");
  await expect(editor(dock)).toHaveValue("");
  await dock.screenshot({ path: info.outputPath("same-chat.png") });
  await second.reload();
  await expect(editor(second)).toHaveValue("A task for Dev");
  await button(second, "Close agent window").click();
  await expect
    .poll(() => second.evaluate(() => sessionStorage.getItem("fixture.closed")))
    .toBe("compact-" + secondKey);
  await second.close();
  await page.goto(app.url + "/chat/" + separate);
  await expect(editor(page)).toHaveValue("A task for Dev");
  expect(await openChat(page)).toBe(secondKey);
  const relaunched = await page.context().newPage();
  await loadAgent(page, relaunched);
  await button(relaunched, "Continue writing here").click();
  await expect(editor(relaunched)).toHaveValue("A task for Dev");
  await expect(dock.getByRole("heading", { level: 1, name: "Ira", exact: true })).toBeVisible();
  await expect
    .poll(async () => ((await app.call("conversations.list", { agent_id: ira }, ws)) as unknown[]).length)
    .toBe(2);
});

test("the agent menu focuses the same window and shares its new draft with the shortcut dock", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Window drafts");
  await agent(app, ws, "Ria");
  await desktop(page, app, ws);
  await page.goto(app.url + "/agents");
  const key = await openChat(page, "Ria");
  const dedicated = await page.context().newPage();
  await loadAgent(page, dedicated);
  await editor(dedicated).fill("Unsent plan");
  const floating = await page.context().newPage();
  await floating.goto(app.url + "/?compact=1");
  await floating.getByRole("button", { name: /^Ria/ }).click();
  await button(floating, "Continue writing here").click();
  await expect(editor(floating)).toHaveValue("Unsent plan");
  await expect(editor(dedicated)).toHaveCount(0);
  await editor(floating).fill("Still a draft");
  expect(await openChat(page, "Ria")).toBe(key);
  await button(dedicated, "Continue writing here").click();
  await expect(editor(dedicated)).toHaveValue("Still a draft");
  await expect(editor(floating)).toHaveCount(0);
  await button(floating, "Hide agent dock").click();
  await expect(floating.getByRole("button", { name: /^Ria/ })).toBeVisible();
  await expect(editor(dedicated)).toHaveValue("Still a draft");
});

test("direct handoffs cannot expose another workspace or an agent replaced by a group", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Private office");
  const other = await app.workspace("Shared office");
  const ivy = await agent(app, ws, "Ivy");
  const lee = await agent(app, ws, "Lee");
  const current = await chat(app, ws, ivy, "Only Ivy");
  await desktop(page, app, ws);
  await page.goto(app.url + "/chat/" + current);
  await editor(page).fill("Keep this private");
  await openChat(page);
  const dock = await page.context().newPage();
  await loadAgent(page, dock, other);
  await expect(dock.getByText(/This chat is unavailable here/)).toBeVisible();
  await expect(dock.getByText("Ivy", { exact: true })).toHaveCount(0);
  await expect(editor(dock)).toHaveCount(0);
  await dock.close();
  await openChat(page);
  await app.call("conversations.update", { id: current, agent_ids: [ivy, lee] }, ws);
  const fresh = await page.context().newPage();
  await loadAgent(page, fresh);
  await expect(fresh.getByText(/no longer open with just this agent/)).toBeVisible();
  await expect(editor(fresh)).toHaveCount(0);
  await expect(editor(page)).toHaveValue("Keep this private");
});

test("stop shortcut confirms the workspace and refuses a changed list", async ({ fresh, page }) => {
  await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
  const ws = await fresh.workspace("Cedar studio");
  const dev = await agent(fresh, ws, "Dev");
  const a = await chat(fresh, ws, dev, "First");
  const b = await chat(fresh, ws, dev, "Second");
  await fresh.open(page, "/agents", ws);
  // Finish entering the workspace before taking the AI offline. Stop
  // must remain available while the provider cannot answer.
  await expect(page.getByRole("heading", { level: 1, name: "Agents" })).toBeVisible();
  await fresh.call("messages.send", { conversation_id: a, text: "Please begin" }, ws);
  await fresh.ai.stop();
  await expect(button(page, "Stop everything")).toBeVisible();
  // A returning owner can still review and stop work with the AI offline.
  await page.reload();
  await expect(button(page, "Stop everything")).toBeVisible();
  // Option can change the character on macOS. The shortcut follows the physical S key.
  const key = { key: "Ы", altKey: true, shiftKey: true };
  const stop = button(page, "Stop everything");
  await stop.dispatchEvent("keydown", { ...key, code: "KeyX" });
  await stop.dispatchEvent("keydown", { ...key, code: "KeyS", repeat: true });
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await stop.dispatchEvent("keydown", { ...key, code: "KeyS" });
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(ask.getByText("Cedar studio")).toBeVisible();
  await fresh.call("messages.send", { conversation_id: b, text: "Another request" }, ws);
  await ask.getByRole("button", { name: "Stop everything" }).click();
  await expect(page.getByText(/The active work changed/).first()).toBeVisible();
  const count = async () => ((await fresh.call("runs.list", { open: true }, ws)) as unknown[]).length;
  await expect.poll(count).toBe(2);
  await page.keyboard.press("Alt+Shift+s");
  await expect(ask.getByText(/This stops 2 pieces/)).toBeVisible();
  await ask.getByRole("button", { name: "Stop everything" }).click();
  await expect.poll(count).toBe(0);
});

test("stop all works in place from chat via shortcut and command menu without losing drafts or accepting URL triggers", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
  const ws = await fresh.workspace("Maple studio");
  const dev = await agent(fresh, ws, "Dev");
  const c = await chat(fresh, ws, dev, "Active brief");
  await fresh.open(page, "/chat/" + c, ws);
  await expect(editor(page)).toBeVisible();
  await fresh.call("messages.send", { conversation_id: c, text: "Draft the brief" }, ws);
  await fresh.ai.stop();
  const count = async () => ((await fresh.call("runs.list", { open: true }, ws)) as unknown[]).length;
  await expect.poll(count).toBe(1);

  await editor(page).fill("Keep this unsaved note");
  const history = page.getByRole("button", { name: "Conversations", exact: true });
  await history.focus();
  await page.keyboard.press("Alt+Shift+s");
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(ask.getByText("Maple studio")).toBeVisible();
  await expect(ask.getByText(/This stops 1 piece of work by Dev/)).toBeVisible();
  await expect(page).toHaveURL(fresh.url + "/chat/" + c);
  await ask.getByRole("button", { name: "Cancel" }).click();
  await expect(ask).toHaveCount(0);
  await expect(history).toBeFocused();
  await expect(editor(page)).toHaveValue("Keep this unsaved note");

  // Command menu triggers the same in-place confirmation without navigating away.
  await page.keyboard.press("ControlOrMeta+Shift+p");
  await page.getByRole("combobox").fill(">Stop everything agents are doing");
  await page.getByRole("option", { name: /Stop everything agents are doing/ }).click();
  await expect(ask.getByText(/This stops 1 piece of work by Dev/)).toBeVisible();
  await expect(page).toHaveURL(fresh.url + "/chat/" + c);
  await ask.getByRole("button", { name: "Stop everything" }).click();
  await expect.poll(count).toBe(0);
  await expect(editor(page)).toHaveValue("Keep this unsaved note");

  // Navigating to a legacy ?stop=1 URL never opens the stop confirmation.
  await fresh.open(page, "/agents?stop=1", ws);
  await expect(page.getByRole("heading", { level: 1, name: "Agents" })).toBeVisible();
  await expect(ask).toHaveCount(0);
});

test("an in-flight message cannot be transferred or submitted twice", async ({ app, page }) => {
  const ws = await app.workspace("Amber studio");
  const a = await agent(app, ws, "Anu");
  const c = await chat(app, ws, a, "Job profile");
  await desktop(page, app, ws);
  let release: (() => void) | undefined;
  let sent = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let target: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { op?: string; id?: number };
      if (frame.op === "messages.send") {
        target = frame.id;
        sent++;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id?: number; ok?: unknown };
      if (target !== undefined && target === frame.id && frame.ok) {
        release = () => socket.send(message);
      } else socket.send(message);
    });
  });
  await page.goto(app.url + "/chat/" + c);
  await editor(page).fill("Find a studio in Delhi");
  await openChat(page);
  const dock = await page.context().newPage();
  await loadAgent(page, dock);
  const move = button(dock, "Continue writing here");
  await expect(move).toBeVisible();
  await button(page, "Send").click();
  await expect.poll(() => !!release).toBeTruthy();
  await move.click();
  await expect(dock.getByText(/Finish the send/)).toBeVisible();
  await expect(editor(dock)).toHaveCount(0);
  release!();
  await expect(editor(page)).toHaveValue("");
  await expect(page.locator("[data-draft-busy]")).toHaveCount(0);
  await move.click();
  await expect(editor(dock)).toHaveValue("");
  await expect(editor(page)).toHaveCount(0);
  expect(sent).toBe(1);
});

test("a paired viewer can open the chat, without writing or stopping anything", async ({ app, page }) => {
  const ws = await app.workspace("River studio");
  const a = await agent(app, ws, "Ivy");
  const c = await chat(app, ws, a, "Shortlist");
  await app.call("messages.send", { conversation_id: c, text: "Read-only chat" }, ws);
  const pair = (await app.call("devices.pair_start", {
    role: "viewer",
    name: "Test viewer",
    workspaces: [ws],
  })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name: "Test viewer", code: pair.code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  await desktop(page, { url: app.url, token: ok.token }, ws);
  await page.goto(app.url + "/chat/" + c);
  await expect(page.getByRole("article").first()).toContainText("Read-only chat");
  await openChat(page);
  const dock = await page.context().newPage();
  await loadAgent(page, dock);
  await expect(dock.getByRole("article").first()).toContainText("Read-only chat");
  for (const surface of [page, dock]) {
    await expect(editor(surface)).toHaveCount(0);
    await expect(button(surface, "Continue writing here")).toHaveCount(0);
    await expect(button(surface, "New chat")).toHaveCount(0);
    await surface.keyboard.press("Alt+Shift+s");
    await expect(surface.getByRole("alertdialog")).toHaveCount(0);
    await expect(surface).not.toHaveURL(/agents/);
  }
  await app.call("devices.set_agents", { id: ok.device_id, workspace_id: ws, agents: {} }, ws);
  await expect(dock.getByText(/This chat is unavailable here/)).toBeVisible();
  await expect(dock.getByText("Read-only chat")).toHaveCount(0);
  await expect(dock.getByRole("heading", { name: "Ivy" })).toHaveCount(0);
  await dock.reload();
  await expect(dock.getByText(/This chat is unavailable here/)).toBeVisible();
  await expect(dock.getByText("Read-only chat")).toHaveCount(0);
});

test("a reply draft keeps only its target ID through chat changes, set aside and window handoff", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Dock replies");
  const a = await agent(app, ws, "Tara");
  const alt = await chat(app, ws, a, "Second plan");
  const c = await chat(app, ws, a, "Initial plan");
  const words = "Reference message for the north studio";
  const draft = "Recheck this on Friday";
  const original = (await app.call("messages.send", { conversation_id: c, text: words }, ws)) as {
    message_id: string;
  };
  await desktop(page, app, ws);
  await page.goto(app.url + "/chat/" + c);
  const message = page.getByRole("article", { name: "You said" }).first();
  await message.hover();
  await message.getByRole("button", { name: "Reply to this" }).click();
  const banner = (p: Page) => p.getByText("Replying to", { exact: true }).locator("..");
  await expect(banner(page)).toContainText(words);
  await editor(page).fill(draft);
  const storage = await page.evaluate(() =>
    Object.entries(localStorage)
      .filter(([k]) => k.startsWith("chausar.chat-draft.v1."))
      .map(([, v]) => v)
      .join(" "),
  );
  expect(storage).toContain(original.message_id);
  expect(storage).not.toContain(words);
  await page.goto(app.url + "/chat/" + alt);
  await expect(editor(page)).toHaveValue("");
  await expect(banner(page)).toHaveCount(0);
  await page.goto(app.url + "/chat/" + c);
  await expect(banner(page)).toContainText(words);
  await button(page, "More actions").click();
  await page.getByRole("menuitem", { name: "Set aside" }).click();
  await page.reload();
  await button(page, "More actions").click();
  await page.getByRole("menuitem", { name: "Saved drafts (1)" }).click();
  await button(page, "Open draft").click();
  await expect(banner(page)).toContainText(words);
  await openChat(page);
  const dock = await page.context().newPage();
  await loadAgent(page, dock);
  await button(dock, "Continue writing here").click();
  await expect(banner(dock)).toContainText(words);
  const switcher = dock.getByRole("button", { name: /Switch chat/ });
  await switcher.click();
  await dock.getByText("Second plan", { exact: true }).click();
  await expect(editor(dock)).toHaveValue("");
  await expect(banner(dock)).toHaveCount(0);
  await switcher.click();
  await dock.getByText("Initial plan", { exact: true }).click();
  await button(dock, "Continue writing here").click();
  await expect(banner(dock)).toContainText(words);
  await expect(editor(dock)).toHaveValue(draft);
  await button(dock, "Send").click();
  await expect
    .poll(
      async () =>
        ((await app.call("messages.list", { conversation_id: c }, ws)) as { reply_to?: string }[]).filter(
          (x) => x.reply_to === original.message_id,
        ).length,
    )
    .toBe(1);
  await expect(banner(dock)).toHaveCount(0);
});

test("an unavailable reply target cannot turn into a detached message", async ({ app, page }) => {
  const ws = await app.workspace("Missing message");
  const c = await chat(app, ws, await agent(app, ws, "Sunil"), "Missing reply");
  await app.call("messages.send", { conversation_id: c, text: "Original message" }, ws);
  await desktop(page, app, ws);
  await page.goto(app.url + "/chat/" + c);
  const message = page.getByRole("article", { name: "You said" }).first();
  await message.hover();
  await message.getByRole("button", { name: "Reply to this" }).click();
  await expect(page.getByText("Replying to", { exact: true })).toBeVisible();
  await editor(page).fill("Still a draft");
  let writes = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id: number; op?: string };
      if (frame.op === "messages.send") writes++;
      if (frame.op === "messages.get")
        socket.send(JSON.stringify({ id: frame.id, error: { code: "not_found", message: "Unavailable" } }));
      else server.send(message);
    });
    server.onMessage((m) => socket.send(m));
  });
  await page.reload();
  await expect(page.getByText(/Original message unavailable/)).toBeVisible();
  await expect(button(page, "Send")).toHaveAttribute("aria-disabled", "true");
  await editor(page).press("Enter");
  await expect(editor(page)).toHaveValue("Still a draft");
  await button(page, "Do not reply to this").click();
  await expect(button(page, "Send")).not.toHaveAttribute("aria-disabled", "true");
  expect(writes).toBe(0);
});

test("a browser panel follows the draft writer and never uploads a selection on handoff", async ({
  page,
  app,
}) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Studio reports");
  const a = await agent(app, ws, "Meera");
  const c = await chat(app, ws, a, "Draft report");
  await desktop(page, app, ws);
  await page.goto(app.url + "/chat/" + c);
  await editor(page).fill("Check totals");
  await openChat(page);
  const dock = await page.context().newPage();
  await loadAgent(page, dock);
  const take = "Continue writing here";
  await expect(button(dock, take)).toBeVisible();
  const site = createServer((_, res) => res.end("<html><body>Sample orders</body></html>"));
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
  try {
    const url = "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/";
    const { id: tab } = (await app.call("browser.open", { url }, ws)) as { id: string };
    const uploads: string[] = [];
    page.context().on("request", (r) => {
      if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads.push(r.url());
    });
    await button(page, "More actions").click();
    await page.getByRole("menuitem", { name: "Browse beside chat" }).click();
    await page.getByRole("button", { name: /127\.0\.0\.1/ }).click();
    const select = button(page, "Ask about an area");
    const view = page.getByRole("img", { name: /Live view of/ });
    await expect(view).toBeVisible({ timeout: 20000 });
    await expect(select).toBeEnabled();
    await button(dock, take).click();
    await expect(editor(dock)).toHaveValue("Check totals");
    await expect(page.getByText(/The page is hidden while/)).toBeVisible();
    await expect(view).toHaveCount(0);
    await expect(select).toHaveCount(0);
    await editor(dock).fill("Check totals and taxes");
    await button(page, take).click();
    await expect(editor(page)).toHaveValue("Check totals and taxes");
    await expect(view).toBeVisible({ timeout: 20000 });
    await select.click();
    await page.getByText("Set the area in pixels").press("Enter");
    for (const [name, value] of [
      ["Left edge", "21"],
      ["Top edge", "34"],
      ["Width", "120"],
      ["Height", "40"],
    ] as const)
      await page.getByRole("spinbutton", { name }).fill(value);
    await button(page, "Review selection").click();
    await button(dock, take).click();
    await expect(editor(dock)).toHaveCount(0);
    await page
      .getByRole("dialog", { name: "Review selection" })
      .getByLabel("Add a question")
      .fill("Any change?");
    await button(page, "Add to draft").click();
    await expect(editor(page)).toHaveValue("Check totals and taxes\n\nAny change?");
    await expect(button(page, "Remove Page selection.png")).toHaveCount(1);
    await expect(view).toHaveCount(0);
    expect(uploads).toEqual([]);
    expect(await app.call("messages.list", { conversation_id: c }, ws)).toEqual([]);
    expect(await app.call("browser.annotations", { tab }, ws)).toEqual([]);
  } finally {
    site.close();
    await dock.close();
  }
});
