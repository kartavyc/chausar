import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { Agent, ChannelSettings, Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

const agentName = "Mira";
const variants = [
  {
    language: "en",
    more: "More",
    delete: "Delete",
    title: `Delete ${agentName}?`,
    cancel: "Cancel",
    reviewAgain: "Review again",
    conflict: "The agent removal review changed.",
    goes: "Goes",
    kept: "Chat kept",
    messageCount: "0 messages in this chat",
    privateChat: "Private print notes",
    newChat: "New private proof notes",
    sharedChat: "Workshop planning",
  },
  {
    language: "hi",
    more: "और",
    delete: "हटाएँ",
    title: `${agentName} को हटाएँ?`,
    cancel: "रद्द करें",
    reviewAgain: "फिर से समीक्षा करें",
    conflict: "एजेंट हटाने की समीक्षा में बदलाव हुआ है।",
    goes: "जाएगा",
    kept: "चैट बनी रहेगी",
    messageCount: "इस चैट में 0 संदेश",
    privateChat: "छपाई के निजी नोट",
    newChat: "नमूने के नए निजी नोट",
    sharedChat: "कार्यशाला की योजना",
  },
] as const;

for (const words of variants) {
  test(`agent deletion can be cancelled and requires a fresh review when its scope changes (${words.language})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Print workshop");
    const agent = (await app.call("agents.create", { name: agentName }, ws)) as Agent;
    const folder = join(app.home, "files", ws, agent.dir!);
    await mkdir(folder, { recursive: true, mode: 0o700 });
    const privateDraft = join(folder, "AGENTS.md");
    await writeFile(privateDraft, "Use the previous client brief.", { flag: "wx", mode: 0o600 });
    const lead = (await app.call("agents.lead", {}, ws)) as Agent;
    const createPrivate = (title: string) =>
      app.call(
        "conversations.create",
        { title, kind: "direct", agent_ids: [agent.id] },
        ws,
      ) as Promise<Conversation>;
    const privateChat = await createPrivate(words.privateChat);
    const shared = (await app.call(
      "conversations.create",
      { title: words.sharedChat, kind: "group", agent_ids: [agent.id, lead.id] },
      ws,
    )) as Conversation;
    const getAgent = () => app.call("agents.get", { id: agent.id }, ws);
    const getChat = (chat: Conversation) => app.call("conversations.get", { id: chat.id }, ws);
    const getChannel = () =>
      app.call("conversations.channel", { id: shared.id }, ws) as Promise<ChannelSettings>;
    const purpose = "Plan the print workshop";
    await app.call("conversations.set_channel", { ...(await getChannel()), purpose }, ws);

    await page.addInitScript(
      (language) => localStorage.setItem("chausar.prefs", JSON.stringify({ language })),
      words.language,
    );
    await app.open(page, `/agents/${agent.id}`, ws);
    const more = page.getByRole("main").getByRole("button", { name: words.more, exact: true });
    const dialog = page.getByRole("dialog", { name: words.title, exact: true });
    const confirm = dialog.getByRole("button", { name: words.delete, exact: true });
    const row = (label: string, text: string) =>
      dialog
        .locator("dl > div")
        .filter({ has: page.getByText(label, { exact: true }) })
        .getByText(text, { exact: true });
    const privateRow = row(words.goes, `${privateChat.title} ${words.messageCount}`);
    const keptRow = row(words.kept, shared.title);
    const openReview = async () => {
      await more.click();
      await page.getByRole("menuitem", { name: words.delete, exact: true }).click();
      await expect(confirm).toBeEnabled();
    };

    await openReview();
    await expect(privateRow).toBeVisible();
    await expect(keptRow).toBeVisible();
    await dialog.getByRole("button", { name: words.cancel, exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect(more).toBeFocused();
    await expect(getAgent()).resolves.toMatchObject({ id: agent.id, state: "active" });
    await expect(getChat(privateChat)).resolves.toMatchObject({ id: privateChat.id, agent_ids: [agent.id] });

    await openReview();
    const added = await createPrivate(words.newChat);
    const addedRow = row(words.goes, `${added.title} ${words.messageCount}`);
    await expect(addedRow).toHaveCount(0);
    await confirm.click();
    await expect(dialog.getByRole("alert")).toContainText(words.conflict);
    await expect(confirm).toHaveCount(0);
    await expect(getAgent()).resolves.toMatchObject({ id: agent.id, state: "active" });
    for (const chat of [privateChat, added, shared]) {
      await expect(getChat(chat)).resolves.toMatchObject({ id: chat.id, agent_ids: chat.agent_ids });
    }

    await dialog.getByRole("button", { name: words.reviewAgain, exact: true }).click();
    await expect(dialog.getByRole("alert")).toHaveCount(0);
    await expect(privateRow).toBeVisible();
    await expect(addedRow).toBeVisible();
    await expect(keptRow).toBeVisible();
    await confirm.click();
    await expect(dialog).toHaveCount(0);
    await expect(page).toHaveURL(/\/agents$/);
    await expect(getAgent()).rejects.toThrow("That agent no longer exists.");
    for (const chat of [privateChat, added]) {
      await expect(getChat(chat)).rejects.toThrow("That conversation no longer exists.");
    }
    await expect(getChat(shared)).resolves.toMatchObject({
      id: shared.id,
      kind: "group",
      title: shared.title,
      agent_ids: [lead.id],
    });
    await expect(getChannel()).resolves.toMatchObject({ id: shared.id, purpose });
    const replacement = (await app.call("agents.create", { name: agentName }, ws)) as Agent;
    expect(replacement.dir).toBe("Agents/Mira 2");
    if (process.platform === "darwin" || process.platform === "linux") {
      await expect(app.call("agents.workspace_rules", { id: replacement.id }, ws)).resolves.toMatchObject({
        exists: false,
      });
    }
    expect(await readFile(privateDraft, "utf8")).toBe("Use the previous client brief.");
  });
}
