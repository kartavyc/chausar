import type { Conversation, MessageSent } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const words = {
  en: {
    send: "Send",
    share: "Send and post result in main chat",
    result: "Result from a side chat",
    original: "Open original reply",
  },
  hi: {
    send: "भेजें",
    share: "भेजें और नतीजा मुख्य चैट में दिखाएँ",
    result: "अलग चैट का नतीजा",
    original: "मूल जवाब खोलें",
  },
};

for (const language of ["en", "hi"] as const) {
  test(`${language}: only an opted-in reply appears in the main chat after reload`, async ({
    fresh: app,
    page,
  }) => {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Paper shop");
    const main = (await app.call("conversations.create", { title: "Paper order" }, ws)) as Conversation;
    const side = (await app.call(
      "conversations.create",
      { title: "Envelope sizes", kind: "side", parent_id: main.id },
      ws,
    )) as Conversation;
    const release = Promise.withResolvers<void>();
    const asked = Promise.withResolvers<void>();
    app.ai.asked = [];
    app.ai.turns = [
      { when: "Private draft", steps: [() => ({ text: "Private reply." })] },
      {
        when: "Work to return",
        steps: [
          async () => {
            asked.resolve();
            await release.promise;
            return { text: "The order needs twenty envelopes." };
          },
        ],
      },
    ];
    await page.addInitScript((language) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language }));
    }, language);
    await app.open(page, `/chat/${main.id}`, ws);
    const nav = page
      .getByRole("navigation")
      .filter({ has: page.getByRole("button", { name: /Envelope sizes/ }) });
    await nav.getByRole("button", { name: /Envelope sizes/ }).click();
    const panel = page.getByRole("complementary").filter({ has: page.locator("textarea[data-message]") });
    const box = panel.locator("textarea[data-message]");
    const w = words[language];
    await box.fill("Private draft");
    await panel.getByRole("button", { name: w.send, exact: true }).click();
    await expect(panel.getByText("Private reply.")).toBeVisible();
    expect(await app.call("messages.list", { conversation_id: main.id }, ws)).toEqual([]);
    try {
      await box.fill("Work to return");
      await panel.getByRole("button", { name: w.share }).click();
      await asked.promise;
      await page.goto(`${app.url}/chat/${main.id}`);
      await page.reload();
      await expect(nav).toBeVisible();
      await expect(page.getByText(w.result, { exact: true })).toHaveCount(0);
    } finally {
      release.resolve();
    }
    // The sidebar also previews the last reply of each chat. Count only the
    // messages actually posted to the parent conversation.
    const history = page.getByRole("log").filter({ has: page.getByRole("link", { name: w.original }) });
    const original = history.getByRole("link", { name: w.original });
    await expect(original).toBeVisible();
    await expect(history.getByText("The order needs twenty envelopes.")).toHaveCount(1);
    await expect(history.getByText("Private draft")).toHaveCount(0);
    await expect(history.getByText("Private reply.")).toHaveCount(0);
    await expect(history.getByText("Work to return")).toHaveCount(0);
    await page.reload();
    await expect(original).toHaveCount(1);
    const posted = (await app.call("messages.list", { conversation_id: main.id }, ws)) as unknown[];
    expect(posted).toHaveLength(1);
    expect(JSON.stringify(posted)).not.toMatch(/Private draft|Private reply|Work to return/);
    expect(app.ai.asked).toHaveLength(2);
    await original.click();
    await expect(page).toHaveURL(new RegExp(`/chat/${side.id}\\?message=msg_`));
    await expect(page.getByText("Private reply.")).toBeVisible();
  });
}

test("the queue menu moves one waiting message into a side tab", async ({ fresh: app, page }) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Print shop");
  const main = (await app.call("conversations.create", { title: "Printing" }, ws)) as Conversation;
  const started = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  app.ai.turns = [
    {
      when: "Keep the main work running",
      steps: [
        async () => {
          started.resolve();
          await release.promise;
          return { text: "Main work done." };
        },
      ],
    },
    { when: "Work in parallel", steps: [() => ({ text: "Side work done." })] },
  ];
  const send = (text: string) =>
    app.call("messages.send", { conversation_id: main.id, text, mode: "queue" }, ws) as Promise<MessageSent>;
  try {
    await send("Keep the main work running");
    await started.promise;
    expect((await send("Work in parallel")).delivery).toBe("queued");
    await app.open(page, `/chat/${main.id}`, ws);
    const queue = page.getByRole("region", { name: "Waiting in line" });
    await queue.getByRole("button", { name: "Move", exact: true }).click();
    await page.getByRole("menuitem", { name: "Move to side chat" }).click();
    const panel = page.getByRole("complementary", { name: "Details" });
    await expect(panel.getByText("Side work done.")).toBeVisible();
    await expect(queue).toBeHidden();
    await expect(page.getByRole("navigation", { name: "Side chats" })).toContainText("Work in parallel");
    await expect(page.getByText("Main work done.")).toHaveCount(0);
  } finally {
    release.resolve();
  }
});

test("side tabs keep their chosen order after reload", async ({ app, page }) => {
  const ws = await app.workspace("Stationery");
  const main = (await app.call("conversations.create", { title: "Main order" }, ws)) as Conversation;
  for (const title of ["Labels", "Envelopes"]) {
    await app.call("conversations.create", { title, kind: "side", parent_id: main.id }, ws);
  }
  await app.open(page, `/chat/${main.id}`, ws);
  const tabs = page.getByRole("navigation", { name: "Side chats" }).getByRole("button");
  await expect(tabs).toHaveCount(2);
  const first = await tabs.first().innerText();
  const second = await tabs.last().innerText();
  await tabs.last().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Move tab left" }).click();
  await expect(tabs).toHaveText([second, first]);
  await page.reload();
  await expect(tabs).toHaveText([second, first]);
});
