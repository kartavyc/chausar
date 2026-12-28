import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, KEYS, test } from "./fixtures";

const site = createServer((req, res) => {
  res.setHeader("content-type", "text/html; charset=utf-8");
  res.end(`<!DOCTYPE html><title>${req.url === "/board" ? "Project board" : "Private project title"}</title>
  <body style="margin:48px;background:#f2f6ef;font:24px sans-serif;color:#273e36">
  <h1>Project board</h1><p>In review · 3 drafts</p><hr><p>Summer launch &nbsp; &nbsp; Design review</p></body>`);
});
test.beforeAll(async () => {
  await new Promise<void>((ok) => site.listen(0, "127.0.0.1", ok));
});
test.afterAll(() => site.close());
const origin = () => "http://127.0.0.1:" + (site.address() as AddressInfo).port;

test("open a new browser tab from a draft, watch, take over and hand back without sharing", async ({
  page,
  app,
}, info) => {
  test.setTimeout(60000);
  await page.setViewportSize({ width: 1440, height: 900 });
  const ws = await app.workspace("Design desk");
  await app.open(page, "/chat/new", ws);
  const draft = page.locator("textarea").last();
  const text = "Review the launch schedule.";
  await draft.fill(text);
  const button = page.getByRole("button", { name: "Browse beside chat" });
  await button.press("Enter");
  await expect(page.getByText("No live tabs")).toBeVisible();
  await page.getByRole("button", { name: "New tab", exact: true }).press("Enter");
  const dialog = page.getByRole("dialog", { name: "New tab" });
  await expect(dialog.getByRole("combobox")).toHaveText("Shared");
  await dialog.getByLabel("Address").fill(origin() + "/board");
  const open = dialog.getByRole("button", { name: "Open tab" });
  // The Shared label appears before the server has confirmed the available profiles.
  await expect(open).toBeEnabled();
  await open.press("Enter");
  const live = page.getByRole("img", { name: /Live view of/ });
  await expect(live).toBeVisible({ timeout: 20000 });
  await expect(draft).toHaveValue(text);
  const tabs = (await app.call("browser.tabs", {}, ws)) as { id: string }[];
  expect(tabs).toHaveLength(1);
  const tab = tabs[0]!.id;
  expect(new URL(page.url()).searchParams.get("panel")).toBe("browser-tab:" + tab);
  await page.getByRole("button", { name: "Take over", exact: true }).click();
  await expect(page.getByRole("button", { name: "Hand back" })).toBeVisible();
  await expect(live).toBeVisible();
  await page.screenshot({ path: info.outputPath("watch.png") });
  expect(await app.call("browser.tab", { tab }, ws)).toMatchObject({ state: "person" });
  await page.getByRole("button", { name: "Hand back" }).click();
  await expect(page.getByRole("button", { name: "Take over", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(live).toHaveCount(0);
  await expect(draft).toHaveValue(text);
  expect(await app.call("browser.tab", { tab }, ws)).toMatchObject({ state: "agent" });
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await button.click();
  await page.getByRole("button", { name: /127\.0\.0\.1/ }).click();
  await expect(live).toBeVisible({ timeout: 20000 });
  await expect(page.getByLabel("Address", { exact: true })).toHaveValue(new URL(origin()).host);
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => new URL(page.url()).pathname).not.toBe("/chat/new");
  expect(new URL(page.url()).searchParams.get("panel")).toBe("browser-tab:" + tab);
  await expect(live).toBeVisible();
  const id = new URL(page.url()).pathname.split("/").pop();
  const replies = (await app.call("messages.list", { conversation_id: id }, ws)) as { parts: unknown[] }[];
  expect(replies.at(-1)?.parts).toEqual([{ type: "text", text }]);
});

test("Hindi on narrow screens shows sites only and selects the exact requested tab", async ({
  app,
  page,
}, info) => {
  test.setTimeout(75000);
  const ws = await app.workspace("नमूना");
  const { id } = (await app.call("conversations.create", { title: "समीक्षा" }, ws)) as { id: string };
  const first = (await app.call("browser.open", { url: origin() + "/board" }, ws)) as { id: string };
  const second = (await app.call("browser.open", { url: origin() + "/private-path" }, ws)) as { id: string };
  await app.call("browser.ask_person", { tab: second.id, reason: "Private review requested" }, ws);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/" + id, ws);
  const draft = page.locator("textarea").last();
  await draft.fill("यह ड्राफ़्ट है");
  const button = page.getByRole("button", { name: "चैट के साथ ब्राउज़र खोलें" });
  await button.click();
  const picker = page.getByRole("dialog", { name: "चैट के साथ ब्राउज़र खोलें" });
  const rows = picker.getByRole("button", { name: /127\.0\.0\.1/ });
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText("आपकी ज़रूरत है");
  await expect(picker).not.toContainText(/Private|private-path|Project board|\/board/);
  await page.screenshot({ path: info.outputPath("picker-hi.png") });
  await rows.first().click();
  await expect(page.getByRole("img", { name: /का लाइव दृश्य/ })).toBeVisible({ timeout: 20000 });
  expect(new URL(page.url()).searchParams.get("panel")).toBe("browser-tab:" + second.id);
  expect(await app.call("browser.tab", { tab: second.id }, ws)).toMatchObject({ state: "asked" });
  expect(await app.call("browser.tab", { tab: first.id }, ws)).toMatchObject({ state: "agent" });
  await page.keyboard.press("Escape");
  await expect(draft).toHaveValue("यह ड्राफ़्ट है");
  expect(await app.call("messages.list", { conversation_id: id }, ws)).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test("a teammate sees no tab picker and fetches no browser data", async ({ app, page }) => {
  const ws = await app.workspace("Collaborators");
  const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as {
    code: string;
  };
  const reply = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await reply.json()) as { ok: { token: string } };
  const calls: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (String(payload).includes("browser.")) calls.push("browser");
    }),
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
  await page.goto(app.url + "/chat/new");
  await expect(page.locator("textarea").last()).toBeVisible();
  await expect(page.getByRole("button", { name: "Browse beside chat" })).toHaveCount(0);
  expect(calls).toEqual([]);
});

for (const hindi of [false, true]) {
  test(`a browser handoff reaction requires confirmation (${hindi ? "hi" : "en"})`, async ({
    fresh: app,
    page,
  }) => {
    test.setTimeout(90000);
    if (hindi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    await page.setViewportSize({ width: hindi ? 390 : 1440, height: 900 });
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Sample review");
    const agent = (await app.call("agents.create", { name: "Mira" }, ws)) as { id: string };
    const chat = (await app.call(
      "conversations.create",
      { title: "Page review", agent_ids: [agent.id] },
      ws,
    )) as { id: string };
    const tab = (await app.call("browser.open", { url: origin() + "/board" }, ws)) as { id: string };
    const prompt = "Ask for a page review";
    app.ai.turns = [
      {
        when: prompt,
        steps: [
          () => ({ tool: { name: "browser.ask_person", input: { tab: tab.id, reason: "Review the page" } } }),
        ],
      },
    ];
    await app.call("messages.send", { conversation_id: chat.id, text: prompt }, ws);
    type Handoff = { tab: string; request: string; state: string; live: boolean; clear_checkout: boolean };
    const handoffs = () =>
      app.call("browser.chat_handoffs", { conversation_id: chat.id }, ws) as Promise<Handoff[]>;
    await expect.poll(handoffs).toMatchObject([{ tab: tab.id, state: "asked", live: true }]);
    const request = (await handoffs())[0]!.request;
    await app.open(page, "/chat/" + chat.id, ws);
    await page.getByRole("button", { name: hindi ? "नियंत्रण लें और टैब खोलें" : "Take over and open tab" }).click();
    await expect.poll(handoffs).toMatchObject([{ tab: tab.id, request, state: "person", live: true }]);
    await expect(page.getByRole("img", { name: hindi ? /का लाइव दृश्य/ : /Live view of/ })).toBeVisible({
      timeout: 20000,
    });
    await page.keyboard.press("Escape");
    const reaction = page.getByRole("button", {
      name: hindi ? "वापस देने की समीक्षा करें" : "Review hand back with a reaction",
    });
    const review = page.getByRole("dialog", {
      name: hindi ? "नियंत्रण वापस देने की समीक्षा करें" : "Review handing back control",
    });
    await reaction.click();
    await expect(review).toContainText(tab.id);
    await expect(review).toContainText(request);
    await review.getByRole("button", { name: hindi ? "रद्द करें" : "Cancel", exact: true }).click();
    await expect(review).toHaveCount(0);
    expect(await handoffs()).toMatchObject([{ tab: tab.id, request, state: "person", live: true }]);
    expect(await app.call("browser.tab", { tab: tab.id }, ws)).toMatchObject({ state: "person" });
    await reaction.click();
    await review.getByRole("button", { name: hindi ? "वापस सौंपें" : "Hand back", exact: true }).click();
    await expect.poll(handoffs).toEqual([]);
    await expect.poll(() => app.call("browser.tab", { tab: tab.id }, ws)).toMatchObject({ state: "agent" });
    await expect(reaction).toHaveCount(0);
  });
}
