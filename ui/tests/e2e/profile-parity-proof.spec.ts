import type { Page } from "@playwright/test";
import type { Agent, Approval, Conversation, Provider } from "../../src/contracts";
import { expect, KEYS, reviewModel, reviewProvider, test, type Stage } from "./fixtures";
import { png } from "./pictures";
import { startReader } from "./research-models";

async function propose(app: Stage, page: Page, ws: string, prompt: string, input: object, hindi = false) {
  const chat = (await app.call("conversations.create", { title: "Packing desk" }, ws)) as Conversation;
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "agents.list", input: {} } }),
      () => ({ tool: { name: "agents.propose_profile", input: { ...input } } }),
      () => ({ text: "Finished reviewing the packing desk." }),
    ],
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const composer = page.locator("textarea[data-message]").last();
  await composer.fill(prompt);
  await composer.press("Enter");
  const card = page.getByRole("article", {
    name: hindi ? "एजेंट की प्रोफ़ाइल के बदलाव देखें" : "Review agent profile changes",
  });
  await expect(card).toBeVisible();
  return { card, manager: chat.agent_ids[0]! };
}

test("one chat review finishes model, alerts, picture and access for the named teammate", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("Sample sari store");
  const model = "gpt-5-fixture";
  app.ai.models = [model];
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const server = await startReader();
  try {
    const backup = async (name: string) => {
      const { id } = (await app.call(
        "providers.add",
        {
          name,
          base_url: server.base_url,
          key: KEYS.good,
          manual_model: "stock-check",
        },
        ws,
      )) as Provider;
      await app.call("providers.allow_work", { id, allowed: true }, ws);
      return { provider_id: id, model: "stock-check" };
    };
    const east = await backup("East desk");
    const west = await backup("West desk");
    const { id } = (await app.call(
      "agents.create",
      {
        name: "Nila",
        role: "Sales",
        autonomy: "prepare",
        notify: "needs_you",
        network: true,
        wait_for_ai: true,
        fallbacks: [west, east],
      },
      ws,
    )) as Agent;
    const read = (agent = id) => app.call("agents.get", { id: agent }, ws) as Promise<Agent>;
    const before = await read();
    const ai = { provider_id: "openai", model, effort: "high" };
    const edits = {
      name: "Neela",
      role: "Packing lead",
      instructions: "Count each sari before wrapping it.",
      fallbacks: [east, west],
      wait_for_ai: false,
      autonomy: "suggest",
      tools: ["files.list"],
      network: false,
      notify: "nothing",
    };
    const prompt =
      "Rename Nila to Neela, our packing lead. Count each sari before wrapping it. Use OpenAI " +
      model +
      " with high reasoning. Try East desk then West desk automatically. Only suggest and list files, no network. Mute alerts by default. I also want a picture, extra access and separate personal notices.";
    const { card, manager } = await propose(app, page, ws, prompt, {
      id,
      changes: { ...edits, ai },
      deferred: ["portrait", "further_access", "personal_notifications"],
    });
    const peer = await read(manager);
    const picture = card.getByRole("button", { name: "Choose picture" });
    const access = card.getByText("What it may do", { exact: true });
    const save = card.getByRole("button", { name: "Save reviewed changes" });
    await expect(card).toContainText(/1\. West desk.*2\. East desk/s);
    await expect(card).toContainText(/1\. East desk.*2\. West desk/s);
    for (const text of [
      edits.role,
      edits.instructions,
      model,
      "A lot",
      "files.list",
      "Nothing",
      "Choose or generate a picture here after saving",
      "Review other access changes",
      "Choose your own notifications here after saving",
    ]) {
      await expect(card).toContainText(text);
    }
    await expect(picture).toHaveCount(0);
    await expect(access).toHaveCount(0);
    expect(await read()).toEqual(before);
    await page.reload();
    await save.click();
    await expect(card).toContainText("Reviewed profile changes saved");
    expect(await read()).toMatchObject({ ...edits, ...ai });
    expect((await read()).portrait).toBeFalsy();
    const path = page.url();
    const personal = () => app.call("agents.notification_preference", { id }, ws);
    await expect.poll(personal).toMatchObject({ mode: "inherit", effective_notify: "nothing" });
    await card.getByText("My notifications", { exact: true }).click();
    await card.getByRole("radio", { name: /Whenever it finishes/ }).click();
    await expect.poll(personal).toMatchObject({ mode: "inherit" });
    await card.getByRole("button", { name: "Save my notice preference" }).click();
    await expect.poll(personal).toMatchObject({ mode: "everything", default_notify: "nothing" });
    await card.getByText("My notifications", { exact: true }).click();
    const choose = async () => {
      const [chooser] = await Promise.all([page.waitForEvent("filechooser"), picture.click()]);
      await chooser.setFiles({
        name: "sari.png",
        mimeType: "image/png",
        buffer: Buffer.from(png(), "base64"),
      });
    };
    await choose();
    const crop = page.getByRole("dialog", { name: "Crop picture" });
    await crop.getByRole("button", { name: "Cancel" }).click();
    expect((await read()).portrait).toBeFalsy();
    await choose();
    await expect(crop).toContainText(edits.name);
    await crop.getByRole("button", { name: "Save picture" }).click();
    await expect(page.getByRole("button", { name: "Replace picture" })).toBeVisible();
    const portrait = (await read()).portrait;
    expect(portrait).toHaveLength(32);
    await access.click();
    await expect(page).toHaveURL(path);
    await expect(page.getByRole("radio", { name: /^Only suggests/ })).toBeChecked();
    await page.getByRole("radio", { name: /^Prepares, then asks/ }).click();
    const grant = page.getByRole("dialog", { name: "Let Neela do more?" });
    await expect(grant).toContainText("Changing records in Chausar");
    await grant.getByRole("button", { name: "Allow it" }).click();
    await expect.poll(read).toMatchObject({ autonomy: "prepare" });
    await page.reload();
    await expect(page).toHaveURL(path);
    await expect(card.getByRole("button", { name: "Replace picture" })).toBeVisible();
    await access.click();
    await expect(card.getByRole("radio", { name: /^Prepares, then asks/ })).toBeChecked();
    expect(await read()).toMatchObject({ ...edits, ...ai, portrait, autonomy: "prepare" });
    const unchanged = await read(manager);
    expect(unchanged.portrait).toEqual(peer.portrait);
    expect(unchanged).toMatchObject({
      name: peer.name,
      autonomy: peer.autonomy,
      notify: peer.notify,
    });
  } finally {
    server.stop();
  }
});

test("turning off management withdraws the chat proposal and a stale check-in grant cannot restore it", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample stationery shop");
  const { id } = (await app.call("agents.create", { name: "Rupa", role: "Stock clerk" }, ws)) as Agent;
  const { card, manager } = await propose(app, page, ws, "Make Rupa our packing supervisor.", {
    id,
    changes: { role: "Packing supervisor" },
  });
  const save = card.getByRole("button", { name: "Save changes", exact: true });
  await expect(save).toBeVisible();
  const [request] = (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
  expect(request).toMatchObject({ tool: "agents.propose_profile", facts: { object_id: id } });
  const settings = await page.context().newPage();
  const other = await page.context().newPage();
  const read = () => app.call("agents.get", { id: manager }, ws);
  const group = (window: Page) => window.getByRole("radiogroup", { name: "Manage other agents" });
  const off = (window: Page) => group(window).getByRole("radio", { name: "Off", exact: true });
  const extend = group(settings).getByRole("radio", { name: /recurring check-ins/ });
  const allow = settings.getByRole("dialog").getByRole("button", { name: "Allow it" });
  try {
    for (const view of [settings, other]) {
      await app.open(view, "/agents/" + manager + "?tab=may", ws);
      await expect(group(view).getByRole("radio", { name: /^Only in your direct chats/ })).toBeChecked();
    }
    await extend.click();
    await expect(allow).toBeVisible();
    await off(other).click();
    await expect(off(other)).toBeChecked();
    await expect
      .poll(() => app.call("approvals.get", { id: request!.id }, ws))
      .toMatchObject({ state: "withdrawn" });
    await expect(save).toHaveCount(0);
    await allow.click();
    await expect(settings.getByText(/This setting changed elsewhere/).first()).toBeVisible();
    await settings.reload();
    await expect(off(settings)).toBeChecked();
    await extend.click();
    await allow.click();
    await expect.poll(read).toMatchObject({ management: { mode: "chat_and_check_ins" } });
    await settings.reload();
    await expect(extend).toBeChecked();
    await page.reload();
    await expect(card).toContainText("No longer needed");
    await expect(save).toHaveCount(0);
    expect(await app.call("agents.get", { id }, ws)).toMatchObject({
      role: "Stock clerk",
      management: { mode: "chat" },
    });
    expect(await app.call("approvals.list", { state: "pending" }, ws)).toEqual([]);
  } finally {
    await settings.close();
    await other.close();
  }
});

test("a confirmation opened before Only suggests cannot silently restore file and command access", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample stationery counter");
  const { id } = (await app.call("agents.create", { name: "Ira", autonomy: "prepare" }, ws)) as Agent;
  const path = "/agents/" + id + "?tab=may";
  const other = await page.context().newPage();
  const read = () => app.call("agents.get", { id }, ws);
  try {
    await app.open(page, path, ws);
    await app.open(other, path, ws);
    await page.getByRole("radio", { name: /^Runs it alone/ }).click();
    const dialog = page.getByRole("dialog", { name: "Let Ira do more?" });
    await expect(dialog).toContainText("Sending messages, without asking you");
    await expect(dialog).not.toContainText("Changing records in Chausar");
    await other.getByRole("radio", { name: /^Only suggests/ }).click();
    await expect.poll(read).toMatchObject({ autonomy: "suggest" });
    await dialog.getByRole("button", { name: "Allow it" }).click();
    await expect(dialog).toBeHidden();
    await expect(
      page.getByText(/This setting changed elsewhere. Review the current permissions/).first(),
    ).toBeVisible();
    expect(await read()).toMatchObject({ autonomy: "suggest" });
    await expect(page.getByRole("radio", { name: /^Only suggests/ })).toBeChecked();
    await page.getByRole("radio", { name: /^Runs it alone/ }).click();
    await expect(dialog).toContainText("Changing records in Chausar");
    await dialog.getByRole("button", { name: "Allow it" }).click();
    await expect.poll(read).toMatchObject({ autonomy: "autonomous" });
  } finally {
    await other.close();
  }
});

test("a late file approval from the second backup cannot act after the owner turns review off", async ({
  reviewApp: app,
  page,
}) => {
  const ws = await app.workspace("Sample cotton shop");
  const models = [reviewModel, "gpt-4.1-mini", "gpt-4o"];
  const agentModel = "gpt-4.1";
  app.ai.models = [...models, agentModel];
  await app.call("providers.detect", { id: reviewProvider }, ws);
  const chat = (await app.call("conversations.create", { title: "Count fabric" }, ws)) as Conversation;
  await app.call(
    "agents.update",
    { id: chat.agent_ids[0], provider_id: reviewProvider, model: agentModel, autonomy: "prepare" },
    ws,
  );
  await app.open(page, "/settings/ai", ws);
  const add = page.getByRole("button", { name: "Add backup review model" });
  const picker = (i: number) =>
    page.getByRole("combobox", { name: i ? "Backup review model " + i : "Primary review model" });
  for (const [i, model] of models.entries()) {
    if (i) await add.click();
    await picker(i).click();
    await page.getByRole("option", { name: "Review fixture · " + model, exact: true }).click();
  }
  await expect(add).toBeDisabled();
  await page.getByLabel("Daily spending cap in US dollars").fill("1.00");
  await page.getByRole("button", { name: "Save automatic review" }).click();
  await expect(page.getByText("Automatic approval review is on.")).toBeVisible();
  await page.reload();
  for (const [i, model] of models.entries()) await expect(picker(i)).toContainText(model);
  const disable = page.getByRole("button", { name: "Turn off automatic review" });
  await expect(disable).toBeEnabled();
  const input = { path: "sample-cotton.txt", text: "Twelve rolls of green cotton.", expect_version: 0 };
  const prompt = "Write down the sample cotton count.";
  const answer = Promise.withResolvers<void>();
  let requested = false;
  app.ai.refused = models.slice(0, 2);
  app.ai.asked = [];
  app.ai.turns.push(
    {
      when: "file_write",
      steps: [
        async () => {
          requested = true;
          await answer.promise;
          return { text: '{"decision":"allow"}' };
        },
      ],
    },
    {
      when: prompt,
      steps: [() => ({ tool: { name: "files.write", input } }), () => ({ text: "Review finished." })],
    },
  );
  try {
    await app.call("messages.send", { conversation_id: chat.id, text: prompt }, ws);
    await expect.poll(() => requested).toBe(true);
    await disable.click();
    await expect(page.getByText("Automatic approval review is off.")).toBeVisible();
  } finally {
    answer.resolve();
  }
  const decisions = async () =>
    ((await app.call("permissions.decisions", {}, ws)) as { tool: string; review?: unknown }[]).filter(
      (d) => d.tool === "files.write" && d.review,
    );
  await expect
    .poll(decisions)
    .toMatchObject([{ review: { attempts: ["unavailable", "unavailable", "allow"], outcome: "changed" } }]);
  const reviews = app.ai.asked.filter((req) => req.model === models[2]);
  expect(reviews).toHaveLength(1);
  expect(reviews[0]!.tools ?? []).toEqual([]);
  expect(JSON.stringify(reviews)).not.toContain(input.path);
  expect(JSON.stringify(reviews)).not.toContain(input.text);
  const pending = () => app.call("approvals.list", { state: "pending" }, ws);
  await expect.poll(pending).toMatchObject([{ tool: "files.write", input }]);
  await page.goto(app.url + "/permissions");
  await expect(page.getByText(/The review settings or request changed/).first()).toBeVisible();
  await page.goto(app.url + "/approvals");
  const card = page.getByRole("article").filter({ hasText: input.path });
  await card.getByRole("button", { name: "No", exact: true }).click();
  await expect.poll(pending).toEqual([]);
  expect(await app.call("files.list", {}, ws)).not.toContainEqual(
    expect.objectContaining({ name: input.path }),
  );
});

test("a tool change requires a new review even when the agent's level stayed the same", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample bindery");
  const { id } = (await app.call(
    "agents.create",
    { name: "Sana", autonomy: "prepare", tools: ["objects.query"] },
    ws,
  )) as Agent;
  const read = () => app.call("agents.get", { id }, ws);
  await app.open(page, "/agents/" + id + "?tab=may", ws);
  await page.getByRole("radio", { name: /^Runs it alone/ }).click();
  const dialog = page.getByRole("dialog", { name: "Let Sana do more?" });
  await expect(dialog).toBeVisible();
  const tools = ["objects.query", "files.write"];
  await app.call("agents.update", { id, tools }, ws);
  await dialog.getByRole("button", { name: "Allow it" }).click();
  await expect(
    page.getByText(/This setting changed elsewhere. Review the current permissions/).first(),
  ).toBeVisible();
  expect(await read()).toMatchObject({ autonomy: "prepare", tools });
  await expect(page.getByRole("radio", { name: /^Prepares, then asks/ })).toBeChecked();
});

for (const language of ["en", "hi"] as const) {
  test(`an increase needs its own answer and checks the current profile in ${language}`, async ({
    app,
    page,
  }) => {
    const hindi = language === "hi";
    const ws = await app.workspace("Sample print desk");
    const { id } = (await app.call(
      "agents.create",
      { name: "Lila", autonomy: "suggest", tools: ["files.list"], network: false },
      ws,
    )) as Agent;
    const read = () => app.call("agents.get", { id }, ws);
    await page.addInitScript(
      (value) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: value })),
      language,
    );
    const prompt = hindi
      ? "लीला को पैकिंग का काम दें और इंटरनेट की अनुमति माँगें।"
      : "Make Lila a packer and ask for internet access.";
    const { card } = await propose(
      app,
      page,
      ws,
      prompt,
      {
        id,
        changes: {
          role: "Packer",
          notify: "nothing",
          autonomy: "prepare",
          tools: ["files.list", "files.read"],
          network: true,
        },
      },
      hindi,
    );
    await card.getByRole("button", { name: hindi ? "जाँचे गए बदलाव सहेजें" : "Save reviewed changes" }).click();
    const review = card.getByRole("button", { name: hindi ? "बढ़ी हुई पहुँच जाँचें" : "Review increased access" });
    await review.click();
    const dialog = page.getByRole("dialog", { name: hindi ? "Lila को और करने दें?" : "Let Lila do more?" });
    await expect(dialog).toContainText("files.read");
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    expect(await read()).toMatchObject({
      role: "Packer",
      notify: "nothing",
      autonomy: "suggest",
      tools: ["files.list"],
      network: false,
    });
    await review.click();
    const allow = dialog.getByRole("button", { name: hindi ? "अनुमति दें" : "Allow it" });
    await expect(allow).toBeVisible();
    if (!hindi) {
      const other = await page.context().newPage();
      try {
        await app.open(other, "/agents/" + id + "?tab=may", ws);
        await other.getByRole("radio", { name: /^Prepares, then asks/ }).click();
        await other.getByRole("dialog").getByRole("button", { name: "Allow it" }).click();
        await expect.poll(read).toMatchObject({ autonomy: "prepare" });
        await allow.click();
        await expect(card).toContainText("The profile proposal is out of date");
        expect(await read()).toMatchObject({ tools: ["files.list"], network: false });
      } finally {
        await other.close();
      }
    } else {
      await allow.click();
      await expect(card).toContainText("जाँची गई पहुँच लागू हो गई है।");
      expect(await read()).toMatchObject({
        autonomy: "prepare",
        tools: ["files.list", "files.read"],
        network: true,
      });
    }
  });
}
