import { expect, test, KEYS, type Stage } from "./fixtures";
import type { Page } from "@playwright/test";
import type { Conversation } from "../../src/contracts";

const model = "gpt-5-fixture";
const pick = (page: Page) => page.getByRole("button", { name: /AI for this chat$/ });
const apply = (page: Page) => page.getByRole("button", { name: "Use for this chat" });
const editor = (page: Page) => page.getByRole("dialog", { name: "AI for this chat" });
const openChat = (app: Stage, ws: string) =>
  app.call("conversations.create", {}, ws) as Promise<Conversation>;
const current = (app: Stage, ws: string, id: string) =>
  app.call("conversations.get", { id }, ws) as Promise<Conversation>;
const expected = { provider_id: "openai", model, effort: "high" };
async function choose(page: Page) {
  await pick(page).click();
  await chooseInDialog(page);
}
async function chooseInDialog(page: Page) {
  const dialog = editor(page);
  await dialog.getByRole("combobox", { name: "AI", exact: true }).click();
  await expect(page.getByRole("option")).toHaveCount(2);
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await dialog.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: model }).click();
  await dialog.getByRole("combobox", { name: "How much it thinks" }).click();
  await page.getByRole("option", { name: "A lot", exact: true }).click();
}

test.beforeEach(async ({ fresh }) => {
  fresh.ai.models = ["small-test-1", model];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
});

test("a draft remembers the model and the reply leaves a record after resetting the chat", async ({
  fresh,
  page,
}, info) => {
  const ws = await fresh.workspace("Model choices");
  const other = await openChat(fresh, ws);
  await fresh.open(page, "/chat/new", ws);
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("Write a short update");
  await choose(page);
  await page.screenshot({ path: info.outputPath("pick.png") });
  await apply(page).click();
  await page.reload();
  await expect(pick(page)).toContainText(model);
  await expect(box).toHaveValue("Write a short update");
  await box.press("Enter");
  const reply = page.getByRole("article", { name: "Chausar said" });
  await expect(reply).toContainText(model);
  const id = new URL(page.url()).pathname.split("/").pop()!;
  await expect.poll(async () => (await current(fresh, ws, id)).active.length).toBe(0);
  expect((await current(fresh, ws, id)).choice).toEqual(expected);
  expect((await current(fresh, ws, other.id)).choice ?? null).toBeNull();
  await expect(pick(page)).toContainText("A lot");
  await pick(page).click();
  await editor(page).getByRole("button", { name: "Return to agent settings" }).click();
  await apply(page).click();
  await expect(pick(page)).not.toContainText(model);
  await expect(reply).toContainText(model);
  expect((await current(fresh, ws, id)).choice ?? null).toBeNull();
  await page.goto(fresh.url + "/chat/new");
  await expect(pick(page)).not.toContainText(model);
});

test("changing one conversation updates a member's view, but only the owner can edit it", async ({
  page,
  fresh,
  browser,
}, info) => {
  const ws = await fresh.workspace("Shared work");
  const c = await openChat(fresh, ws);
  const name = "Dev";
  const { code } = (await fresh.call("devices.pair_start", { name, role: "member", workspaces: [ws] })) as {
    code: string;
  };
  const response = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const other = await browser.newPage({ viewport: { width: 390, height: 844 } });
  try {
    await other.goto(fresh.url + "/#token=" + ok.token);
    await other.goto(fresh.url + "/chat/" + c.id);
    await expect(pick(other)).toBeVisible();
    await fresh.open(page, "/chat/" + c.id, ws);
    await choose(page);
    await apply(page).click();
    await expect(pick(other)).toContainText(model);
    await pick(other).click();
    await expect(editor(other)).toContainText("Only the owner");
    await expect(editor(other).getByRole("combobox")).toHaveCount(0);
    await expect(editor(other).getByRole("button", { name: "Check an installed AI" })).toHaveCount(0);
    await other.screenshot({ path: info.outputPath("member.png") });
    expect((await current(fresh, ws, c.id)).choice).toEqual(expected);
  } finally {
    await other.close();
  }
});

test("a stale selection cannot overwrite another owner's choice or switch during queued work", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Safe switch");
  const c = await openChat(fresh, ws);
  await fresh.open(page, "/chat/" + c.id, ws);
  await choose(page);
  await fresh.call(
    "conversations.choose_ai",
    { id: c.id, choice: { provider_id: "openai", model: "small-test-1" }, previous: null },
    ws,
  );
  await expect(editor(page)).toContainText("changed in another window");
  await expect(apply(page)).toBeDisabled();
  await page.keyboard.press("Escape");
  await fresh.call("conversations.pause", { id: c.id }, ws);
  await fresh.call("messages.send", { conversation_id: c.id, text: "Wait for later" }, ws);
  await expect.poll(async () => (await current(fresh, ws, c.id)).queued).toBe(1);
  await page.reload();
  await pick(page).click();
  await expect(editor(page)).toContainText("running or queued");
  await expect(editor(page).getByRole("combobox")).toHaveCount(0);
  expect((await current(fresh, ws, c.id)).choice?.model).toBe("small-test-1");
});

test("when the chat AI choice fails, the question stays unsent and retry creates one answer", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Safe retries");
  let rejected = false,
    sends = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "conversations.choose_ai" && !rejected) {
        rejected = true;
        socket.send(
          JSON.stringify({ id: frame.id, error: { code: "invalid_input", message: "Model unavailable" } }),
        );
        return;
      }
      if (frame.op === "messages.send") sends++;
      engine.send(message);
    });
  });
  await fresh.open(page, "/", ws);
  await choose(page);
  await apply(page).click();
  const box = page.getByRole("textbox", { name: /Ask Chausar/ });
  await box.fill("Keep my draft");
  await box.press("Enter");
  await expect.poll(() => rejected).toBe(true);
  await expect(box).toHaveValue("Keep my draft");
  await expect(pick(page)).toContainText(model);
  expect(sends).toBe(0);
  await box.press("Enter");
  await expect(page.getByRole("article", { name: "Chausar said" })).toContainText(model);
  expect(sends).toBe(1);
  expect(await fresh.call("conversations.list", {}, ws)).toHaveLength(1);
});

test("an unconfirmed choice sends no message and a retry leaves a now-used room intact", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Concurrent updates");
  let interrupted = "",
    sends = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    let target: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "conversations.choose_ai" && !interrupted) {
        interrupted = frame.input.id;
        target = frame.id;
      }
      if (frame.op === "messages.send") sends++;
      engine.send(message);
    });
    engine.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (target !== undefined && frame.id === target && frame.ok) {
        socket.send(
          JSON.stringify({ id: target, error: { code: "uncertain", message: "Acknowledgement lost" } }),
        );
        return;
      }
      socket.send(message);
    });
  });
  await fresh.open(page, "/chat/new", ws);
  await choose(page);
  await apply(page).click();
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("Private question remains here");
  await box.press("Enter");
  await expect(page.getByText(/Could not confirm the AI/).first()).toBeVisible();
  await expect(box).toHaveValue("Private question remains here");
  await expect(pick(page)).toContainText(model);
  expect(sends).toBe(0);
  await fresh.call("messages.send", { conversation_id: interrupted, text: "An independent message" }, ws);
  await box.press("Enter");
  await expect(page.getByRole("article", { name: "Chausar said" })).toContainText(model);
  expect(sends).toBe(1);
  expect(page.url()).not.toContain(interrupted);
  expect(await fresh.call("messages.list", { conversation_id: interrupted }, ws)).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        parts: expect.arrayContaining([expect.objectContaining({ text: "An independent message" })]),
      }),
    ]),
  );
});

test("a different model drops inherited thinking effort and a live reply locks the picker", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("AI preference");
  await fresh.call("providers.set_default", { id: "openai", model, effort: "high" }, ws);
  const c = await openChat(fresh, ws);
  await fresh.open(page, "/chat/" + c.id, ws);
  await expect(pick(page)).toContainText("A lot");
  await pick(page).click();
  await editor(page).getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await editor(page).getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: "small-test-1" }).click();
  await apply(page).click();
  await expect(pick(page)).toContainText("small-test-1");
  await expect(pick(page)).not.toContainText("A lot");
  await fresh.call("messages.send", { conversation_id: c.id, text: "Please send the long list." }, ws);
  await expect(page.getByRole("button", { name: "Stop", exact: true }).first()).toBeVisible();
  await pick(page).click();
  await expect(editor(page)).toContainText("running or queued");
  await expect(editor(page).getByRole("combobox")).toHaveCount(0);
});

test("the next AI can be scheduled, revised or cancelled without redirecting queued work", async ({
  fresh,
  page,
}, info) => {
  const ws = await fresh.workspace("Planning studio");
  const c = await openChat(fresh, ws);
  // The cancellation acknowledgement can arrive before the conversation refresh.
  // Hold that refresh until the picker has reopened on the acknowledged choice.
  let hold = false;
  const resume: Array<() => void> = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (hold && frame.op === "conversations.get" && frame.input.id === c.id) {
        resume.push(() => engine.send(message));
        return;
      }
      engine.send(message);
    });
  });
  await fresh.call("conversations.pause", { id: c.id }, ws);
  const queued = (await fresh.call(
    "messages.send",
    { conversation_id: c.id, text: "Check these figures with the current model." },
    ws,
  )) as { message_id: string };
  await fresh.open(page, "/chat/" + c.id, ws);
  const dialog = editor(page);
  const later = dialog.getByRole("button", { name: "Schedule change", exact: true });
  const select = async () => {
    await pick(page).click();
    await dialog.getByRole("button", { name: "Choose next AI" }).click();
    await chooseInDialog(page);
    await later.click();
    await expect(dialog).not.toBeVisible();
    await expect.poll(async () => (await current(fresh, ws, c.id)).next_ai?.choice).toEqual(expected);
  };
  await select();
  await page.reload();
  await expect(pick(page)).toHaveAccessibleName(/After the queue clears.*gpt-5-fixture/);
  await pick(page).click();
  await expect(dialog).toContainText("including messages you add");
  await page.screenshot({ path: info.outputPath("next-model.png") });
  expect((await current(fresh, ws, c.id)).choice ?? null).toBeNull();
  await dialog.getByRole("button", { name: "Change next AI" }).click();
  await fresh.call(
    "conversations.schedule_ai",
    {
      id: c.id,
      previous_next: { choice: expected },
      next: { choice: { provider_id: "openai", model: "small-test-1" } },
    },
    ws,
  );
  await expect(dialog).toContainText("changed in another window");
  await expect(later).toBeDisabled();
  await page.keyboard.press("Escape");
  await pick(page).click();
  hold = true;
  await dialog.getByRole("button", { name: "Cancel scheduled change" }).click();
  await expect(dialog).not.toBeVisible();
  await expect.poll(async () => (await current(fresh, ws, c.id)).next_ai ?? null).toBeNull();
  await expect(pick(page)).not.toHaveAccessibleName(/After the queue clears/);
  await pick(page).click();
  await expect(dialog.getByRole("button", { name: "Choose next AI" })).toBeEnabled();
  await expect.poll(() => resume.length).toBeGreaterThan(0);
  hold = false;
  for (const send of resume) send();
  await expect(dialog.getByRole("button", { name: "Choose next AI" })).toBeEnabled();
  await page.keyboard.press("Escape");
  await select();
  await fresh.call("messages.queue_cancel", { id: queued.message_id }, ws);
  await expect.poll(async () => (await current(fresh, ws, c.id)).choice).toEqual(expected);
  await expect(pick(page)).toContainText(model);
  await expect(pick(page)).not.toHaveAccessibleName(/After the queue clears/);
});
