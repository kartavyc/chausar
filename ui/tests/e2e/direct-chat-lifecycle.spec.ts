import type { Page } from "@playwright/test";
import type { Agent, Conversation, ConversationContext, Message } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const editor = (page: Page) => page.locator("textarea[data-message]");
const more = (page: Page) => page.getByRole("button", { name: "More for this conversation" });

async function setup(app: Stage, page: Page) {
  const ws = await app.workspace("Sample design studio");
  const agent = (await app.call("agents.create", { name: "Rhea" }, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Sample welcome pack", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  // The real desktop React routes and engine, with the native window bridge stubbed.
  await page.addInitScript(
    ({ url, token, ws }) => {
      sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, ws);
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: { core: { invoke: async () => null }, event: { listen: async () => () => {} } },
      });
    },
    { url: app.url, token: app.token, ws },
  );
  await page.goto(app.url + "/chat/" + chat.id);
  await expect(editor(page)).toBeVisible();
  const messages = () => app.call("messages.list", { conversation_id: chat.id }, ws) as Promise<Message[]>;
  const finish = async (text: string) => {
    const { run_id } = (await app.call("messages.send", { conversation_id: chat.id, text }, ws)) as {
      run_id: string;
    };
    await expect
      .poll(async () => (await app.call("runs.get", { id: run_id }, ws)) as object)
      .toMatchObject({
        state: "done",
      });
  };
  return { ws, agent, chat, messages, finish };
}

test("New chat resets the provider context in place and leaves the old transcript searchable", async ({
  app,
  page,
}) => {
  const { ws, chat, messages, finish } = await setup(app, page);
  const earlier = "Juniper booklet was the earlier plan";
  const fresh = "Please start the sample launch checklist";
  app.ai.asked = [];
  app.ai.turns = [
    { when: earlier, steps: [() => ({ text: "The original sample plan is ready." })] },
    { when: fresh, steps: [() => ({ text: "The new sample checklist is ready." })] },
  ];
  await finish(earlier);
  await expect(page.getByText("The original sample plan is ready.", { exact: true })).toBeVisible();
  await expect
    .poll(async () => ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).active)
    .toHaveLength(0);
  expect(JSON.stringify(app.ai.asked)).toContain(earlier);

  await more(page).click();
  await page.getByRole("menuitem", { name: "New chat", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Start fresh in this chat?" })
    .getByRole("button", { name: "New chat" })
    .click();
  await expect(page.getByText("New chat started here", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(app.url + "/chat/" + chat.id);
  await expect(page.getByText(earlier, { exact: true })).toBeVisible();

  await finish(fresh);
  await expect(page.getByText("The new sample checklist is ready.", { exact: true })).toBeVisible();
  const request = JSON.stringify(app.ai.asked.at(-1));
  expect(request).toContain(fresh);
  expect(request).not.toContain(earlier);
  expect(request).not.toContain("The original sample plan is ready.");
  const hits = await app.call("messages.search", { query: "Juniper booklet", conversation_id: chat.id }, ws);
  expect(hits).toMatchObject([{ conversation_id: chat.id }]);
  expect(await messages()).toHaveLength(5);
});

for (const method of ["Compact now", "/compact"]) {
  test(`${method} finishes through the provider and the next reply uses the saved summary`, async ({
    app,
    page,
  }) => {
    const { ws, chat, finish, messages } = await setup(app, page);
    const oldest = "Birch leaflet is the original brief";
    const newest = "Keep the existing cover exact";
    const summary = "The leaflet uses the revised Birch layout.";
    app.ai.turns = [{ when: "Write the new summary of all of it.", steps: [() => ({ text: summary })] }];
    // Enough earlier history to fold while keeping the newest owner request verbatim.
    await finish(`${oldest}. ${"Sample leaflet line. ".repeat(855)}`);
    await finish(`${newest}. ${"Sample cover detail. ".repeat(850)}`);
    const before = await messages();
    app.ai.asked = [];
    if (method === "/compact") {
      await editor(page).fill(" /compact ");
      await expect(page.getByText(/Shorten chat history when this chat is idle/)).toBeVisible();
      await editor(page).press("Enter");
      await expect(
        page.getByText("History shortened. Your messages stay here.", { exact: true }),
      ).toBeVisible();
      await expect(editor(page)).toHaveValue("");
    } else {
      await more(page).click();
      await page.getByRole("menuitem", { name: "Chat history and AI usage" }).click();
      const usage = page.getByRole("dialog", { name: "Chat history and AI usage" });
      await usage.getByRole("button", { name: "Compact now" }).click();
      await expect(usage.getByRole("status")).toContainText("History shortened. Your messages stay here.");
      await page.keyboard.press("Escape");
    }
    const request = JSON.stringify(app.ai.asked.at(0));
    expect(request).toContain(oldest);
    expect(request).not.toContain(newest);
    expect(app.ai.asked).toHaveLength(1);
    const context = (await app.call("conversations.context", { id: chat.id }, ws)) as ConversationContext;
    expect(context.summary).toBe(summary);
    expect(context.messages_summarised).toBeGreaterThan(0);
    expect(await messages()).toEqual(before);

    await finish("Check the revised plan");
    const next = JSON.stringify(app.ai.asked.at(-1));
    expect(next).toContain(summary);
    expect(next).toContain(newest);
    expect(next).not.toContain(oldest);
  });
}

test("a bare /compact in an empty chat never reaches the provider, ordinary text still does", async ({
  app,
  page,
}) => {
  const { messages } = await setup(app, page);
  const before = await messages();
  app.ai.asked = [];
  await editor(page).pressSequentially("/compa");
  await page.getByRole("option", { name: /\/compact/ }).click();
  await expect(editor(page)).toHaveValue("/compact");
  await page.locator('input[type="file"][multiple]').setInputFiles({
    name: "proof.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("Sample draft"),
  });
  await expect(page.getByText(/Use \/compact on its own/)).toBeVisible();
  await editor(page).press("Enter");
  await expect(editor(page)).toHaveValue("/compact");
  expect(await messages()).toEqual(before);
  await page.getByRole("button", { name: "Remove proof.txt" }).click();
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByText("There is no more history to shorten.", { exact: true })).toBeVisible();
  await expect(editor(page)).toHaveValue("");
  expect(await messages()).toEqual(before);
  expect(app.ai.asked).toEqual([]);
  const text = "/compact is the example to explain";
  await editor(page).fill(text);
  await editor(page).press("Enter");
  await expect.poll(() => JSON.stringify(app.ai.asked)).toContain(text);
});

for (const followup of [false, true]) {
  test(
    followup
      ? "/compact keeps a waiting prompt separate"
      : "/compact runs when the chat goes idle without a follow-up",
    async ({ app, page }) => {
      const { ws, chat, messages, finish } = await setup(app, page);
      await finish("The first design. " + "Sample packaging details. ".repeat(780));
      await finish("Keep this version. " + "Latest packaging details. ".repeat(780));
      const before = await messages();
      const working = "Review sample box stock";
      const waiting = "Then check sample dimensions";
      const summary = "Use the original packing slip.";
      const release = Promise.withResolvers<void>();
      let opened = false;
      app.ai.asked = [];
      app.ai.turns = [
        {
          when: working,
          steps: [
            async () => {
              opened = true;
              await release.promise;
              return { text: "Sample review complete." };
            },
          ],
        },
        { when: "Write the new summary of all of it.", steps: [() => ({ text: summary })] },
        { when: waiting, steps: [() => ({ text: "Dimensions verified." })] },
      ];
      const chatInput = { conversation_id: chat.id };
      const context = () =>
        app.call("conversations.context", { id: chat.id }, ws) as Promise<ConversationContext>;
      try {
        await app.call("messages.send", { ...chatInput, text: working }, ws);
        await expect.poll(() => opened).toBe(true);
        if (followup) await app.call("messages.send", { ...chatInput, text: waiting, mode: "queue" }, ws);
        await editor(page).fill("/compact");
        await editor(page).press("Enter");
        await expect(
          page.getByText("Request queued. Your messages stay here.", { exact: true }),
        ).toBeVisible();
        expect((await context()).agents[0]?.compact_next).toBe(true);
        expect(app.ai.asked).toHaveLength(1);
        expect(await app.call("conversations.get", { id: chat.id }, ws)).toMatchObject({
          queued: followup ? 1 : 0,
        });
      } finally {
        release.resolve();
      }
      await expect(
        page.getByText("History shortened. Your messages stay here.", { exact: true }),
      ).toBeVisible();
      await expect.poll(async () => (await context()).summary).toBe(summary);
      expect((await context()).agents[0]?.compact_next).toBe(false);
      const compactRequest = JSON.stringify(app.ai.asked[1]);
      expect(compactRequest).toContain("The first design.");
      expect(compactRequest).not.toContain(working);
      expect(compactRequest).not.toContain(waiting);
      if (followup) {
        await expect(page.getByText("Dimensions verified.", { exact: true })).toBeVisible();
        expect(JSON.stringify(app.ai.asked[2])).toContain(waiting);
        expect(JSON.stringify(app.ai.asked[2])).toContain(summary);
      }
      expect(app.ai.asked).toHaveLength(followup ? 3 : 2);
      expect(JSON.stringify(app.ai.asked)).not.toContain("/compact");
      expect(JSON.stringify(await messages())).not.toContain("/compact");
      expect(await messages()).toHaveLength(before.length + (followup ? 4 : 2));
    },
  );
}

test("desktop agent history deletes a chat while its provider is still working", async ({ app, page }) => {
  const { ws, agent, chat, finish } = await setup(app, page);
  const initial = "Sample paper stock has been recorded";
  await finish(initial);
  const inProgress = "Hold open this sample review";
  let opened = false;
  let disconnected = false;
  const allowReply = Promise.withResolvers<void>();
  app.ai.turns = [
    {
      when: inProgress,
      steps: [
        async (_, signal) => {
          signal.addEventListener(
            "abort",
            () => {
              disconnected = true;
            },
            { once: true },
          );
          opened = true;
          await allowReply.promise;
          return { text: "This late answer must not come back." };
        },
      ],
    },
  ];
  try {
    await app.call("messages.send", { conversation_id: chat.id, text: inProgress }, ws);
    await expect.poll(() => opened).toBe(true);
    const active = (await app.call("conversations.get", { id: chat.id }, ws)) as Conversation;
    expect(active.active[0]?.state).toBe("working");
    await page.goto(app.url + "/agents/" + agent.id + "?tab=details");
    await page.getByRole("button", { name: "More", exact: true }).last().click();
    await page.getByRole("menuitem", { name: "Chat history" }).click();
    const history = page.getByRole("dialog", { name: "Chat history", exact: true });
    await history.getByRole("button", { name: "History and AI usage for Sample welcome pack" }).click();
    await page
      .getByRole("dialog", { name: "Chat history and AI usage" })
      .getByRole("button", { name: "Delete chat" })
      .click();
    const confirm = page.getByRole("dialog", { name: "Delete this conversation?" });
    await expect(confirm).toContainText("Current replies will stop and queued messages will be removed.");
    await confirm.getByRole("button", { name: "Delete chat" }).click();
    await expect.poll(() => disconnected).toBe(true);
    await expect(history.getByText("Sample welcome pack", { exact: true })).toHaveCount(0);
    await expect(app.call("conversations.get", { id: chat.id }, ws)).rejects.toThrow();
    expect(await app.call("messages.search", { query: initial }, ws)).toEqual([]);
    expect(await app.call("agents.get", { id: agent.id }, ws)).toMatchObject({ id: agent.id });
  } finally {
    allowReply.resolve();
  }
});

test("ordinary chat deletion asks again when another window changes the chat", async ({ app, page }) => {
  const ws = await app.workspace("Paper orders");
  const { id } = (await app.call("conversations.create", { title: "First quotation" }, ws)) as { id: string };
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Delete", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Delete this conversation?" });
  const remove = dialog.getByRole("button", { name: "Delete chat", exact: true });
  await expect(remove).toBeEnabled();
  await expect(dialog).toContainText("First quotation");
  await app.call("conversations.update", { id, title: "Confirmed order" }, ws);
  await remove.click();
  await expect(dialog.getByRole("button", { name: "Review again" })).toBeVisible();
  await expect(remove).toHaveCount(0);
  expect(await app.call("conversations.get", { id }, ws)).toMatchObject({ title: "Confirmed order" });
  await dialog.getByRole("button", { name: "Review again" }).click();
  await expect(dialog).toContainText("Confirmed order");
  await expect(remove).toBeEnabled();
  await remove.click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => new URL(page.url()).pathname).not.toBe("/chat/" + id);
  await expect(app.call("conversations.get", { id }, ws)).rejects.toThrow();
});
