import { createServer } from "node:http";
import type { ChatJobs, Conversation, Provider, Run } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";

const model = "gpt-5-fixture";
const choice = { provider_id: "openai", model, effort: "high" };
const chat = (app: Stage, ws: string, id: string) =>
  app.call("conversations.get", { id }, ws) as Promise<Conversation>;

test.beforeEach(async ({ fresh }) => {
  fresh.ai.models = ["small-test-1", model];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
});

test("a saved side chat keeps a draft and revises only its own queued AI", async ({ fresh, page }, info) => {
  const ws = await fresh.workspace("Stationery studio");
  const main = (await fresh.call("conversations.create", { title: "Main plans" }, ws)) as Conversation;
  const initial = { provider_id: "openai", model: "small-test-1", effort: null };
  await fresh.call("conversations.choose_ai", { id: main.id, choice: initial }, ws);
  await fresh.open(page, "/chat/" + main.id, ws);
  const draft = page.getByRole("textbox", { name: /Message Chausar/ }).first();
  await draft.fill("Leave this in the main chat");
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "New side chat" }).click();
  const create = page.getByRole("dialog", { name: "New side chat" });
  await create.getByLabel("Name", { exact: true }).fill("Envelope sizes");
  await create.getByRole("button", { name: "Open side chat" }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  const button = panel.getByRole("button", { name: /AI for this side chat$/ });
  await expect(button).toBeVisible();
  const side = ((await fresh.call("conversations.list", {}, ws)) as Conversation[]).find(
    (c) => c.kind === "side",
  )!;
  expect(side.parent_id).toBe(main.id);
  expect(side.choice ?? null).toBeNull();
  await fresh.call("conversations.pause", { id: main.id }, ws);
  await fresh.call("messages.send", { conversation_id: main.id, text: "Held in main" }, ws);
  await fresh.call("conversations.schedule_ai", { id: main.id, previous: initial, next: { choice } }, ws);
  const sideDraft = panel.getByRole("textbox", { name: /Message Chausar/ });
  await sideDraft.fill("Only in the side chat");
  await button.click();
  const dialog = page.getByRole("dialog", { name: "AI for this side chat" });
  await expect(dialog).toContainText("Only this side chat changes");
  await dialog.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await dialog.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: model }).click();
  await dialog.getByRole("combobox", { name: "How much it thinks" }).click();
  await page.getByRole("option", { name: "A lot", exact: true }).click();
  await dialog.getByRole("button", { name: "Use for this chat" }).click();
  await expect(button).toContainText("A lot");
  expect((await chat(fresh, ws, side.id)).choice).toEqual(choice);
  await fresh.call("conversations.pause", { id: side.id }, ws);
  await fresh.call(
    "messages.send",
    { conversation_id: side.id, text: "Only the original choice should answer" },
    ws,
  );
  const tab = page
    .getByRole("navigation", { name: "Side chats" })
    .getByRole("button", { name: /Envelope sizes/ });
  await expect(tab).toContainText("1 queued message");
  await button.click();
  await dialog.getByRole("button", { name: "Choose next AI" }).click();
  await dialog.getByRole("button", { name: "Return to agent settings" }).click();
  await dialog.getByRole("button", { name: "Schedule change" }).click();
  await expect(tab).toHaveAccessibleName(/AI change scheduled/);
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(draft).toHaveValue("Leave this in the main chat");
  await tab.click();
  await expect(sideDraft).toHaveValue("Only in the side chat");
  await expect(button).toHaveAccessibleName(/After the queue clears · Agent settings/);
  await button.click();
  await dialog.getByRole("button", { name: "Change next AI" }).click();
  await dialog.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await dialog.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: "small-test-1" }).click();
  await dialog.getByRole("button", { name: "Schedule change" }).click();
  await expect(button).toHaveAccessibleName(/After the queue clears.*small-test-1/);
  await page.screenshot({ path: info.outputPath("two-queues.png") });
  expect((await chat(fresh, ws, main.id)).next_ai?.choice).toEqual(choice);
  expect((await chat(fresh, ws, main.id)).choice).toEqual(initial);
  fresh.ai.asked = [];
  await fresh.call("conversations.resume", { id: side.id }, ws);
  await expect.poll(async () => (await chat(fresh, ws, side.id)).choice).toEqual(initial);
  await expect(panel.getByRole("article", { name: "Chausar said" })).toContainText(model);
  expect(fresh.ai.asked.map((body) => body.model)).toEqual([model]);
  await expect(tab).not.toHaveAccessibleName(/scheduled/);
  await expect(sideDraft).toHaveValue("Only in the side chat");
  expect(await chat(fresh, ws, main.id)).toMatchObject({ choice: initial, queued: 1, next_ai: { choice } });
  await panel.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Archive", exact: true }).click();
  await expect(tab).toHaveCount(0);
  await expect(draft).toHaveValue("Leave this in the main chat");
  expect((await chat(fresh, ws, side.id)).state).toBe("archived");
});

test("a rate limit, a backup and a proven reply from the original provider stay in one side chat", async ({
  fresh,
  page,
}, info) => {
  const ws = await fresh.workspace("Paper samples");
  let limited = false;
  let attempts = 0;
  const service = createServer(async (req, res) => {
    if (!req.url?.endsWith("/chat/completions")) return res.writeHead(404).end();
    for await (const _ of req) {
      /* discard */
    }
    attempts++;
    if (limited)
      return res
        .writeHead(429, { "content-type": "application/json" })
        .end(JSON.stringify({ error: { code: "quota_exceeded", message: "Rate limit per day" } }));
    const reply = {
      model: "paper-1",
      choices: [
        {
          index: 0,
          delta: { role: "assistant", content: "The paper desk answered." },
          finish_reason: "stop",
        },
      ],
    };
    res
      .writeHead(200, { "content-type": "text/event-stream" })
      .end("data: " + JSON.stringify(reply) + "\n\ndata: [DONE]\n\n");
  });
  const port = await listenLocal(service, 0);
  try {
    const primary = (await fresh.call(
      "providers.add",
      {
        name: "Paper desk",
        base_url: "http://127.0.0.1:" + port + "/v1",
        key: KEYS.good,
        manual_model: "paper-1",
      },
      ws,
    )) as Provider;
    await fresh.call("providers.allow_work", { id: primary.id, allowed: true }, ws);
    await fresh.call("providers.set_fallback", { providers: [{ id: "openai", model }] }, ws);
    const main = (await fresh.call("conversations.create", { title: "Main" }, ws)) as Conversation;
    const side = (await fresh.call(
      "conversations.create",
      { parent_id: main.id, kind: "side", title: "Samples" },
      ws,
    )) as Conversation;
    const sibling = (await fresh.call(
      "conversations.create",
      { parent_id: main.id, kind: "side", title: "Pricing" },
      ws,
    )) as Conversation;
    await fresh.call("conversations.choose_ai", { id: sibling.id, choice }, ws);
    await fresh.open(page, "/chat/" + side.id, ws);
    const pick = page.getByRole("button", { name: /AI for this side chat$/ });
    await pick.click();
    await page.getByRole("combobox", { name: "AI", exact: true }).click();
    await page.getByRole("option", { name: "Paper desk", exact: true }).click();
    await page.getByRole("button", { name: "Use for this chat" }).click();
    await expect(pick).toContainText("Paper desk");
    const send = async (text: string, n: number) => {
      await fresh.call("messages.send", { conversation_id: side.id, text }, ws);
      await expect
        .poll(async () =>
          ((await fresh.call("runs.list", { conversation_id: side.id }, ws)) as Run[]).map((r) => r.state),
        )
        .toEqual(Array(n).fill("done"));
    };
    limited = true;
    await send("Review samples", 1);
    await pick.click();
    const history = page.getByRole("list", { name: "Recent AI replies" });
    await page.getByRole("button", { name: "Recent AI replies" }).click();
    await expect(history).toContainText("Backup reply after Paper desk could not answer.");
    await expect(history).toContainText(model);
    await expect(history).not.toContainText("answered again");
    await page.keyboard.press("Escape");
    limited = false;
    await send("Review envelopes", 2);
    expect(attempts).toBe(3);
    expect((await chat(fresh, ws, side.id)).choice?.provider_id).toBe(primary.id);
    expect((await chat(fresh, ws, main.id)).choice ?? null).toBeNull();
    expect((await chat(fresh, ws, sibling.id)).choice).toEqual(choice);
    await fresh.call(
      "conversations.choose_ai",
      { id: side.id, previous: { provider_id: primary.id }, choice },
      ws,
    );
    await page.setViewportSize({ width: 390, height: 844 });
    await page.reload();
    await expect(pick).toContainText(model);
    await pick.click();
    await page.getByRole("button", { name: "Recent AI replies" }).click();
    const replies = history.getByRole("listitem");
    await expect(replies).toHaveCount(2);
    await expect(replies.first()).toContainText("Paper desk · paper-1");
    await expect(replies.first()).toContainText("answered again after a backup reply");
    await expect(replies.last()).toContainText("Backup reply after Paper desk");
    await history.scrollIntoViewIfNeeded();
    expect(await history.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("actual-providers.png") });
    await page.keyboard.press("Escape");
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    await page.reload();
    await page.getByRole("button", { name: /इस अलग चैट का AI$/ }).click();
    await page.getByRole("button", { name: "AI के हाल के जवाब" }).click();
    await expect(page.getByRole("list", { name: "AI के हाल के जवाब" })).toContainText("फिर से जवाब दिया");
    expect(await page.getByRole("dialog").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  } finally {
    service.close();
    service.closeAllConnections();
  }
});

test("a delegated work chat shows its own reply history without a model editor", async ({ fresh, page }) => {
  const ws = await fresh.workspace("Delivery");
  const main = (await fresh.call("conversations.create", {}, ws)) as Conversation;
  await fresh.call("conversations.choose_ai", { id: main.id, choice }, ws);
  await fresh.call(
    "tasks.create",
    { title: "Proofread labels", agent_id: main.agent_ids[0], about: { type: "conversation", id: main.id } },
    ws,
  );
  const jobs = async () => ((await fresh.call("tasks.chat_jobs", { id: main.id }, ws)) as ChatJobs).jobs;
  await expect.poll(async () => (await jobs())[0]?.state).toBe("done");
  const work = (await jobs())[0]!;
  await fresh.open(page, "/chat/" + work.conversation_id, ws);
  await page.getByRole("button", { name: "Recent AI replies" }).click();
  const dialog = page.getByRole("dialog", { name: "Recent AI replies" });
  await expect(dialog.getByRole("list")).toContainText("small-test-1");
  await expect(dialog.getByRole("combobox")).toHaveCount(0);
  expect((await chat(fresh, ws, main.id)).choice).toEqual(choice);
});

test("on a narrow Hindi screen a group starts a saved side chat for just the selected agent", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Group stationery");
  const add = async (name: string) =>
    ((await fresh.call("agents.create", { name }, ws)) as { id: string }).id;
  const ids = [await add("Meena"), await add("Tara")];
  const group = (await fresh.call(
    "conversations.create",
    { kind: "group", agent_ids: ids },
    ws,
  )) as Conversation;
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 844 });
  await fresh.open(page, "/chat/" + group.id, ws);
  await page.getByRole("button", { name: "इस बातचीत के लिए और" }).click();
  await page.getByRole("menuitem", { name: "नई अलग चैट" }).click();
  const dialog = page.getByRole("dialog", { name: "नई अलग चैट" });
  await dialog.getByRole("textbox").fill("नमूने");
  const open = dialog.getByRole("button", { name: "अलग चैट खोलें" });
  await expect(open).toBeDisabled();
  await dialog.getByRole("combobox").click();
  await page.getByRole("option", { name: "Tara" }).click();
  await open.click();
  await page.getByRole("button", { name: /इस अलग चैट का AI$/ }).click();
  const picker = page.getByRole("dialog", { name: "इस अलग चैट का AI" });
  await expect(picker).toContainText("मुख्य चैट");
  await expect(picker.getByRole("button", { name: "इंस्टॉल किया हुआ AI जाँचें" })).toBeVisible();
  expect(await picker.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const side = ((await fresh.call("conversations.list", {}, ws)) as Conversation[]).find(
    (c) => c.kind === "side",
  );
  expect(side).toMatchObject({ parent_id: group.id, agent_ids: [ids[1]], title: "नमूने" });
  expect((await chat(fresh, ws, group.id)).agent_ids).toEqual(ids);
  expect(await fresh.call("runs.list", {}, ws)).toEqual([]);
});
