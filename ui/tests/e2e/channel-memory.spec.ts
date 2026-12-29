import type { Page } from "@playwright/test";
import type { Agent, Conversation, Ops, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const read = "conversations.channel_memories";
const save = "conversations.save_channel_memory";
const forget = "conversations.forget_channel_memory";
const note = "Keep the sample cards in the blue tray.";

async function room(app: Stage) {
  await app.call("providers.connect", { id: "openai", base_url: app.ai.url, key: KEYS.good });
  const ws = await app.workspace("Paper garden");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const reviewer = (await app.call("agents.create", { name: "Paper reviewer" }, ws)) as Agent;
  const { id } = (await app.call(
    "conversations.create",
    { kind: "group", title: "Sample cards", agent_ids: [lead.id] },
    ws,
  )) as Conversation;
  const memories = () => app.call(read, { id }, ws) as Promise<Ops[typeof read]["output"]>;
  return { ws, id, lead, reviewer, memories };
}

async function pair(app: Stage, ws: string, role: "member" | "viewer", name: string) {
  const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as Pairing;
  const joined = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await joined.json()) as { ok: { token: string; device_id: string } };
  return ok;
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const memorySection = (page: Page) =>
  page.getByRole("region", { name: "Shared channel memory", exact: true });

test("the owner can add, edit and forget shared memory from team chat settings", async ({ fresh, page }) => {
  const { ws, id, memories } = await room(fresh);
  await fresh.open(page, "/chat/" + id, ws);
  await button(page, "Discussions").click();
  await button(page, "Team chat settings").click();
  const section = memorySection(page);
  await expect(section.getByText("No shared memories yet.")).toBeVisible();
  await section.getByRole("button", { name: "Add memory" }).click();
  const text = section.getByRole("textbox", { name: "Memory text" });
  const submit = section.getByRole("button", { name: "Save memory" });
  await expect(text).toBeFocused();
  await expect(text).toHaveAttribute("maxlength", "500");
  await text.fill("   ");
  await expect(submit).toBeDisabled();
  await text.fill(`  ${note}  `);
  await submit.click();
  await expect(section.getByRole("listitem").getByText(note, { exact: true })).toBeVisible();
  const [entry] = (await memories()).entries;
  expect(entry).toMatchObject({ active: true, text: note });

  await page.reload();
  await button(page, "Open team chat settings").click();
  const next = "Keep the sample cards in the top drawer.";
  await section.getByRole("button", { name: "Edit memory" }).click();
  await expect(text).toHaveValue(note);
  await text.fill(next);
  await submit.click();
  await expect(section.getByRole("listitem").getByText(next, { exact: true })).toBeVisible();
  expect((await memories()).entries).toEqual([{ ...entry, text: next }]);

  const remove = section.getByRole("button", { name: "Forget memory", exact: true });
  await remove.click();
  await expect(section.getByText("Remove this memory from the team chat?")).toBeVisible();
  await section.getByRole("button", { name: "Cancel", exact: true }).click();
  expect((await memories()).entries).toHaveLength(1);
  await remove.click();
  await remove.click();
  await expect(section.getByText("No shared memories yet.")).toBeVisible();
  expect((await memories()).entries).toHaveLength(0);
});

test("a view-only member sees active memories, and a changed team requires a fresh owner review", async ({
  fresh,
  page,
  browser,
}) => {
  test.setTimeout(45_000);
  const { ws, id, lead, reviewer, memories } = await room(fresh);
  const paired = await pair(fresh, ws, "member", "Paper tablet");
  const viewer = caller(fresh.url, (await pair(fresh, ws, "viewer", "Sample viewer")).token);
  await fresh.call("devices.set_agents", {
    id: paired.device_id,
    workspace_id: ws,
    agents: { [lead.id]: "view", [reviewer.id]: "view" },
  });
  const member = caller(fresh.url, paired.token);
  expect(await member("conversations.get", { id }, ws)).toMatchObject({ agent_access: "view" });

  const { entries, revision } = (await fresh.call(
    save,
    { id, revision: (await memories()).revision, text: note },
    ws,
  )) as Ops[typeof save]["output"];
  const memory_id = entries[0]!.id;
  for (const readOnly of [member, viewer]) {
    const shared = (await readOnly(read, { id }, ws)) as Ops[typeof read]["output"];
    expect(shared.entries).toEqual(entries);
    const input = { id, revision: shared.revision, memory_id };
    await expect(readOnly(save, { ...input, text: "Private override" }, ws)).rejects.toThrow();
    await expect(readOnly(forget, input, ws)).rejects.toThrow();
  }

  const context = await browser.newContext();
  try {
    const memberPage = await context.newPage();
    await memberPage.addInitScript(
      ([host, workspace]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
        sessionStorage.setItem("chausar.window-workspace." + host, workspace);
      },
      [new URL(fresh.url).host, ws] as const,
    );
    await memberPage.goto(fresh.url + "/#token=" + paired.token);
    await expect(memberPage.locator("main").first()).toBeVisible();
    await memberPage.goto(fresh.url + "/chat/" + id);
    await button(memberPage, "Open team chat settings").click();
    const shared = memorySection(memberPage);
    await expect(shared.getByText(note, { exact: true })).toBeVisible();
    await expect(shared.getByRole("button")).toHaveCount(0);
    await expect(shared.getByRole("textbox")).toHaveCount(0);

    await fresh.open(page, "/chat/" + id, ws);
    await button(page, "Open team chat settings").click();
    const owner = memorySection(page);
    await owner.getByRole("button", { name: "Edit memory" }).click();
    await owner.getByRole("textbox", { name: "Memory text" }).fill("A stale edit");
    await fresh.call(
      "conversations.update",
      { id, expected_agents: [lead.id], agent_ids: [lead.id, reviewer.id] },
      ws,
    );
    await expect(shared.getByText(note, { exact: true })).toHaveCount(0);
    await expect(shared.getByText("No shared memories yet.")).toBeVisible();
    await expect(owner.getByRole("alert")).toContainText("Shared memories changed.");
    await expect(owner.getByRole("button", { name: "Save memory" })).toHaveCount(0);
    await expect(fresh.call(save, { id, revision, memory_id, text: "A stale edit" }, ws)).rejects.toThrow();
    expect((await memories()).entries).toEqual([{ id: memory_id, text: note, active: false }]);

    await owner.getByRole("button", { name: "Discard edits and reload" }).click();
    await owner.getByRole("button", { name: "Review to share" }).click();
    await expect(owner.getByRole("textbox", { name: "Memory text" })).toHaveValue(note);
    await owner.getByRole("button", { name: "Save and share" }).click();
    await expect(shared.getByText(note, { exact: true })).toBeVisible();
    expect((await memories()).entries).toEqual([{ id: memory_id, text: note, active: true }]);
  } finally {
    await context.close();
  }
});

test("Hindi channel memory controls are available in the main chat only", async ({ fresh, page }) => {
  const { ws, id, memories } = await room(fresh);
  const discussion = (await fresh.call(
    "conversations.discuss",
    { channel_id: id, title: "काग़ज़ की जाँच" },
    ws,
  )) as Conversation;
  await expect(fresh.call(read, { id: discussion.id }, ws)).rejects.toThrow();
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 740 });
  await fresh.open(page, "/chat/" + id, ws);
  const settings = "टीम की बातचीत की सेटिंग खोलें";
  await button(page, settings).click();
  const section = page.getByRole("region", { name: "चैट की साझा यादें" });
  await section.getByRole("button", { name: "याद जोड़ें" }).click();
  const hindi = "नीले नमूने ऊपर की दराज़ में रखें।";
  await section.getByRole("textbox", { name: "याद में क्या रखें" }).fill(hindi);
  await section.getByRole("button", { name: "याद सहेजें" }).click();
  await expect(section.getByRole("listitem").getByText(hindi, { exact: true })).toBeVisible();
  expect((await memories()).entries).toMatchObject([{ text: hindi, active: true }]);

  await page.goto(fresh.url + "/chat/" + discussion.id);
  await button(page, settings).click();
  await expect(page.getByRole("textbox", { name: "उद्देश्य", exact: true })).toBeVisible();
  await expect(page.getByText(hindi, { exact: true })).toHaveCount(0);
  await expect(section).toHaveCount(0);
});

async function sourceMessage(fresh: Stage, original: string) {
  const roomData = await room(fresh);
  const { ws, id, lead } = roomData;
  fresh.ai.turns.push({ when: original, steps: [() => ({ text: "Checked." })] });
  const sent = (await fresh.call(
    "messages.send",
    { conversation_id: id, text: original, to: [lead.id] },
    ws,
  )) as { message_id: string; run_id: string };
  await expect
    .poll(async () => ((await fresh.call("runs.get", { id: sent.run_id }, ws)) as { state: string }).state)
    .toBe("done");
  return { ...roomData, message: sent.message_id };
}

test("a reviewed message supplies the source until the original changes", async ({ fresh, page }) => {
  const original = "Put the paper samples on shelf seven.";
  const { ws, id, memories, message } = await sourceMessage(fresh, original);
  await fresh.open(page, "/chat/" + id, ws);
  await button(page, "Open team chat settings").click();
  const section = memorySection(page);
  await section.getByRole("button", { name: "Use a message" }).click();
  await expect(section.getByText(original, { exact: true })).toBeVisible();
  await section.getByRole("button", { name: "Review memory" }).click();
  const editor = section.getByRole("textbox", { name: "Memory text" });
  await expect(editor).toHaveValue(original);
  await editor.fill(note);
  expect((await memories()).entries).toHaveLength(0);
  await section.getByRole("button", { name: "Save and share" }).click();
  await expect(section.getByText(note, { exact: true })).toBeVisible();
  await section.getByText("Original message", { exact: true }).click();
  await expect(section.getByText(original, { exact: true })).toBeVisible();
  expect((await memories()).entries).toMatchObject([
    { text: note, source: { reference: { message_id: message } } },
  ]);
  await fresh.call("messages.edit", { id: message, text: "The samples moved." }, ws);
  await expect(section.getByText("No shared memories yet.")).toBeVisible();
  await expect(section.getByText(note, { exact: true })).toHaveCount(0);
});

test("Hindi source review discards a deleted message without sharing it", async ({ fresh, page }) => {
  const original = "नीले नमूने ऊपर रखें।";
  const { ws, id, memories, message } = await sourceMessage(fresh, original);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 740 });
  await fresh.open(page, "/chat/" + id, ws);
  await button(page, "टीम की बातचीत की सेटिंग खोलें").click();
  const section = page.getByRole("region", { name: "चैट की साझा यादें" });
  await section.getByRole("button", { name: "संदेश से याद बनाएँ" }).click();
  await section.getByRole("button", { name: "याद जाँचें" }).click();
  await expect(section.getByRole("button", { name: "सहेजें और साझा करें" })).toBeVisible();
  await fresh.call("messages.remove", { id: message }, ws);
  await expect(section.getByRole("alert")).toContainText("साझा यादें बदल गई हैं");
  await expect(section.getByRole("button", { name: "सहेजें और साझा करें" })).toHaveCount(0);
  await expect(section.getByText(original, { exact: true })).toHaveCount(0);
  expect((await memories()).entries).toHaveLength(0);
});
