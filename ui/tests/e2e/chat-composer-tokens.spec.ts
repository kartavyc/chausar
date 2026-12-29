import type { Agent, Conversation, MessageSend, QueuedMessage, Run } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

async function team(app: Stage) {
  const ws = await app.workspace("Poster studio");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const other = (await app.call("agents.create", { name: "Asha" }, ws)) as Agent;
  const selected = (await app.call("agents.create", { name: "Asha Rao", plan_first: false }, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Poster review", agent_ids: [lead.id, other.id, selected.id] },
    ws,
  )) as Conversation;
  await app.call("conversations.pause", { id: chat.id }, ws);
  return { ws, chat, lead, other, selected };
}

test("desktop mentions keep their identity and ordinary text through IME, saved drafts and retries", async ({
  fresh: app,
  page,
}) => {
  const { ws, chat, other, selected } = await team(app);
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  await page.addInitScript(
    ({ url, token }) => Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } }),
    { url: app.url, token: app.token },
  );
  const sends: MessageSend[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "messages.send") {
        sends.push(frame.input);
        if (sends.length === 1) {
          socket.send(
            JSON.stringify({ id: frame.id, error: { code: "conflict", message: "Test request rejected" } }),
          );
          return;
        }
      }
      server.send(raw);
    });
    server.onMessage((raw) => socket.send(raw));
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.locator("textarea[data-message]");
  const option = page.getByRole("option", { name: "Asha Rao", exact: true });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const words = "Check before printing, then share the @Asha Rao note or email studio@example.com.";
  await expect(box).toHaveAccessibleDescription(/Agents in this chat.*Asha.*Asha Rao/);
  await box.fill(words);
  await box.evaluate((input: HTMLTextAreaElement) => input.setSelectionRange(6, 6));
  await box.pressSequentially("@rao");
  await expect(option).toBeVisible();
  await box.press("Shift+ArrowRight");
  await expect(option).toHaveCount(0);
  await box.press("ArrowLeft");
  await expect(option).toBeVisible();
  await box.dispatchEvent("compositionstart");
  await box.dispatchEvent("keydown", { key: "Enter", code: "Enter", isComposing: true });
  await expect(option).toHaveCount(0);
  await expect(button("Remove mention of Asha Rao")).toHaveCount(0);
  expect(sends).toHaveLength(0);
  await box.dispatchEvent("compositionend");
  await expect(option).toBeVisible();
  await box.press("Tab");
  await expect(button("Remove mention of Asha Rao")).toBeVisible();
  await expect(box).toHaveValue(words);
  await expect(box).toBeFocused();
  expect(await box.evaluate((input: HTMLTextAreaElement) => input.selectionStart)).toBe(6);
  await page.locator('[data-screen-composer] input[type="file"]').setInputFiles({
    name: "proof.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("Poster proof"),
  });
  await expect(button("Remove proof.txt")).toBeVisible();
  await button("More actions").click();
  await expect(page.getByRole("menuitem", { name: /^Set aside/ })).toBeEnabled();
  await page.getByRole("menuitem", { name: /^Set aside/ }).click();
  await page.reload();
  await button("More actions").click();
  await page.getByRole("menuitem", { name: "Saved drafts (1)" }).click();
  await expect(page.getByRole("dialog")).toContainText("@Asha Rao");
  await expect(page.getByRole("dialog")).toContainText("proof.txt");
  await button("Open draft").click();
  await app.call("agents.update", { id: selected.id, name: "Rao Studio" }, ws);
  await app.call("agents.update", { id: other.id, name: "Asha Rao" }, ws);
  await expect(
    page.getByRole("status").filter({ hasText: "This agent is now named Rao Studio." }),
  ).toBeVisible();
  await expect(button("Remove mention of Asha Rao")).toBeVisible();
  await expect(button("Send")).toBeDisabled();
  await box.press("Enter");
  expect(sends).toHaveLength(0);
  await button("Use Rao Studio").click();
  await expect(button("Remove mention of Rao Studio")).toBeVisible();
  await expect(box).toBeFocused();
  await box.press("Enter");
  await expect(page.getByText("Test request rejected", { exact: true })).toBeVisible();
  await expect(button("Remove mention of Rao Studio")).toBeVisible();
  await expect(box).toHaveValue(words);
  await box.press("Enter");
  await expect.poll(() => sends.length).toBe(2);
  expect(sends[0]).toEqual(sends[1]);
  expect(sends[1]).toMatchObject({ text: words, to: [selected.id], expected_agents: chat.agent_ids });
  expect(sends[1]?.files).toHaveLength(1);
  await expect
    .poll(async () => (await app.call("messages.queue", { conversation_id: chat.id }, ws)) as QueuedMessage[])
    .toMatchObject([{ text: words }]);
  app.ai.turns.push({ when: words, steps: [() => ({ text: "Poster proof checked." })] });
  await app.call("conversations.resume", { id: chat.id }, ws);
  await expect
    .poll(async () => (await app.call("runs.list", { conversation_id: chat.id }, ws)) as Run[])
    .toMatchObject([{ agent_id: selected.id, state: "done" }]);
});

test("reviewing a changed team keeps an unavailable chip blocked until it is removed", async ({
  app,
  page,
}) => {
  const { ws, chat, lead, other, selected } = await team(app);
  let sends = 0;
  page.on("websocket", (socket) =>
    socket.on("framesent", (frame) => {
      if (JSON.parse(String(frame.payload)).op === "messages.send") sends++;
    }),
  );
  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.locator("textarea[data-message]");
  await box.fill("Review the poster @rao");
  await page.getByRole("option", { name: "Asha Rao", exact: true }).click();
  const send = page.getByRole("button", { name: "Send", exact: true });
  await expect(send).toBeEnabled();
  await app.call(
    "conversations.update",
    { id: chat.id, agent_ids: [lead.id, other.id], expected_agents: chat.agent_ids },
    ws,
  );
  await page.getByRole("button", { name: "Use current team", exact: true }).click();
  await expect(page.getByText(/A mentioned agent is unavailable/)).toBeVisible();
  await expect(send).toBeDisabled();
  await box.press("Enter");
  expect(sends).toBe(0);
  await page.getByRole("button", { name: "Remove mention of " + selected.name, exact: true }).click();
  await expect(box).toHaveValue("Review the poster ");
  await expect(send).toBeEnabled();
});

test("Hindi composer restores an unavailable mention and leaves the original text on removal", async ({
  app,
  page,
}) => {
  const { ws } = await team(app);
  const recipient = (await app.call("agents.create", { name: "मीरा स्टूडियो" }, ws)) as Agent;
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]");
  const words = "पोस्टर की जाँच करें ";
  await box.fill(words + "@मीरा");
  await expect(page.getByRole("option", { name: recipient.name, exact: true })).toBeVisible();
  await box.press("Tab");
  await expect(page.getByRole("list", { name: "उल्लेख किए गए एजेंट" })).toContainText(recipient.name);
  await page.reload();
  const remove = page.getByRole("button", { name: `${recipient.name} का उल्लेख हटाएँ` });
  await expect(remove).toBeVisible();
  await app.call("agents.remove", { id: recipient.id }, ws);
  await expect(remove).toHaveAccessibleDescription(
    "जिस एजेंट का उल्लेख किया है, वह यहाँ उपलब्ध नहीं है। आगे बढ़ने के लिए वह उल्लेख हटाएँ।",
  );
  const send = page.locator("[data-screen-composer]").getByRole("button", { name: "भेजें", exact: true });
  await expect(send).toBeDisabled();
  await remove.focus();
  await remove.press("Enter");
  await expect(box).toBeFocused();
  await expect(box).toHaveValue(words);
  await expect(send).toBeEnabled();
});
