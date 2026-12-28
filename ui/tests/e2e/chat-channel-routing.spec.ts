import type { Page } from "@playwright/test";
import type { Agent, Conversation, Message, Pairing, Run } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

const english = {
  review: "Review who will answer",
  choose: "Ask the lead to choose",
  send: "Send request",
  headline: "Leela chose these recipients.",
  request: "Check the poster layout and workshop audience.",
  layoutReason: "Asha reviews poster layouts.",
  audienceReason: "Ravi researches workshop audiences.",
  layoutReply: "Align the title with the left edge.",
  audienceReply: "Use examples for first-time visitors.",
};
const hindi: typeof english = {
  review: "देखें कि कौन जवाब देगा",
  choose: "मुख्य एजेंट से चुनने को कहें",
  send: "अनुरोध भेजें",
  headline: "Leela ने जवाब देने के लिए इन्हें चुना।",
  request: "पोस्टर की बनावट और कार्यशाला के दर्शकों की जाँच करें।",
  layoutReason: "आशा पोस्टर की बनावट जाँचती हैं।",
  audienceReason: "रवि कार्यशाला के दर्शकों पर शोध करते हैं।",
  layoutReply: "शीर्षक बाएँ किनारे के साथ रखें।",
  audienceReply: "पहली बार आने वालों के लिए उदाहरण दें।",
};

const editor = (page: Page) => page.locator("textarea[data-message]");
const selectionGuide = "Choose which team members should answer this request";

async function channel(app: Stage) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Paper workshop");
  const add = async (name: string, role: string) =>
    (await app.call(
      "agents.create",
      { name, role, provider_id: "openai", wait_for_ai: true, plan_first: false, skills: ["@none"] },
      ws,
    )) as Agent;
  const lead = await add("Leela", "Workshop lead");
  const layout = await add("Asha", "Poster design");
  const audience = await add("Ravi", "Audience research");
  const { id } = (await app.call(
    "conversations.create",
    { title: "Workshop planning", agent_ids: [lead.id, layout.id, audience.id] },
    ws,
  )) as Conversation;
  const messages = async () => (await app.call("messages.list", { conversation_id: id }, ws)) as Message[];
  const runs = async () => (await app.call("runs.list", { conversation_id: id }, ws)) as Run[];
  app.ai.asked = [];
  app.ai.seen = [];
  return { ws, id, add, lead, layout, audience, messages, runs };
}

async function openChannel(app: Stage, page: Page, room: Awaited<ReturnType<typeof channel>>) {
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url());
    return url.origin === app.url ? route.continue() : route.abort();
  });
  await app.open(page, "/chat/" + room.id, room.ws);
  await expect(editor(page)).toBeVisible();
}

async function openReview(page: Page, copy: typeof english, request = copy.request) {
  await editor(page).fill(request);
  await page.getByRole("button", { name: copy.review, exact: true }).click();
  const dialog = page.getByRole("dialog", { name: copy.review });
  await expect(dialog.getByText(request, { exact: true })).toBeVisible();
  return dialog;
}

test("a human-only team post with mentions starts no model requests or runs", async ({
  fresh: app,
  page,
}) => {
  const room = await channel(app);
  const { code } = (await app.call("devices.pair_start", {
    role: "member",
    workspaces: [room.ws],
  })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Mina" }),
  });
  expect(paired.ok).toBe(true);
  expect(await paired.json()).toHaveProperty("ok.token");

  await openChannel(app, page, room);
  await page.getByRole("radio", { name: "Team post" }).click();
  const notice = "The workshop starts at nine. @Asha @everyone";
  await page.getByRole("textbox", { name: "Write a team post" }).fill(notice);
  await page.getByRole("button", { name: "Post to team" }).click();
  await expect(page.getByRole("article").filter({ hasText: notice })).toBeVisible();
  expect(await room.messages()).toHaveLength(1);
  expect(await room.runs()).toEqual([]);
  expect(app.ai.seen).toEqual([]);
  expect(app.ai.asked).toEqual([]);
});

test("a named specialist bypasses the lead review and answers alone", async ({ fresh: app, page }) => {
  const room = await channel(app);
  const request = "@Ravi check the workshop audience.";
  const reply = "Invite first-time visitors.";
  app.ai.turns.push({ when: request, steps: [() => ({ text: reply })] });

  await openChannel(app, page, room);
  const dialog = await openReview(page, english, request);
  await dialog.getByRole("button", { name: english.choose }).click();
  await expect(
    dialog.getByText("This request already has a recipient. The lead’s AI was not used."),
  ).toBeVisible();
  expect(app.ai.seen).toEqual([]);
  expect(await room.messages()).toEqual([]);
  expect(await room.runs()).toEqual([]);

  await dialog.getByRole("button", { name: english.send }).click();
  await expect(
    page.getByRole("article", { name: "Ravi said" }).getByText(reply, { exact: true }),
  ).toBeVisible();
  await expect.poll(room.runs).toMatchObject([{ agent_id: room.audience.id, state: "done" }]);
  expect(app.ai.asked).toHaveLength(1);
  expect(JSON.stringify(app.ai.asked)).not.toContain(selectionGuide);
});

const recovery = {
  en: {
    ...english,
    sendMessage: "Send",
    saved: "Saved drafts (1)",
    open: "Open draft",
    retry: "Retry original send",
    pending: "Delivery was not confirmed. Check the conversation before sending again.",
    reopened: "Delivery was not confirmed. Retry with the original team or set this draft aside.",
  },
  hi: {
    ...hindi,
    sendMessage: "भेजें",
    saved: "सहेजे ड्राफ़्ट (1)",
    open: "ड्राफ़्ट खोलें",
    retry: "उसी टीम को फिर से भेजें",
    pending: "संदेश पहुँचने की पुष्टि नहीं हुई। फिर से भेजने से पहले बातचीत जाँचें।",
    reopened: "संदेश पहुँचने की पुष्टि नहीं हुई। उसी टीम को फिर से भेजें या यह ड्राफ़्ट अलग रखें।",
  },
};

for (const [locale, copy] of Object.entries(recovery)) {
  test(`a reopened routing draft recovers the original admission after the roster changes (${locale})`, async ({
    fresh: app,
    page,
  }) => {
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, theme: "dark" }));
    }, locale);
    const room = await channel(app);
    const observer = await room.add("Mina", "Workshop supplies");
    const remaining = [room.lead.id, room.layout.id, room.audience.id];
    const originalRoster = [...remaining, observer.id];
    await app.call("conversations.update", { id: room.id, agent_ids: originalRoster }, room.ws);
    const settings = (await app.call("conversations.channel", { id: room.id }, room.ws)) as object;
    await app.call("conversations.set_channel", { ...settings, automatic_routing: true }, room.ws);
    const picks = [
      { agent_id: room.layout.id, reason: copy.layoutReason },
      { agent_id: room.audience.id, reason: copy.audienceReason },
    ];
    app.ai.turns.push({
      when: copy.request,
      steps: [
        () => {
          const input = JSON.stringify(app.ai.asked?.at(-1)?.input);
          if (input.includes(selectionGuide)) return { text: JSON.stringify({ picks }) };
          return { text: input.includes("You are Asha") ? copy.layoutReply : copy.audienceReply };
        },
      ],
    });

    const receipts: { id: string; roster: string[] }[] = [];
    await page.routeWebSocket(/\/rpc/, (socket) => {
      const server = socket.connectToServer();
      let drop: number | undefined;
      socket.onMessage((message) => {
        const frame = JSON.parse(String(message));
        if (frame.op === "messages.send") {
          if (!receipts.length) drop = frame.id;
          receipts.push({ id: frame.input.request_id, roster: frame.input.expected_agents });
        }
        server.send(message);
      });
      server.onMessage((message) => {
        const frame = JSON.parse(String(message));
        if (drop === undefined || frame.id !== drop) socket.send(message);
      });
    });
    const posts = async () => (await room.messages()).filter((message) => message.sender.kind === "owner");
    const samples = () =>
      app.ai.asked?.filter((request) => JSON.stringify(request.input).includes(selectionGuide));
    const send = page.getByRole("button", { name: copy.sendMessage, exact: true });
    await openChannel(app, page, room);
    await editor(page).fill(copy.request);
    await send.click();
    await expect.poll(posts).toHaveLength(1);
    await expect.poll(async () => (await room.runs()).filter((run) => run.state === "done")).toHaveLength(2);
    const originalRuns = await room.runs();
    expect(originalRuns.map(({ agent_id }) => agent_id).sort()).toEqual(
      [room.layout.id, room.audience.id].sort(),
    );
    expect(new Set(originalRuns.map(({ task_id }) => task_id)).size).toBe(2);
    for (const run of originalRuns) {
      expect(run.task_id).toEqual(expect.any(String));
      expect(run.parent_run_id).toBeNull();
      expect(run.root_run_id).toBe(run.id);
    }
    expect(receipts).toEqual([{ id: expect.any(String), roster: originalRoster }]);

    expect(
      await app.call("conversations.update", { id: room.id, agent_ids: remaining }, room.ws),
    ).toMatchObject({
      agent_ids: remaining,
    });
    await page.reload();
    await expect(page.getByText(copy.pending, { exact: true })).toBeVisible();
    await page.getByRole("button", { name: copy.saved, exact: true }).click();
    await page.getByRole("button", { name: copy.open, exact: true }).click();
    await expect(editor(page)).toHaveValue(copy.request);
    await expect(editor(page)).not.toBeEditable();
    await expect(page.getByText(copy.reopened, { exact: true })).toBeVisible();
    await expect(send).toHaveCount(0);
    expect(receipts).toHaveLength(1);

    await page.getByRole("button", { name: copy.retry, exact: true }).click();
    await expect.poll(() => receipts).toEqual([receipts[0], receipts[0]]);
    await expect(editor(page)).not.toHaveAttribute("data-draft-busy", "");
    await expect(editor(page)).toBeEditable();
    await expect(page.getByRole("button", { name: copy.saved, exact: true })).toHaveCount(0);
    expect(await posts()).toHaveLength(1);
    expect(samples()).toHaveLength(1);
    expect((await room.runs()).map(({ id }) => id).sort()).toEqual(originalRuns.map(({ id }) => id).sort());
    await expect(page.getByText(copy.headline, { exact: true })).toHaveCount(1);

    await editor(page).fill(copy.request);
    await send.click();
    await expect.poll(posts).toHaveLength(2);
    await expect.poll(samples).toHaveLength(2);
    expect(receipts[2]).toEqual({ id: expect.any(String), roster: remaining });
    expect(receipts[2]?.id).not.toBe(receipts[0]?.id);
  });
}

for (const [locale, copy] of Object.entries({ en: english, hi: hindi })) {
  test(`reviewed recipients and reasons appear before separate specialist replies (${locale})`, async ({
    fresh: app,
    page,
  }) => {
    const room = await channel(app);
    if (locale === "hi") {
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
      );
    }
    const picks = [
      { agent_id: room.layout.id, reason: copy.layoutReason },
      { agent_id: room.audience.id, reason: copy.audienceReason },
    ];
    app.ai.turns.push({
      when: copy.request,
      steps: [
        () => {
          const input = JSON.stringify(app.ai.asked?.at(-1)?.input);
          if (input.includes(selectionGuide)) return { text: JSON.stringify({ picks }) };
          if (input.includes("You are Asha")) return { text: copy.layoutReply };
          if (input.includes("You are Ravi")) return { text: copy.audienceReply };
          return { text: "Unexpected recipient in the routing test." };
        },
      ],
    });

    await openChannel(app, page, room);
    const dialog = await openReview(page, copy);
    expect(app.ai.asked).toEqual([]);
    await dialog.getByRole("button", { name: copy.choose }).click();
    await expect(dialog.getByText(copy.headline, { exact: true })).toBeVisible();
    await expect(dialog.getByRole("listitem").filter({ hasText: "Asha" })).toContainText(copy.layoutReason);
    await expect(dialog.getByRole("listitem").filter({ hasText: "Ravi" })).toContainText(copy.audienceReason);
    await expect(dialog.getByRole("listitem")).toHaveCount(2);
    expect(await room.messages()).toEqual([]);
    expect(await room.runs()).toEqual([]);
    expect(app.ai.asked).toHaveLength(1);
    const [review] = app.ai.asked!;
    expect(review?.tools ?? []).toEqual([]);
    expect(JSON.stringify(review?.input)).toContain("Poster design");
    expect(JSON.stringify(review?.input)).toContain("Audience research");

    await dialog.getByRole("button", { name: copy.send }).click();
    await expect(dialog).toHaveCount(0);
    const articles = page.getByRole("article");
    const announcement = articles.filter({ has: page.getByText(copy.headline, { exact: true }) });
    await expect(announcement.getByText(`Asha: ${copy.layoutReason}`, { exact: true })).toBeVisible();
    await expect(announcement.getByText(`Ravi: ${copy.audienceReason}`, { exact: true })).toBeVisible();
    for (const [name, result] of [
      ["Asha", copy.layoutReply],
      ["Ravi", copy.audienceReply],
    ] as const) {
      const article = page.getByRole("article", {
        name: locale === "hi" ? name + " ने कहा" : name + " said",
        exact: true,
      });
      await expect(article.getByText(result, { exact: true })).toBeVisible();
    }

    const recipients = [room.layout.id, room.audience.id].sort();
    await expect
      .poll(async () =>
        (await room.runs())
          .filter((run) => run.state === "done")
          .map((run) => run.agent_id)
          .sort(),
      )
      .toEqual(recipients);
    const messages = await room.messages();
    const original = messages.find((message) => message.sender.kind === "owner");
    expect(original?.parts).toMatchObject([{ type: "text", text: copy.request }]);
    const replies = messages.filter((message) => message.sender.kind === "agent");
    const assertReply = (agent: Agent, text: string) => {
      expect(replies).toContainEqual(
        expect.objectContaining({
          sender: { kind: "agent", agent_id: agent.id },
          reply_to: original?.id,
          parts: expect.arrayContaining([expect.objectContaining({ type: "text", text })]),
        }),
      );
    };
    assertReply(room.layout, copy.layoutReply);
    assertReply(room.audience, copy.audienceReply);
    expect(replies).toHaveLength(2);
    expect(new Set(replies.map((reply) => reply.run_id)).size).toBe(2);
    expect(messages.find((message) => message.sender.kind === "chausar")?.reply_to).toBe(original?.id);
    expect(await room.runs()).toHaveLength(2);
    expect(app.ai.asked).toHaveLength(3);
    for (const answer of app.ai.asked!.slice(1)) {
      const input = JSON.stringify(answer.input);
      expect(input).toContain(copy.request);
      expect(input).not.toContain(copy.layoutReply);
      expect(input).not.toContain(copy.audienceReply);
    }
  });
}

test("removing a reviewed specialist rejects confirmation and restores the draft", async ({
  fresh: app,
  page,
}) => {
  const room = await channel(app);
  const picks = [{ agent_id: room.audience.id, reason: english.audienceReason }];
  app.ai.turns.push({ when: english.request, steps: [() => ({ text: JSON.stringify({ picks }) })] });

  await openChannel(app, page, room);
  const dialog = await openReview(page, english);
  await dialog.getByRole("button", { name: english.choose }).click();
  await expect(dialog.getByRole("listitem").filter({ hasText: "Ravi" })).toContainText(
    english.audienceReason,
  );
  expect(app.ai.asked).toHaveLength(1);

  const remaining = [room.lead.id, room.layout.id];
  const changed = await app.call("conversations.update", { id: room.id, agent_ids: remaining }, room.ws);
  expect(changed).toMatchObject({ agent_ids: remaining });
  await dialog.getByRole("button", { name: english.send }).click();
  await expect(
    page.getByText("The draft, team or lead changed. Review the recipients again.", { exact: true }),
  ).toBeVisible();
  await expect(dialog).toHaveCount(0);
  await expect(editor(page)).toHaveValue(english.request);
  expect(await room.messages()).toEqual([]);
  expect(await room.runs()).toEqual([]);
  expect(app.ai.asked).toHaveLength(1);
});
