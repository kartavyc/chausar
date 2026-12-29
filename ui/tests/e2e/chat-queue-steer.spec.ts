import type { Page } from "@playwright/test";
import type { Conversation, Message, MessageSent, QueuedMessage } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";
import { parallelTest } from "./parallel-team";

async function busyChat(page: Page, app: Stage) {
  const ws = await app.workspace("Oak Studio");
  const { id } = (await app.call("conversations.create", { title: "Supply list" }, ws)) as Conversation;
  const input = { conversation_id: id };
  await app.open(page, "/chat/" + id, ws);
  const run = (await app.call(
    "messages.send",
    { ...input, text: "Make a long list of supplies" },
    ws,
  )) as MessageSent;
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(
    "Line 1 of the list",
  );
  const wait = async (text: string) =>
    (await app.call("messages.send", { ...input, mode: "queue", text }, ws)) as MessageSent;
  const queue = page.getByRole("region", { name: "Waiting in line" });
  const pending = async () => (await app.call("messages.queue", input, ws)) as QueuedMessage[];
  const chat = async () => (await app.call("conversations.get", { id }, ws)) as Conversation;
  return { ws, id, input, run, queue, pending, wait, chat };
}

test("add a correction to the current reply without stopping the original work", async ({
  page,
  app,
}, info) => {
  const { ws, input, run, queue, pending, wait, chat } = await busyChat(page, app);
  const held = await wait("Save this for later");
  await app.call("messages.queue_hold", { id: held.message_id }, ws);
  const correction = await wait("Include paintbrushes too");
  const add = queue.getByRole("button", { name: "Add to current reply" });
  await expect(add).toHaveCount(1);
  await expect(queue.getByRole("button", { name: "Stop the current work and send this now" })).toHaveCount(1);
  await page.screenshot({ path: info.outputPath("queue.png") });
  await add.click();
  await expect(queue.getByText("Sent to the AI. Waiting for confirmation.")).toBeVisible();
  expect((await chat()).active.map((r) => r.id)).toEqual([run.run_id]);
  await expect(queue.getByText("Include paintbrushes too")).toHaveCount(0, { timeout: 20_000 });
  await expect(page.getByText("The AI accepted the correction.", { exact: true })).toBeVisible();
  await expect(page.getByRole("article", { name: "You said" }).last()).toContainText(
    "Include paintbrushes too",
  );
  expect((await pending()).map((m) => [m.id, m.state])).toEqual([[held.message_id, "held"]]);
  await expect.poll(async () => (await chat()).active).toEqual([]);
  expect(await app.call("runs.get", { id: run.run_id }, ws)).toMatchObject({ state: "done", turn: 1 });
  const history = (await app.call("messages.list", input, ws)) as Message[];
  expect(history.filter((m) => m.id === correction.message_id)).toHaveLength(1);
  await app.call("runs.stop", input, ws);
});

test("a waiting message can start a fresh chat without carrying over the old conversation", async ({
  page,
  app,
}, info) => {
  const { ws, id, input, run, queue, pending, wait, chat } = await busyChat(page, app);
  const draft = page.getByRole("textbox", { name: /Message/ }).last();
  await draft.fill("Unsent change to the list");
  const separate = await wait("Prepare an estimate");
  await queue.getByRole("button", { name: "Move", exact: true }).click();
  const start = page.getByRole("menuitem", { name: /Move to new chat/ });
  await expect(start).toBeVisible();
  await page.screenshot({ animations: "disabled", path: info.outputPath("move.png") });
  await start.click();
  await expect.poll(() => new URL(page.url()).pathname).not.toBe("/chat/" + id);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  await expect(page.getByRole("article", { name: "You said" })).toContainText("Prepare an estimate");
  const child = new URL(page.url()).pathname.split("/").at(-1);
  const messages = (await app.call("messages.list", { conversation_id: child }, ws)) as Message[];
  expect(messages.some((m) => m.id === separate.message_id)).toBe(true);
  expect(await pending()).toEqual([]);
  expect((await chat()).active.map((r) => r.id)).toEqual([run.run_id]);
  await page.goBack();
  await expect(draft).toHaveValue("Unsent change to the list");
  await app.call("runs.stop", input, ws);
});

test("a teammate's waiting message cannot borrow the owner's access, but can start their own reply", async ({
  fresh: app,
  page,
}, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Two artists");
  const chat = (await app.call("conversations.create", { title: "Studio supplies" }, ws)) as Conversation;
  const input = { conversation_id: chat.id };
  await app.call("agents.update", { id: chat.agent_ids[0], autonomy: "autonomous" }, ws);
  const { code } = (await app.call("devices.pair_start", {
    name: "Asha",
    role: "member",
    workspaces: [ws],
  })) as { code: string };
  const pair = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await pair.json()) as { ok: { token: string; device_id: string } };
  const member = caller(app.url, ok.token);
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/chat/" + chat.id);
  const owner = (await app.call(
    "messages.send",
    { ...input, text: "Make a long list of supplies" },
    ws,
  )) as MessageSent;
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(
    "Line 1 of the list",
  );
  // Reading a branch first used to make a later queued message invisible to
  // this member. Branch copies and queued messages share the msg_ prefix.
  const copy = (await app.call(
    "conversations.branch",
    { id: chat.id, message_id: owner.message_id },
    ws,
  )) as Conversation;
  const copied = (await member("messages.list", { conversation_id: copy.id }, ws)) as Message[];
  expect(copied).toHaveLength(1);
  expect(copied[0]?.id).not.toBe(owner.message_id);
  const text = "Review blue paint";
  const queued = (await member("messages.send", { ...input, text, mode: "queue" }, ws)) as MessageSent;
  expect(queued.delivery).toBe("queued");
  const current = (await member("conversations.get", { id: chat.id }, ws)) as Conversation;
  await expect(
    member(
      "messages.queue_now",
      {
        id: queued.message_id,
        expected_text: text,
        expected_run_id: owner.run_id,
        expected_turn: current.active[0]?.turn,
      },
      ws,
    ),
  ).rejects.toThrow("It is still in line.");

  const queue = page.getByRole("region", { name: "Waiting in line" });
  await expect(queue).toContainText("Someone else started this reply.");
  await queue.getByRole("button", { name: "Add to current reply" }).click();
  await expect(queue.getByRole("alert")).toContainText("You do not have permission to add this message.");
  await expect(queue.getByRole("alert")).toContainText("It is still in line.");
  await expect(queue.getByText("Review blue paint")).toBeVisible();
  await page.screenshot({ path: info.outputPath("member.png"), animations: "disabled" });
  await queue.getByRole("button", { name: "Dismiss" }).click();
  await queue.getByRole("button", { name: "Move", exact: true }).click();
  await page.getByRole("menuitem", { name: /Move to new chat/ }).click();
  await expect(page.getByRole("article", { name: "You said" })).toContainText("Review blue paint");
  const child = new URL(page.url()).pathname.split("/").at(-1);
  expect(child).not.toEqual(chat.id);
  const runs = (await app.call("runs.list", { conversation_id: child }, ws)) as {
    actor: { device_id: string };
    autonomy: string;
  }[];
  expect(runs[0]?.actor.device_id).toBe(ok.device_id);
  expect(runs[0]?.autonomy).toBe("prepare");
  const original = (await app.call("conversations.get", { id: chat.id }, ws)) as Conversation;
  expect(original.active.map((r) => r.id)).toEqual([owner.run_id]);
  await app.call("runs.stop", input, ws);
});

test("stop and send delivers only the urgent item and leaves the held edit alone", async ({
  page,
  app,
}, info) => {
  await page.setViewportSize({ width: 390, height: 798 });
  const { ws, input, run, queue, pending, wait } = await busyChat(page, app);
  const held = await wait("Hold my shopping list");
  await app.call("messages.queue_hold", { id: held.message_id }, ws);
  const urgent = await wait("Check the deadline instead");
  const now = queue.getByRole("button", { name: "Stop the current work and send this now" });
  await expect(now).toHaveCount(1);
  await expect(now).toHaveText("Stop and send");
  await expect(now).toBeInViewport();
  await page.screenshot({ path: info.outputPath("priority.png") });
  await now.click();
  await expect(now).toHaveCount(0);
  await expect(page.getByRole("article", { name: "You said" }).last()).toContainText(
    "Check the deadline instead",
  );
  expect(await app.call("runs.get", { id: run.run_id }, ws)).toMatchObject({ state: "stopped" });
  expect((await pending()).map((m) => [m.id, m.state])).toEqual([[held.message_id, "held"]]);
  const history = (await app.call("messages.list", input, ws)) as Message[];
  expect(history.filter((m) => m.id === urgent.message_id)).toHaveLength(1);
});

parallelTest("a queued correction reaches only the second working provider once", async ({ page, team }) => {
  const { app, ws, input, chat, box, runs, history, first, second } = team;
  const text = "@" + second.agent.name + " include the blue swatches";
  await box.fill(text);
  await box.press("Control+Enter");
  const queue = page.getByRole("region", { name: "Waiting in line" });
  await expect(queue.getByText(text)).toBeVisible();
  const queued = (await app.call("messages.queue", input, ws)) as QueuedMessage[];
  expect(queued).toHaveLength(1);
  await expect(queue.getByRole("button", { name: /Stop the current work/ })).toHaveCount(0);
  const add = queue.getByRole("button", { name: /Add to current reply/ });
  await expect(add).toHaveAccessibleName("Add to current reply from " + second.agent.name);
  await add.click();
  await expect(queue.getByText("Sent to the AI. Waiting for confirmation.")).toBeVisible();
  expect((await chat()).active).toEqual([first.run, second.run]);
  second.agent.finish();
  await expect.poll(() => second.agent.requests.length).toBe(2);
  await expect(queue).toHaveCount(0);
  first.agent.finish();
  await expect.poll(async () => (await chat()).active).toEqual([]);
  expect(await runs()).toHaveLength(2);
  for (const { run, agent } of [first, second]) {
    expect(await app.call("runs.get", { id: run.id }, ws)).toMatchObject({
      agent_id: agent.id,
      state: "done",
      turn: run.turn,
      choice: { provider_id: agent.provider_id },
    });
  }
  expect(first.agent.requests).toHaveLength(1);
  expect(JSON.stringify(first.agent.requests)).not.toContain(text);
  expect(second.agent.requests).toHaveLength(2);
  expect(second.agent.requests[1]).toEqual([...second.agent.requests[0]!, text]);
  expect((await history()).filter((m) => m.id === queued[0]!.id)).toHaveLength(1);
  await expect(first.article.last()).toContainText(first.agent.name + " finished the outline.");
  await expect(second.article.last()).toContainText(second.agent.name + " revised the outline.");
});

parallelTest(
  "an unnamed correction needs a choice and cannot join the wrong reply",
  async ({ page, team }) => {
    const { app, ws, input, first, second, chat } = team;
    const text = "Include the oak samples";
    const { message_id } = (await app.call(
      "messages.send",
      { ...input, mode: "queue", text, to: [second.agent.id] },
      ws,
    )) as MessageSent;
    const queue = page.getByRole("region", { name: "Waiting in line" });
    const choose = queue.getByRole("button", { name: "Choose a reply" });
    await expect(choose).toBeVisible();
    await expect(
      queue.getByRole("button", { name: /Add to current reply|Stop the current work/ }),
    ).toHaveCount(0);
    await choose.click();
    await page.getByRole("menuitem", { name: "Add to current reply from " + first.agent.name }).click();
    await expect(queue.getByRole("alert")).toContainText("This message is for a different agent.");
    await expect(queue.getByRole("alert")).toContainText("It is still in line.");
    expect(await app.call("messages.queue", input, ws)).toMatchObject([{ id: message_id, text }]);
    await queue.getByRole("button", { name: "Dismiss" }).click();
    await choose.click();
    await page.getByRole("menuitem", { name: "Add to current reply from " + second.agent.name }).click();
    await expect(queue.getByText("Sent to the AI. Waiting for confirmation.")).toBeVisible();
    first.agent.finish();
    second.agent.finish();
    await expect(queue).toHaveCount(0);
    await expect.poll(async () => (await chat()).active).toEqual([]);
    expect(first.agent.requests).toHaveLength(1);
    expect(second.agent.requests).toHaveLength(2);
    expect(second.agent.requests[1]).toEqual([...second.agent.requests[0]!, text]);
  },
);

parallelTest("stop and send is available only for the sole remaining recipient", async ({ page, team }) => {
  const { app, ws, input, first, second, chat, history, runs } = team;
  const queue = page.getByRole("region", { name: "Waiting in line" });
  const now = queue.getByRole("button", { name: /Stop the current work/ });
  const wait = async (text: string) =>
    (await app.call("messages.send", { ...input, text, mode: "queue" }, ws)) as MessageSent;
  const broadcast = await wait("@everyone keep these notes");
  const other = await wait("@Asha save the draft");
  const urgent = await wait("@Bina check the deadline instead");
  await expect(queue.getByRole("listitem")).toHaveCount(3);
  await expect(now).toHaveCount(0);
  await expect(
    queue
      .getByRole("listitem")
      .filter({ hasText: "@everyone" })
      .getByRole("button", { name: /Add to|Choose a reply/ }),
  ).toHaveCount(0);
  first.agent.finish();
  await expect.poll(async () => (await chat()).active).toEqual([second.run]);
  await expect(now).toHaveCount(1);
  const addressed = queue.getByRole("listitem").filter({ hasText: "@Bina" });
  await expect(addressed.getByRole("button", { name: /Stop the current work/ })).toBeVisible();
  await app.call("messages.queue_hold", { id: broadcast.message_id }, ws);
  await now.click();
  await expect.poll(second.agent.closed).toBe(true);
  await expect.poll(async () => (await chat()).active).toEqual([]);
  expect((await runs()).map((r) => [r.agent_id, r.state])).toEqual([
    [second.agent.id, "done"],
    [second.agent.id, "stopped"],
    [first.agent.id, "done"],
  ]);
  expect(await app.call("messages.queue", input, ws)).toMatchObject([
    { id: broadcast.message_id, state: "held" },
    { id: other.message_id, state: "waiting" },
  ]);
  expect(first.agent.requests).toHaveLength(1);
  expect(second.agent.requests).toHaveLength(2);
  expect(second.agent.requests[1]?.at(-1)).toContain("check the deadline instead");
  expect((await history()).filter((m) => m.id === urgent.message_id)).toHaveLength(1);
});

for (const outcome of ["reject", "disconnect", "interrupt"] as const) {
  parallelTest(
    `a provider can ${outcome} a correction after dispatch and the author can recover once`,
    async ({ page, team }) => {
      const { app, ws, input, first, second, chat, history, runs } = team;
      const text = "@Bina keep my job, international freelance, plan first";
      const sent = (await app.call("messages.send", { ...input, text, mode: "queue" }, ws)) as MessageSent;
      const queue = page.getByRole("region", { name: "Waiting in line" });
      const pending = () => app.call("messages.queue", input, ws);
      const reason = "The AI did not confirm this correction. Check the reply before sending again.";
      second.agent.onCorrection(outcome);
      await queue.getByRole("button", { name: "Add to current reply from Bina" }).click();
      await expect(queue.getByText("Sent to the AI. Waiting for confirmation.")).toBeVisible();
      await expect(queue.getByRole("button", { name: "Send again" })).toHaveCount(0);
      expect(await pending()).toMatchObject([{ id: sent.message_id, reason: "steer_pending" }]);
      first.agent.finish();
      await expect.poll(async () => (await chat()).active).toEqual([second.run]);
      second.agent.finish();
      await expect.poll(() => second.agent.requests.length).toBe(2);
      expect(second.agent.requests[1]?.at(-1)).toBe(text);
      if (outcome !== "interrupt") await expect(queue.getByText(reason)).toBeVisible();
      await app.kill();
      await app.restart();
      await app.open(page, "/chat/" + input.conversation_id, ws);
      await expect(queue.getByText(reason)).toHaveCount(1);
      await expect(queue.getByText(text)).toBeVisible();
      await expect.poll(async () => (await chat()).active).toEqual([]);
      expect(await pending()).toMatchObject([
        { id: sent.message_id, state: "after_stop", reason: "steer_unconfirmed", text },
      ]);
      expect((await history()).filter((m) => m.id === sent.message_id)).toHaveLength(0);
      expect(second.agent.requests).toHaveLength(2);
      expect(await runs()).toHaveLength(2);
      await queue.getByRole("button", { name: "Change" }).click();
      const updated = "@Bina नौकरी रखनी है। पहले योजना दिखाओ।";
      await queue.getByRole("textbox", { name: "Change this message" }).fill(updated);
      await queue.getByRole("button", { name: "Save", exact: true }).click();
      await expect(queue.getByText(updated)).toBeVisible();
      expect(second.agent.requests).toHaveLength(2);
      await queue.getByRole("button", { name: "Send again" }).click();
      await expect(queue).toHaveCount(0);
      await expect.poll(() => second.agent.requests.length).toBe(3);
      await expect.poll(async () => (await chat()).active).toEqual([]);
      expect((await history()).filter((m) => m.id === sent.message_id)).toHaveLength(1);
      expect(await runs()).toHaveLength(3);
      expect(second.agent.requests[2]?.at(-1)).toContain(updated);
      expect(JSON.stringify(second.agent.requests[2])).not.toContain(text);
      expect(first.agent.requests).toHaveLength(1);
    },
  );
}
