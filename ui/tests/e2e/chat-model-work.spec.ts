import { createServer } from "node:http";
import type { Choice, Conversation, Provider, Run, Task } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";

const model = "gpt-5-fixture";
const paperModel = "paper-1";
const backup = { provider_id: "openai", model, effort: "high" } satisfies Choice;
const usual = { provider_id: "openai", model: "small-test-1", effort: null };

async function paperDesk(fresh: Stage, workspace: string) {
  let limited = false;
  let release = () => {};
  let gate: Promise<void> | undefined;
  const asked: unknown[] = [];
  const service = createServer(async (req, res) => {
    if (!req.url?.endsWith("/chat/completions")) return res.writeHead(404).end();
    let raw = "";
    for await (const bytes of req) raw += String(bytes);
    if (raw.includes("Proofread labels")) {
      asked.push(JSON.parse(raw));
      await gate;
      if (limited)
        return res
          .writeHead(429, { "content-type": "application/json" })
          .end(JSON.stringify({ error: { code: "quota_exceeded", message: "Rate limit per day" } }));
    }
    const reply = {
      model: paperModel,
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
  const close = () => {
    release();
    service.close();
    service.closeAllConnections();
  };
  try {
    const account = (await fresh.call(
      "providers.add",
      {
        name: "Paper desk",
        base_url: `http://127.0.0.1:${port}/v1`,
        key: KEYS.good,
        manual_model: paperModel,
      },
      workspace,
    )) as Provider;
    await fresh.call("providers.allow_work", { id: account.id, allowed: true }, workspace);
    return {
      account,
      asked,
      holdLimit: () => {
        limited = true;
        gate = new Promise<void>((resolve) => (release = resolve));
      },
      sendLimit: () => release(),
      recover: () => {
        limited = false;
      },
      close,
    };
  } catch (err) {
    close();
    throw err;
  }
}

const labels = {
  en: {
    dialog: "AI for this work chat",
    model: "Model",
    customize: "Choose backups for this chat",
    backups: "Backup accounts",
    effort: "How much it thinks",
    high: "A lot",
    add: "Add backup",
    save: "Use for this chat",
    wait: "Wait until this chat has no work running or queued before changing its AI.",
    history: "Recent AI replies",
    fallback: "Backup reply after Paper desk could not answer.",
    returned: "This provider answered again after a backup reply.",
    inherit: "Use agent and workspace backups",
  },
  hi: {
    dialog: "इस काम की चैट का AI",
    model: "मॉडल",
    customize: "इस चैट के लिए वैकल्पिक खाते चुनें",
    backups: "वैकल्पिक खाते",
    effort: "कितना सोचे",
    high: "ज़्यादा",
    add: "विकल्प जोड़ें",
    save: "इस चैट के लिए चुनें",
    wait: "चैट का AI बदलने से पहले चल रहे और कतार में रखे काम पूरे होने दें।",
    history: "AI के हाल के जवाब",
    fallback: "Paper desk से जवाब नहीं मिला तो बैकअप ने जवाब दिया।",
    returned: "बैकअप के जवाब के बाद इस प्रदाता ने फिर से जवाब दिया।",
    inherit: "एजेंट और वर्कस्पेस के वैकल्पिक खाते इस्तेमाल करें",
  },
};

for (const language of ["en", "hi"] as const) {
  test(`an owner changes future delegated work and reviews its fallback and return in ${language}`, async ({
    fresh,
    page,
  }) => {
    const words = labels[language];
    const ws = await fresh.workspace("Sample labels");
    fresh.ai.models = [usual.model, model];
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    const main = (await fresh.call("conversations.create", {}, ws)) as Conversation;
    await fresh.call("conversations.choose_ai", { id: main.id, choice: usual }, ws);
    const agent = main.agent_ids[0]!;
    const task = (await fresh.call(
      "tasks.create",
      { title: "Proofread labels", agent_id: agent, about: { type: "conversation", id: main.id } },
      ws,
    )) as Task;
    const work = task.conversation_id!;
    const getChat = (id: string) =>
      fresh.call("conversations.get", { id }, ws) as Promise<Conversation & { ai_backups?: Choice[] }>;
    const run = (id: string) => fresh.call("runs.get", { id }, ws) as Promise<Run>;
    const retry = async () => {
      const attempt = (await fresh.call("tasks.delegate", { id: task.id, agent }, ws)) as Task;
      expect(attempt.conversation_id).toBe(work);
      return attempt.run_id!;
    };
    await expect.poll(async () => (await run(task.run_id!)).state).toBe("done");
    const paper = await paperDesk(fresh, ws);
    try {
      const choice = { provider_id: paper.account.id, model: paperModel, effort: null };
      const sibling = (await fresh.call(
        "conversations.create",
        { parent_id: main.id, kind: "side", title: "Envelope sizes" },
        ws,
      )) as Conversation;
      await fresh.call("conversations.choose_ai", { id: sibling.id, choice: backup }, ws);
      const defaults = await fresh.call("providers.choices", {}, ws);

      if (language === "hi") {
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
        );
        await page.setViewportSize({ width: 390, height: 844 });
      }
      await fresh.open(page, "/chat/" + work, ws);
      const picker = page.getByRole("button", { name: new RegExp(words.dialog + "$") });
      await picker.click();
      const dialog = page.getByRole("dialog", { name: words.dialog });
      await dialog.getByRole("combobox", { name: "AI", exact: true }).click();
      await page.getByRole("option", { name: "Paper desk", exact: true }).click();
      await dialog.getByRole("combobox", { name: words.model, exact: true }).click();
      await page.getByRole("option", { name: paperModel, exact: true }).click();

      await dialog.getByRole("button", { name: words.customize }).click();
      const backups = dialog.getByRole("group", { name: words.backups });
      await backups.getByRole("combobox", { name: "AI", exact: true }).click();
      await page.getByRole("option", { name: "OpenAI", exact: true }).click();
      await backups.getByRole("combobox", { name: words.model, exact: true }).click();
      await page.getByRole("option", { name: model, exact: true }).click();
      await backups.getByRole("combobox", { name: words.effort }).click();
      await page.getByRole("option", { name: words.high, exact: true }).click();
      await backups.getByRole("button", { name: words.add }).click();
      await expect(backups.getByRole("listitem")).toContainText(words.high);
      await dialog.getByRole("button", { name: words.save }).click();
      await expect(picker).toContainText("Paper desk");
      await expect.poll(async () => getChat(work)).toMatchObject({ choice, ai_backups: [backup] });

      fresh.ai.asked = [];
      paper.holdLimit();
      const first = await retry();
      await expect.poll(() => paper.asked.length).toBe(1);
      await picker.click();
      await expect(dialog.getByText(words.wait, { exact: true })).toBeVisible();
      await expect(dialog.getByRole("combobox")).toHaveCount(0);
      await page.keyboard.press("Escape");
      paper.sendLimit();
      await expect
        .poll(async () => run(first))
        .toMatchObject({
          state: "done",
          choice: backup,
          tried: [paper.account.id],
        });
      expect(fresh.ai.asked).toHaveLength(1);
      expect(fresh.ai.asked[0]?.model).toBe(model);

      paper.recover();
      const second = await retry();
      await expect.poll(async () => run(second)).toMatchObject({ state: "done", choice, tried: [] });
      expect(paper.asked).toHaveLength(2);
      expect(paper.asked[1]).toMatchObject({ model: paperModel });
      await page.reload();
      await picker.click();
      await dialog.getByRole("button", { name: words.history }).click();
      const replies = dialog.getByRole("list", { name: words.history }).getByRole("listitem");
      await expect(replies).toHaveCount(3);
      await expect(replies.nth(0)).toContainText(words.returned);
      await expect(replies.nth(0)).toContainText(paperModel);
      await expect(replies.nth(1)).toContainText(words.fallback);
      await expect(replies.nth(1)).toContainText(model);
      await expect(replies.nth(2)).toContainText(usual.model);
      expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);

      await dialog.getByRole("button", { name: words.inherit }).click();
      await dialog.getByRole("button", { name: words.save }).click();
      await expect.poll(async () => (await getChat(work)).ai_backups ?? null).toBeNull();
      expect(await getChat(work)).toMatchObject({ choice });
      expect(await getChat(main.id)).toMatchObject({ choice: usual });
      expect(await getChat(sibling.id)).toMatchObject({ choice: backup });
      expect(await fresh.call("providers.choices", {}, ws)).toEqual(defaults);
    } finally {
      paper.close();
    }
  });
}
