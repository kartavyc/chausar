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
