import type { Page } from "@playwright/test";
import type { Agent } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const box = (page: Page) => page.locator("main textarea[data-message]");
const recipient = (page: Page) => page.getByRole("button", { name: /Change draft recipient/ });
const dialog = (page: Page) => page.getByRole("dialog", { name: "Change draft recipient" });
const confirm = (page: Page) => dialog(page).getByRole("button", { name: "Change recipient" });

async function choose(page: Page, name: string) {
  await page.getByRole("dialog").getByRole("combobox").click();
  await page.getByRole("option", { name, exact: true }).click();
}

test("change only the Home draft before and after AI setup, keeping its words and file", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Indigo Press");
  const meera = (await fresh.call("agents.create", { name: "Meera" }, ws)) as Agent;
  const nila = (await fresh.call("agents.create", { name: "Nila" }, ws)) as Agent;
  const rooms: string[][] = [];
  const requests: { text: string; files: string[] }[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "conversations.create") rooms.push(frame.input.agent_ids);
      if (frame.op === "messages.send") {
        requests.push(frame.input);
        socket.send(JSON.stringify({ id: frame.id, error: { code: "denied", message: "Stopped in test" } }));
      } else server.send(raw);
    });
  });
  await fresh.open(page, "/", ws);
  await page.getByRole("button", { name: "Look around first" }).click();
  const primary = page.getByRole("button", { name: /Primary agent and daily updates/ });
  await expect(primary).toContainText("Chausar");
  const text = "Review this print proof";
  await box(page).fill(text);
  const upload = page.waitForEvent("filechooser");
  await page.getByRole("main").getByRole("button", { name: "Attach files" }).click();
  await (await upload).setFiles({ name: "proof.txt", mimeType: "text/plain", buffer: Buffer.from("Indigo") });
  const file = page.getByRole("button", { name: "Remove proof.txt" });
  await expect(file).toBeVisible();
  await expect(recipient(page)).toBeEnabled();
  await primary.click();
  await choose(page, "Meera");
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(primary).toContainText("Primary agent · Meera");
  await expect(recipient(page)).toContainText("Draft for Chausar");
  await recipient(page).click();
  await expect(dialog(page).getByRole("combobox")).toHaveText("Chausar");
  await choose(page, "Meera");
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await expect(recipient(page)).toContainText("Chausar");
  await recipient(page).click();
  await choose(page, "Meera");
  await confirm(page).click();
  await expect(recipient(page)).toContainText("Draft for Meera");
  await page.reload();
  await expect(recipient(page)).toContainText("Meera");
  await expect(file).toBeVisible();
  await expect(box(page)).toHaveValue(text);
  const send = page.getByRole("main").getByRole("button", { name: "Send", exact: true });
  await expect(send).toHaveCount(0);
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  await expect(send).toBeEnabled();
  await recipient(page).click();
  await choose(page, "Nila");
  await confirm(page).click();
  await expect(box(page)).toHaveAttribute("placeholder", /Nila/);
  await page.reload();
  await expect(recipient(page)).toContainText("Nila");
  await expect(file).toBeVisible();
  await expect(box(page)).toHaveValue(text);
  await expect(primary).toContainText("Primary agent · Meera");
  expect(await fresh.call("briefings.primary", {}, ws)).toMatchObject({ agent_id: meera.id, revision: 1 });
  expect(rooms).toEqual([]);
  expect(requests).toEqual([]);
  await send.click();
  await expect.poll(() => requests.length).toBe(1);
  expect(rooms).toEqual([[nila.id]]);
  expect(requests[0]?.text).toBe(text);
  expect(requests[0]?.files).toHaveLength(1);
  await expect(box(page)).toHaveValue(text);
  await page.getByRole("button", { name: "Set aside", exact: true }).click();
  await expect(box(page)).toHaveAttribute("placeholder", /Meera/);
  expect(await fresh.call("runs.list", {}, ws)).toEqual([]);
});

test("a hidden recipient needs an explicit replacement in the same workspace", async ({
  page,
  app,
  context,
}) => {
  const ws = await app.workspace("East books");
  const other = await app.workspace("West books");
  const meera = (await app.call("agents.create", { name: "Meera" }, ws)) as Agent;
  const nila = (await app.call("agents.create", { name: "Nila" }, ws)) as Agent;
  await app.call("agents.create", { name: "Kavi" }, other);
  // The list is not enough if the final read belongs to a different workspace.
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "agents.get" && frame.input.id === nila.id)
        socket.send(JSON.stringify({ id: frame.id, ok: { ...nila, workspace_id: other } }));
      else server.send(raw);
    });
  });
  await app.call("briefings.primary_save", { agent_id: meera.id, expected: 0, daily: 0 }, ws);
  await app.open(page, "/", ws);
  await expect(box(page)).toHaveAttribute("placeholder", /Meera/);
  await box(page).fill("Check the cover");
  await app.call("agents.update", { id: meera.id, hidden: true }, ws);
  await expect(recipient(page)).toContainText("Choose a draft recipient");
  await box(page).press("Enter");
  await expect(box(page)).toHaveValue("Check the cover");
  await recipient(page).click();
  await dialog(page).getByRole("combobox").click();
  await expect(page.getByRole("option", { name: "Kavi" })).toHaveCount(0);
  await page.getByRole("option", { name: "Nila" }).click();
  await confirm(page).click();
  await expect(dialog(page).getByRole("alert")).toBeVisible();
  await app.call("agents.update", { id: nila.id, hidden: true }, ws);
  await expect(confirm(page)).toBeDisabled();
  await choose(page, "Chausar");
  await confirm(page).click();
  await expect(recipient(page)).toContainText("Draft for Chausar");
  await expect(box(page)).toHaveValue("Check the cover");
  const second = await context.newPage();
  await app.open(second, "/", other);
  await expect(box(second)).toHaveValue("");
  await box(second).fill("West proof");
  await recipient(second).click();
  await choose(second, "Kavi");
  await confirm(second).click();
  await expect(recipient(second)).toContainText("Kavi");
  await page.reload();
  await expect(recipient(page)).toContainText("Chausar");
  await expect(box(page)).toHaveValue("Check the cover");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(await app.call("conversations.list", {}, other)).toEqual([]);
});

test("a change in a second window invalidates the open draft picker", async ({ app, page, context }) => {
  const ws = await app.workspace("Two desks");
  await app.call("agents.create", { name: "Meera" }, ws);
  await app.open(page, "/", ws);
  await box(page).fill("Original");
  await recipient(page).click();
  await choose(page, "Meera");
  const second = await context.newPage();
  await app.open(second, "/", ws);
  await expect(box(second)).toHaveValue("Original");
  await box(second).fill("Different draft");
  await expect(dialog(page)).toContainText("Your draft changed");
  await expect(confirm(page)).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(box(page)).toHaveValue("Different draft");
  await expect(recipient(page)).toContainText("Chausar");
});

test("Hindi draft picker fits a narrow phone and leaves the default alone", async ({ app, page }, info) => {
  const ws = await app.workspace("नील प्रेस");
  await app.call("agents.create", { name: "मीरा" }, ws);
  await page.setViewportSize({ width: 320, height: 640 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/", ws);
  await box(page).fill("मसौदा देख लें");
  const button = page.getByRole("button", { name: /मसौदे का एजेंट बदलें/ });
  await button.click();
  const picker = page.getByRole("dialog", { name: "मसौदे का एजेंट बदलें" });
  await choose(page, "मीरा");
  await page.screenshot({ path: info.outputPath("picker.png") });
  expect(await picker.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await picker.getByRole("button", { name: "एजेंट बदलें", exact: true }).click();
  await expect(button).toContainText("मीरा के लिए मसौदा");
  await expect(box(page)).toHaveValue("मसौदा देख लें");
  await page.screenshot({ path: info.outputPath("draft.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(1);
  expect(await app.call("briefings.primary", {}, ws)).toMatchObject({ revision: 0 });
});

test("linked evidence, permissions and explicit mentions cannot be reassigned", async ({ app, page }) => {
  const ws = await app.workspace("Cover design");
  const agent = (await app.call("agents.create", { name: "Meera" }, ws)) as Agent;
  await app.open(page, "/", ws);
  const home = { agent: agent.id };
  const key = "chausar.chat-draft.v1." + JSON.stringify([new URL(app.url).host, ws, "home"]);
  const tool = { agent_id: agent.id, server_id: "studio", access_id: "proofs", tool: "read", effect: "read" };
  for (const link of [
    { tool },
    { skill: { agent: agent.id, id: "layout", name: "Layout", revision: "1" } },
    { tab: { id: "tab_cover", profile: "proofs", agent: agent.id, workspace: ws } },
    { replyTo: "msg_cover" },
    { text: "@Meera review the proof" },
    { home: { ...home, update: "expired" }, choice: { provider_id: "openai", model: "proof-only" } },
  ]) {
    const draft = { home, text: "Review the proof", files: [], saved: [], ...link };
    await page.evaluate(({ key, draft }) => localStorage.setItem(key, JSON.stringify(draft)), { key, draft });
    await page.reload();
    await expect(recipient(page)).toContainText("Meera");
    await recipient(page).click();
    await expect(dialog(page)).toContainText(/Remove/);
    await expect(confirm(page)).toBeDisabled();
    await page.keyboard.press("Escape");
    expect(await page.evaluate((key) => JSON.parse(localStorage.getItem(key)!), key)).toMatchObject(draft);
  }
  await page.getByRole("button", { name: "Remove source" }).click();
  await recipient(page).click();
  await expect(dialog(page)).toContainText("The new agent will use its own AI settings.");
  await choose(page, "Chausar");
  await confirm(page).click();
  await expect(recipient(page)).toContainText("Draft for Chausar");
  await expect(box(page)).toHaveValue("Review the proof");
  expect(await page.evaluate((key) => JSON.parse(localStorage.getItem(key)!).choice, key)).toBeNull();
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

test("a separate voice draft stays with its original agent", async ({ page, app }) => {
  const ws = await app.workspace("Print studio");
  await app.call("agents.create", { name: "Meera" }, ws);
  await app.open(page, "/", ws);
  await box(page).fill("Review the paper stock");
  await expect(recipient(page)).toContainText("Chausar");
  await page.getByRole("button", { name: "Voice mode" }).click();
  const voice = page.getByRole("dialog", { name: "Voice mode" });
  await voice.getByRole("button", { name: /Type and listen|Type without a mic/ }).click();
  await voice.getByRole("textbox", { name: "Type a message" }).fill("Voice notes for the lead");
  await expect(page.locator("[data-home-recipient]")).toBeDisabled();
  await page.keyboard.press("Escape");
  await recipient(page).click();
  await choose(page, "Meera");
  await confirm(page).click();
  await expect(recipient(page)).toContainText("Meera");
  await expect(box(page)).toHaveValue("Review the paper stock");
  await page.getByRole("button", { name: "Saved drafts (1)" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Open draft", exact: true }).click();
  await expect(box(page)).toHaveValue("Voice notes for the lead");
  await expect(recipient(page)).toContainText("Chausar");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

for (const stay of [true, false]) {
  test(`a delayed recipient check keeps the Home draft and ${stay ? "its selection" : "focus elsewhere"}`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Cedar Pottery");
    const held: (() => void)[] = [];
    let ready = false;
    let sent = 0;
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        const { op } = JSON.parse(String(raw));
        if (op === "messages.send") sent++;
        if (!ready && op === "briefings.primary") held.push(() => server.send(raw));
        else server.send(raw);
      });
    });
    await app.open(page, "/", ws);
    const draft = box(page);
    const text = "Check last week's estimates";
    await draft.fill(text);
    await draft.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(6, 17, "backward"));
    const other = page.getByRole("button", { name: "Hide sidebar" });
    if (!stay) await other.focus();
    await expect.poll(() => held.length).toBeGreaterThan(0);
    const action = page.getByRole("button", { name: "Send", exact: true });
    await expect(action).toBeDisabled({ timeout: 2000 });
    if (stay) await page.keyboard.press("Enter");
    ready = true;
    for (const send of held) send();
    const ask = page.getByRole("textbox", { name: /Ask Chausar/ });
    await expect(action).toBeEnabled();
    await expect(ask).toHaveValue(text);
    await expect(stay ? ask : other).toBeFocused();
    if (stay) {
      expect(
        await ask.evaluate((el: HTMLTextAreaElement) => [
          el.selectionStart,
          el.selectionEnd,
          el.selectionDirection,
        ]),
      ).toEqual([6, 17, "backward"]);
      await page.keyboard.type("today's");
      await expect(ask).toHaveValue("Check today's estimates");
    }
    expect(sent).toBe(0);
  });
}

test("desktop Today keeps AI details one key away and restores the chosen recipient and model", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Lotus press");
  const model = "gpt-5-fixture";
  fresh.ai.models = ["small-test-1", model];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  await fresh.call("agents.create", { name: "Meera" }, ws);
  await page.addInitScript(
    ({ url, token }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
    },
    { url: fresh.url, token: fresh.token },
  );
  await fresh.open(page, "/", ws);
  const primary = page.locator("[data-home-primary]");
  const ai = page.getByRole("button", { name: /AI for this chat$/ });
  await expect(primary.getByText("Chausar", { exact: true })).toBeVisible();
  await expect(primary).toHaveAccessibleName("Primary agent · Chausar Primary agent and daily updates");
  await expect(ai).toHaveText("OpenAI · Pay per use");
  await expect(ai).toHaveAccessibleName(/small-test-1/);
  await primary.focus();
  await page.keyboard.press("Tab");
  await expect(ai).toBeFocused();
  await page.keyboard.press("Enter");
  const picker = page.getByRole("dialog", { name: "AI for this chat" });
  await expect(picker).toContainText("small-test-1 (provider default)");
  await page.keyboard.press("Escape");
  await expect(ai).toBeFocused();
  await box(page).fill("Check these prices");
  await recipient(page).press("Enter");
  await choose(page, "Meera");
  await confirm(page).click();
  await expect(recipient(page)).toContainText("Draft for Meera");
  await ai.press("Space");
  await picker.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await picker.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: model, exact: true }).click();
  await picker.getByRole("button", { name: "Use for this chat" }).click();
  await expect(ai).toContainText(model);
  await page.reload();
  await expect(box(page)).toHaveValue("Check these prices");
  await expect(recipient(page)).toContainText("Draft for Meera");
  await expect(primary).toHaveAccessibleDescription("Draft for Meera");
  await expect(ai).toContainText(model);
  await page.setViewportSize({ width: 360, height: 680 });
  await expect(ai).toBeVisible();
  await expect(recipient(page)).toBeVisible();
  const composer = page.locator("[data-screen-composer]");
  expect(await composer.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
});
