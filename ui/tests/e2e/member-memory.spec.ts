import type { Page } from "@playwright/test";
import type { Agent, Conversation, Me, Ops } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

const read = "conversations.member_memories";
const save = "conversations.save_member_memory";
const forget = "conversations.forget_member_memory";
const note = "Keep the paper samples in the blue tray.";

async function setup(app: Stage) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Fictional paper workshop");
  const agent = (await app.call("agents.create", { name: "Paper guide" }, ws)) as Agent;
  const shared = (await app.call(
    "conversations.create",
    { kind: "direct", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const first = await pairMember(app, ws);
  const second = await pairMember(app, ws);
  for (const member of [first, second]) {
    const me = (await member.call("people.me", {}, ws)) as Me;
    await app.call("devices.set_agents", {
      id: me.device_id,
      workspace_id: ws,
      agents: { [agent.id]: "chat" },
    });
  }
  return { ws, agent, shared, first, second };
}

async function openDesktop(page: Page, app: Stage, token: string, ws: string, chat: string, hindi = false) {
  await desktopComputers(page, { ...app, token }, ws, []);
  if (hindi)
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.goto("http://tauri.localhost/chat/" + chat);
  await expect(page.locator("main").first()).toBeVisible();
}

async function privateChat(page: Page, hindi = false) {
  await page
    .getByRole("main")
    .getByRole("button", { name: hindi ? "इस बातचीत के लिए और" : "More for this conversation" })
    .click();
  await page.getByRole("menuitem", { name: hindi ? "निजी चैट खोलें" : "Open private chat" }).click();
}

test("a paired member keeps private memories across reopening and other readers cannot see them", async ({
  fresh,
  page,
}) => {
  test.setTimeout(60_000);
  const { ws, agent, shared, first, second } = await setup(fresh);
  await openDesktop(page, fresh, first.token, ws, shared.id);
  await privateChat(page);
  const chat = (await first.call("conversations.open_member_chat", { id: agent.id }, ws)) as { id: string };
  await expect(page).toHaveURL(new RegExp("/chat/" + chat.id + "$"));
  await page.getByRole("button", { name: "Private chat memories", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Private chat memories" });
  const section = dialog.getByRole("region", { name: "Only for this chat" });
  await expect(section.getByText("No private memories yet.")).toBeVisible();
  await section.getByRole("button", { name: "Add memory" }).click();
  await section.getByRole("textbox", { name: "Memory text" }).fill(note);
  await section.getByRole("button", { name: "Save memory" }).click();
  await expect(section.getByRole("textbox", { name: "Memory text" })).toHaveCount(0);
  await expect(section.getByText(note, { exact: true })).toBeVisible();
  const memories = () => first.call(read, chat, ws) as Promise<Ops[typeof read]["output"]>;
  const saved = await memories();
  expect(saved.entries).toMatchObject([{ text: note, active: true }]);
  const entry = saved.entries[0]!;

  await page.reload();
  await page.getByRole("button", { name: "Private chat memories", exact: true }).click();
  await expect(section.getByText(note, { exact: true })).toBeVisible();
  expect(await first.call("conversations.open_member_chat", { id: agent.id }, ws)).toEqual(chat);
  const other = (await second.call("conversations.open_member_chat", { id: agent.id }, ws)) as { id: string };
  expect(other.id).not.toBe(chat.id);
  expect((await second.call(read, other, ws)) as Ops[typeof read]["output"]).toMatchObject({ entries: [] });
  for (const reader of [fresh.call, second.call]) {
    await expect(reader(read, chat, ws)).rejects.toThrow();
    await expect(reader("conversations.get", chat, ws)).rejects.toThrow();
    await expect(
      reader(forget, { id: chat.id, revision: saved.revision, memory_id: entry.id }, ws),
    ).rejects.toThrow();
  }

  fresh.ai.asked = [];
  const send = async (member: typeof first, id: string, text: string) => {
    const count = fresh.ai.asked!.length;
    const sent = (await member.call("messages.send", { conversation_id: id, text, to: [agent.id] }, ws)) as {
      run_id: string;
    };
    await expect
      .poll(async () => ((await member.call("runs.get", { id: sent.run_id }, ws)) as { state: string }).state)
      .toBe("done");
    await expect.poll(() => fresh.ai.asked!.length).toBeGreaterThan(count);
    return JSON.stringify(fresh.ai.asked![count]);
  };
  const firstPrompt = await send(first, chat.id, "Check the blue samples.");
  expect(firstPrompt).toContain(note);
  expect(firstPrompt).toContain("private memory for this member only");
  const secondPrompt = await send(second, other.id, "Check the red samples.");
  expect(secondPrompt).not.toContain(note);

  const remove = section.getByRole("button", { name: "Forget memory", exact: true });
  await remove.click();
  await expect(
    section.getByText("Forget this private memory? Earlier replies will stay in this chat."),
  ).toBeVisible();
  await section.getByRole("button", { name: "Cancel", exact: true }).click();
  expect((await memories()).entries).toHaveLength(1);
  await remove.click();
  await section.getByRole("button", { name: "Forget memory", exact: true }).last().click();
  await expect(section.getByText("No private memories yet.")).toBeVisible();
  expect((await memories()).entries).toEqual([]);
  await page.reload();
  await page.getByRole("button", { name: "Private chat memories", exact: true }).click();
  await expect(section.getByText("No private memories yet.")).toBeVisible();
  expect(await send(first, chat.id, "Check the samples again.")).not.toContain(note);
  await expect(
    first.call(forget, { id: chat.id, revision: saved.revision, memory_id: entry.id }, ws),
  ).rejects.toThrow();
  await expect(
    first.call(save, { id: chat.id, revision: saved.revision, text: "Stale change" }, ws),
  ).rejects.toThrow();
});

test("Hindi private memory controls save and forget a member's note", async ({ fresh, page }) => {
  const { ws, agent, shared, first } = await setup(fresh);
  await page.setViewportSize({ width: 390, height: 740 });
  await openDesktop(page, fresh, first.token, ws, shared.id, true);
  await privateChat(page, true);
  await page.getByRole("button", { name: "निजी चैट की यादें", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "निजी चैट की यादें" });
  const section = dialog.getByRole("region", { name: "सिर्फ़ इस चैट के लिए" });
  await section.getByRole("button", { name: "याद जोड़ें" }).click();
  const text = "नीले नमूने ऊपर की दराज़ में रखें।";
  await section.getByRole("textbox", { name: "याद में क्या रखें" }).fill(text);
  await section.getByRole("button", { name: "याद सहेजें" }).click();
  await expect(section.getByText(text, { exact: true })).toBeVisible();
  const chat = (await first.call("conversations.open_member_chat", { id: agent.id }, ws)) as { id: string };
  const memories = () => first.call(read, chat, ws) as Promise<Ops[typeof read]["output"]>;
  expect((await memories()).entries).toMatchObject([{ text, active: true }]);
  await section.getByRole("button", { name: "याद मिटाएँ", exact: true }).click();
  await expect(section.getByText("यह निजी याद मिटाएँ? पुराने जवाब इस चैट में रहेंगे।")).toBeVisible();
  await section.getByRole("button", { name: "याद मिटाएँ", exact: true }).last().click();
  await expect(section.getByText("अभी कोई निजी याद नहीं है।")).toBeVisible();
  expect((await memories()).entries).toEqual([]);
});

test("two readers reopen separate chats with the same agent from a team chat", async ({
  fresh,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  const { ws, agent, first, second } = await setup(fresh);
  const lead = (await fresh.call("agents.create", { name: "Paper planner" }, ws)) as Agent;
  const room = (await fresh.call(
    "conversations.create",
    {
      kind: "group",
      title: "Shared colour workshop",
      agent_ids: [lead.id, agent.id],
    },
    ws,
  )) as Conversation;
  const grant = async (member: typeof first, access: "view" | "chat") => {
    const me = (await member.call("people.me", {}, ws)) as Me;
    await fresh.call("devices.set_agents", {
      id: me.device_id,
      workspace_id: ws,
      agents: { [lead.id]: "chat", [agent.id]: access },
    });
  };
  await grant(first, "chat");
  await grant(second, "chat");
  const shared = "The shared order is lavender.";
  const draft = "Room draft about lilac";
  const mine = "Check my saffron sample.";
  const theirs = "Check my teal sample.";
  fresh.ai.turns = [
    { when: mine, steps: [() => ({ text: "Saffron confirmed." })] },
    { when: theirs, steps: [() => ({ text: "Teal confirmed." })] },
  ];
  const sent = (await fresh.call(
    "messages.send",
    {
      conversation_id: room.id,
      to: [agent.id],
      text: shared,
    },
    ws,
  )) as { run_id: string };
  await expect
    .poll(async () => ((await fresh.call("runs.get", { id: sent.run_id }, ws)) as { state: string }).state)
    .toBe("done");
  fresh.ai.asked = [];

  const open = async (p: Page, hindi = false) => {
    await privateChat(p, hindi);
    const picker = p.getByRole("dialog", { name: hindi ? "निजी चैट खोलें" : "Open private chat" });
    await expect(picker.getByRole("button", { name: lead.name })).toBeVisible();
    await picker.getByRole("button", { name: agent.name }).click();
    const panel = hindi
      ? p.getByRole("dialog", { name: "विवरण" })
      : p.getByRole("complementary", { name: "Details" });
    await expect(
      panel.getByRole("heading", {
        name: hindi ? "Paper guide के साथ निजी चैट" : "Private chat with Paper guide",
      }),
    ).toBeVisible();
    await expect(panel.locator("textarea[data-message]")).toHaveValue("");
    await expect(panel.getByText(shared)).toHaveCount(0);
    return panel;
  };
  const chat = (reader: typeof first) =>
    reader.call("conversations.open_member_chat", { id: agent.id }, ws) as Promise<{ id: string }>;
  await page.setViewportSize({ width: 1320, height: 880 });
  await openDesktop(page, fresh, first.token, ws, room.id);
  const box = page.locator("[data-chat-main] textarea[data-message]");
  await box.fill(draft);
  const panel = await open(page);
  const a = await chat(first);
  expect(new URL(page.url()).searchParams.get("panel")).toBe("conversation:" + a.id);
  await panel.locator("textarea[data-message]").fill(mine);
  await panel.getByRole("button", { name: "Send", exact: true }).click();
  await expect(panel.getByText("Saffron confirmed.", { exact: true })).toBeVisible();
  expect(JSON.stringify(fresh.ai.asked)).toContain(mine);
  expect(JSON.stringify(fresh.ai.asked)).not.toMatch(/lavender|lilac|Shared colour workshop/i);
  await panel.getByRole("button", { name: "Close panel" }).click();
  await expect(page).toHaveURL("http://tauri.localhost/chat/" + room.id);
  await expect(box).toHaveValue(draft);
  await page.reload();
  const reopened = await open(page);
  await expect(reopened.getByText("Saffron confirmed.", { exact: true })).toBeVisible();
  expect(new URL(page.url()).searchParams.get("panel")).toBe("conversation:" + a.id);

  const other = await browser.newContext({ viewport: { width: 390, height: 740 } });
  try {
    const p = await other.newPage();
    await openDesktop(p, fresh, second.token, ws, room.id, true);
    const secondPanel = await open(p, true);
    const b = await chat(second);
    expect(b.id).not.toBe(a.id);
    expect(new URL(p.url()).searchParams.get("panel")).toBe("conversation:" + b.id);
    await expect(secondPanel.getByText(mine)).toHaveCount(0);
    fresh.ai.asked = [];
    await secondPanel.locator("textarea[data-message]").fill(theirs);
    await secondPanel.getByRole("button", { name: "भेजें", exact: true }).click();
    await expect(secondPanel.getByText("Teal confirmed.", { exact: true })).toBeVisible();
    expect(JSON.stringify(fresh.ai.asked)).toContain(theirs);
    expect(JSON.stringify(fresh.ai.asked)).not.toMatch(/lavender|saffron|lilac/i);
    await secondPanel.getByRole("button", { name: "पैनल बंद करें" }).click();
    await expect(p).toHaveURL("http://tauri.localhost/chat/" + room.id);
    for (const [reader, target] of [
      [second, a],
      [first, b],
      [fresh, a],
    ] as const) {
      await expect(reader.call("messages.list", { conversation_id: target.id }, ws)).rejects.toThrow();
    }
    const history = JSON.stringify(await second.call("messages.list", { conversation_id: room.id }, ws));
    expect(history).toContain(shared);
    expect(history).not.toMatch(/saffron|teal/i);
    await grant(first, "view");
    await expect(reopened.getByText("Saffron confirmed.", { exact: true })).toHaveCount(0);
    await expect(chat(first)).rejects.toThrow();
    await grant(first, "chat");
    expect(await chat(first)).not.toEqual(a);
    await expect(first.call("conversations.get", a, ws)).rejects.toThrow();
    expect(await chat(second)).toEqual(b);
  } finally {
    await other.close();
  }
});

test("a member follows up a team message privately and returns to it", async ({ fresh, page }) => {
  test.setTimeout(60_000);
  const { ws, agent, first } = await setup(fresh);
  const lead = (await fresh.call("agents.create", { name: "Paper planner" }, ws)) as Agent;
  const room = (await fresh.call(
    "conversations.create",
    { kind: "group", title: "Shared colour workshop", agent_ids: [lead.id, agent.id] },
    ws,
  )) as Conversation;
  const me = (await first.call("people.me", {}, ws)) as Me;
  const grant = (access: "view" | "chat") =>
    fresh.call("devices.set_agents", {
      id: me.device_id,
      workspace_id: ws,
      agents: { [lead.id]: "chat", [agent.id]: access },
    });
  await grant("chat");
  const question = "The shared order is lavender.";
  const answer = "Lavender order noted.";
  const mine = "Check my saffron sample.";
  fresh.ai.turns = [
    { when: question, steps: [() => ({ text: answer })] },
    { when: mine, steps: [() => ({ text: "Saffron confirmed." })] },
  ];
  const sent = (await fresh.call(
    "messages.send",
    { conversation_id: room.id, to: [agent.id], text: question },
    ws,
  )) as { run_id: string };
  await expect
    .poll(async () => ((await fresh.call("runs.get", { id: sent.run_id }, ws)) as { state: string }).state)
    .toBe("done");
  await page.setViewportSize({ width: 1320, height: 880 });
  await openDesktop(page, fresh, first.token, ws, room.id);
  const row = page.locator("[data-chat-main] article").filter({ hasText: answer });
  await expect(row).toBeVisible();
  const menu = () => row.getByRole("button", { name: "More for this message" }).click();
  const action = page.getByRole("menuitem", { name: "Follow up privately" });
  const dialog = page.getByRole("dialog", { name: "Follow up privately" });
  const panel = page.getByRole("complementary", { name: "Details" });
  const follow = async () => {
    await menu();
    await action.click();
    await expect(dialog.getByRole("button", { name: lead.name })).toHaveCount(0);
    await dialog.getByRole("button", { name: agent.name }).click();
    await expect(panel.getByRole("heading", { name: "Private chat with Paper guide" })).toBeVisible();
  };
  fresh.ai.asked = [];
  await follow();
  const original = (await first.call("conversations.open_member_chat", { id: agent.id }, ws)) as {
    id: string;
  };
  const threads = (await first.call(
    "conversations.member_threads",
    { id: agent.id },
    ws,
  )) as Ops["conversations.member_threads"]["output"];
  const chat = threads.find((thread) => thread.follow_up)!;
  expect(chat.id).not.toBe(original.id);
  expect(new URL(page.url()).searchParams.get("panel")).toBe("conversation:" + chat.id);
  await expect(panel.locator("textarea[data-message]")).toHaveValue("");
  await expect(panel.getByText(/lavender/i)).toHaveCount(0);
  expect(await first.call("messages.list", { conversation_id: chat.id }, ws)).toEqual([]);
  expect(fresh.ai.asked).toEqual([]);

  await panel.locator("textarea[data-message]").fill(mine);
  await panel.getByRole("button", { name: "Send", exact: true }).click();
  await expect(panel.getByText("Saffron confirmed.", { exact: true })).toBeVisible();
  expect(JSON.stringify(fresh.ai.asked)).not.toMatch(/lavender|Shared colour workshop/i);
  await page.reload();
  await panel.getByRole("link", { name: "Go to the original message" }).click();
  await expect(page).toHaveURL(new RegExp("/chat/" + room.id + "\\?message="));
  await expect(panel).toHaveCount(0);
  await expect(row).toBeVisible();
  const history = JSON.stringify(await fresh.call("messages.list", { conversation_id: room.id }, ws));
  expect(history).not.toMatch(/saffron/i);

  const human = page.locator("[data-chat-main] article").filter({ hasText: question }).first();
  await human.getByRole("button", { name: "More for this message" }).click();
  await action.click();
  await dialog.getByRole("button", { name: agent.name }).click();
  await expect(panel.getByRole("link", { name: "Go to the original message" })).toBeVisible();
  expect(new URL(page.url()).searchParams.get("panel")).not.toBe("conversation:" + chat.id);
  await expect(panel.getByText("Saffron confirmed.", { exact: true })).toHaveCount(0);
  await panel.getByRole("button", { name: "Close panel" }).click();
  await follow();
  expect(new URL(page.url()).searchParams.get("panel")).toBe("conversation:" + chat.id);
  await expect(panel.getByText("Saffron confirmed.", { exact: true })).toBeVisible();
  await grant("view");
  await expect(panel.getByText("Saffron confirmed.", { exact: true })).toHaveCount(0);
  await expect(page.getByText("You can look here. Only people who may work here can write.")).toBeVisible();
  await menu();
  await expect(page.getByRole("menuitem", { name: "Copy message" })).toBeVisible();
  await expect(action).toHaveCount(0);
});

test("a member can name, rename and reopen separate private chats from one shared bot", async ({
  fresh,
  page,
}) => {
  test.setTimeout(60_000);
  const { ws, agent, shared, first, second } = await setup(fresh);
  await openDesktop(page, fresh, first.token, ws, shared.id);
  const menu = () =>
    page.getByRole("main").getByRole("button", { name: "More for this conversation" }).click();
  const picker = page.getByRole("dialog", { name: "My private chats with Paper guide" });
  const show = async () => {
    await menu();
    await page.getByRole("menuitem", { name: "My private chats" }).click();
    await expect(picker).toBeVisible();
  };
  const start = async (title: string) => {
    await show();
    await picker.getByRole("textbox", { name: "New private chat name" }).fill(title);
    await picker.getByRole("button", { name: "Start private chat" }).click();
    await expect(picker).toHaveCount(0);
    await expect(page.locator("[data-chat-main] textarea[data-message]")).toHaveValue("");
    return new URL(page.url()).pathname;
  };
  const a = await start("Sample A");
  await menu();
  await page.getByRole("menuitem", { name: "Rename", exact: true }).click();
  const rename = page.getByRole("dialog", { name: "Rename conversation" });
  await rename.getByRole("textbox", { name: "Name" }).fill("Saffron order");
  await rename.getByRole("button", { name: "Save" }).click();
  await expect(rename).toHaveCount(0);
  const question = "Check the saffron stock.";
  fresh.ai.turns = [{ when: question, steps: [() => ({ text: "Saffron stock checked." })] }];
  await page.locator("[data-chat-main] textarea[data-message]").fill(question);
  await page.getByRole("main").getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByText("Saffron stock checked.", { exact: true })).toBeVisible();
  const b = await start("Teal order");
  expect(b).not.toBe(a);
  await expect(page.getByText("Saffron stock checked.", { exact: true })).toHaveCount(0);
  await page.reload();
  await show();
  await picker.getByRole("button", { name: "Saffron order" }).click();
  await expect(page).toHaveURL("http://tauri.localhost" + a);
  await expect(page.getByText("Saffron stock checked.", { exact: true })).toBeVisible();
  expect(await second.call("conversations.member_threads", { id: agent.id }, ws)).toEqual([]);
});
