import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import type { Conversation, MessageSend, Tab } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const server = createServer((_req, res) => {
  res.setHeader("content-type", "text/html; charset=utf-8");
  res.end("<title>Unshared tab title</title><h1>Fake page contents</h1>");
});
test.beforeAll(async () => {
  await new Promise<void>((ok) => server.listen(0, "127.0.0.1", ok));
});
test.afterAll(() => server.close());
function open(app: Stage, ws: string, profile?: string) {
  const url =
    "http://127.0.0.1:" + (server.address() as AddressInfo).port + "/private-route?customer=never-copy";
  return app.call("browser.open", { url, profile }, ws) as Promise<Tab>;
}
function editor(page: Page) {
  const sent: MessageSend[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "messages.send") sent.push(frame.input);
    }),
  );
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const box = page.locator("textarea[data-message]").last();
  return { sent, button, box, list: page.getByRole("listbox", { name: "Mention a browser tab" }) };
}

test("pick one exact live tab, set aside, reload and send only the tab reference to the chosen agent", async ({
  page,
  app,
}, info) => {
  test.setTimeout(65000);
  const ws = await app.workspace("Studio");
  const chat = (await app.call("conversations.create", { title: "Launch review" }, ws)) as Conversation;
  const first = await open(app, ws);
  const second = await open(app, ws);
  const { box, button, sent, list } = editor(page);
  await app.open(page, "/chat/" + chat.id, ws);
  const question = "Which part needs a second look?";
  await box.fill(question);
  await box.press("End");
  await box.pressSequentially(" @tab:");
  const rows = list.getByRole("option");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(1)).toContainText(second.id.slice(-6));
  await expect(list).not.toContainText(/private-route|customer|Unshared|Fake page/);
  await expect(button("Send")).toBeDisabled();
  await box.press("Escape");
  await box.press("Enter");
  await expect(box).toHaveValue(question + " @tab:");
  await button("Resume search").click();
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toHaveAttribute("aria-selected", "true");
  await box.press("ArrowDown");
  await expect(rows.nth(1)).toHaveAttribute("aria-selected", "true");
  await box.press("Enter");
  await expect(page.getByText(/Only the tab ID is added/)).toBeVisible();
  await expect(box).toHaveValue(question + " ");
  await expect(page.getByRole("status").filter({ hasText: "Only the tab ID" })).toContainText(
    second.id.slice(-6),
  );
  await button("Set aside").click();
  await page.reload();
  await button("Saved drafts (1)").click();
  await expect(page.getByRole("dialog")).toContainText(second.id.slice(-6));
  await button("Open draft").click();
  await expect(button("Send")).toBeEnabled();
  const data = await page.evaluate(() =>
    Object.keys(localStorage)
      .filter((key) => key.startsWith("chausar.chat-draft."))
      .map((key) => localStorage.getItem(key))
      .join(""),
  );
  expect(data).toContain(second.id);
  expect(data).not.toMatch(/127\.0\.0\.1|private-route|customer|Unshared|Fake page/);
  expect(sent).toEqual([]);
  await page.screenshot({ path: info.outputPath("draft.png") });
  await button("Send").click();
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0]?.to).toEqual(chat.agent_ids);
  expect(sent[0]).toHaveProperty("browser_tab", second.id);
  expect(sent[0]?.text).toBe(
    question + "\n\nUse only browser tab " + second.id + " for this request. If it is unavailable, ask me.",
  );
  expect(JSON.stringify(sent)).not.toContain(first.id);
  expect(JSON.stringify(sent)).not.toContain(second.profile_id);
  await expect
    .poll(async () => app.call("messages.list", { conversation_id: chat.id }, ws))
    .toEqual(
      expect.arrayContaining([expect.objectContaining({ parts: [{ type: "text", text: sent[0]!.text }] })]),
    );
});

test("a new chat cannot mention a profile without access or keep using it after a handover, revoked grant or close", async ({
  page,
  app,
}) => {
  test.setTimeout(70000);
  const ws = await app.workspace("Service desk");
  const { id: profile } = (await app.call(
    "browser.profile_create",
    { name: "Team account", headless: true },
    ws,
  )) as { id: string };
  const { id: tab } = await open(app, ws, profile);
  const { agent_ids } = (await app.call("conversations.create", {}, ws)) as Conversation;
  const { box, button, sent, list } = editor(page);
  await app.open(page, "/chat/new", ws);
  await box.fill("Review pending items");
  await box.press("End");
  await box.pressSequentially(" @tab:");
  await expect(page.getByText(/No matching tabs for this agent/)).toBeVisible();
  await expect(list).toHaveCount(0);
  await app.call("browser.profile_agents", { id: profile, agents: agent_ids }, ws);
  await list.getByRole("option", { name: /Team account/ }).click();
  await expect(button("Send")).toBeEnabled();
  await app.call("browser.take", { tab }, ws);
  await expect(button("Send")).toBeDisabled();
  await app.call("browser.hand_back", { tab }, ws);
  await expect(button("Send")).toBeEnabled();
  await app.call("browser.profile_agents", { id: profile, agents: [] }, ws);
  await expect(button("Send")).toBeDisabled();
  await app.call("browser.profile_agents", { id: profile, agents: agent_ids }, ws);
  await expect(button("Send")).toBeEnabled();
  await app.call("browser.close", { tab }, ws);
  await expect(button("Send")).toBeDisabled();
  await box.press("Enter");
  await expect(box).toHaveValue("Review pending items ");
  await button("Remove tab mention").click();
  await expect(button("Send")).toBeEnabled();
  expect(sent).toEqual([]);
});

test("Hindi tab choices on a phone omit tabs waiting for a person and preserve words on removal", async ({
  page,
  app,
}, info) => {
  test.setTimeout(65000);
  const ws = await app.workspace("काम");
  const { id } = await open(app, ws);
  const waiting = await open(app, ws);
  await app.call("browser.ask_person", { tab: waiting.id, reason: "Unshared reason" }, ws);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 375, height: 812 });
  const { box, sent } = editor(page);
  await app.open(page, "/chat/new", ws);
  await box.fill("देखें");
  await box.press("End");
  await box.pressSequentially(" @tab:");
  const choices = page.getByRole("listbox", { name: "ब्राउज़र टैब जोड़ें" });
  await expect(choices.getByRole("option")).toHaveCount(1);
  await expect(choices).toContainText(id.slice(-6));
  await choices.getByRole("option").click();
  await expect(page.getByText(/सिर्फ़ टैब की आईडी/)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  await page.screenshot({ path: info.outputPath("narrow.png") });
  await page.getByRole("button", { name: "चुना हुआ टैब हटाएँ" }).click();
  await expect(box).toHaveValue("देखें ");
  expect(sent).toEqual([]);
});

test("mention from Browse beside chat and fail safely when the fresh profile check differs from the displayed one", async ({
  page,
  app,
}, info) => {
  test.setTimeout(50000);
  const ws = await app.workspace("Tab review");
  const chat = (await app.call("conversations.create", { title: "Final checks" }, ws)) as Conversation;
  const tab = await open(app, ws);
  const { box, button } = editor(page);
  const sent: MessageSend[] = [];
  let stale = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "messages.send") sent.push(req.input);
      if (req.op === "browser.profiles" && stale) {
        socket.send(
          JSON.stringify({
            id: req.id,
            ok: [{ id: "different_profile", kind: "shared", running: true, name: "Different" }],
          }),
        );
        return;
      }
      server.send(raw);
    });
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const question = "Check the address on file.";
  await box.fill(question);
  await button("Browse beside chat").click();
  const mention = button("Mention tab 1 in this draft");
  await expect(mention).toBeVisible();
  await page.screenshot({ path: info.outputPath("beside.png") });
  await mention.click();
  await expect(button("Remove tab mention")).toBeVisible();
  await expect(button("Send")).toBeEnabled();
  await expect(box).toHaveValue(question);
  expect(new URL(page.url()).searchParams.has("panel")).toBe(false);
  expect(await app.call("browser.tab", { tab: tab.id }, ws)).toMatchObject({ state: "agent" });
  expect(sent).toEqual([]);
  stale = true;
  await button("Send").click();
  await expect(page.getByText(/^Couldn’t confirm this tab and agent/)).toBeVisible();
  await expect(box).toHaveValue(question);
  await expect(button("Remove tab mention")).toBeVisible();
  expect(sent).toEqual([]);
  expect(await app.call("messages.list", { conversation_id: chat.id }, ws)).toEqual([]);
});

test("switching away while tab access is checked cancels that send and restores its draft", async ({
  page,
  app,
}) => {
  test.setTimeout(50000);
  const ws = await app.workspace("Check scope");
  const chat = (await app.call("conversations.create", { title: "First chat" }, ws)) as Conversation;
  await open(app, ws);
  const { box, button } = editor(page);
  let hold = false,
    delivered = false;
  let resume: (() => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "messages.send") delivered = true;
      if (hold && req.op === "agents.get") {
        hold = false;
        resume = () => server.send(raw);
        return;
      }
      server.send(raw);
    });
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const question = "Compare the two entries";
  await box.fill(question);
  await button("Browse beside chat").click();
  await button("Mention tab 1 in this draft").click();
  await expect(button("Send")).toBeEnabled();
  hold = true;
  await button("Send").click();
  await expect.poll(() => Boolean(resume)).toBe(true);
  await page.getByRole("link", { name: "Home", exact: true }).first().click();
  await expect.poll(() => new URL(page.url()).pathname).not.toBe("/chat/" + chat.id);
  resume!();
  await expect(page.getByText(/^Couldn’t confirm this tab and agent/)).toBeVisible();
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(box).toHaveValue(question);
  await expect(button("Remove tab mention")).toBeVisible();
  expect(delivered).toBe(false);
  expect(await app.call("messages.list", { conversation_id: chat.id }, ws)).toEqual([]);
});
