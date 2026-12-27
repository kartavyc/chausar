import type { Page } from "@playwright/test";
import type { Conversation, Message, MessageSent, QueuedMessage } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";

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
  await expect(queue.getByText("Include paintbrushes too")).toHaveCount(0);
  await expect(page.getByRole("article", { name: "You said" }).last()).toContainText(
    "Include paintbrushes too",
  );
  expect((await pending()).map((m) => [m.id, m.state])).toEqual([[held.message_id, "held"]]);
  const active = await chat();
  expect(active.active.map((r) => r.id)).toEqual([run.run_id]);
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
  await queue.getByRole("button", { name: "Add to current reply" }).click();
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
