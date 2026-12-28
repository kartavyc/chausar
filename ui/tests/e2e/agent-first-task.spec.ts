import type { Agent, Conversation, Message, MessageSend, Pairing, Run } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";

async function welcome(app: Stage, ws: string, agent: string) {
  const chats = (await app.call("conversations.list", { agent_id: agent }, ws)) as Conversation[];
  expect(chats).toHaveLength(1);
  const [chat] = chats;
  const messages = () => app.call("messages.list", { conversation_id: chat!.id }, ws) as Promise<Message[]>;
  const initial = await messages();
  expect(initial).toHaveLength(1);
  const [turn] = initial;
  expect(turn!.sender).toEqual({ kind: "agent", agent_id: agent });
  expect(turn!.parts).toHaveLength(1);
  const [question] = turn!.parts;
  if (question?.type !== "question") throw new Error("Missing the first-task question");
  expect(question.options).toHaveLength(3);
  const current = async () => (await messages()).find((m) => m.id === turn!.id)?.parts[0];
  return { chat: chat!, turn: turn!, question, messages, current };
}

test("the new agent asks first and only a successful card reply settles its question", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Paper inventory");
  const requests: MessageSend[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "messages.send" && frame.input.request_id?.startsWith("first_task:")) {
        requests.push(frame.input);
        if (requests.length === 1) {
          socket.send(
            JSON.stringify({ id: frame.id, error: { code: "unavailable", message: "Test send failed" } }),
          );
          return;
        }
      }
      server.send(raw);
    });
    server.onMessage((raw) => socket.send(raw));
  });
  await app.open(page, "/agents", ws);
  await page.getByRole("button", { name: "New agent", exact: true }).click();
  await page.getByRole("dialog").getByText("Researcher", { exact: true }).click();
  await page.getByRole("button", { name: "Add Researcher", exact: true }).click();
  await expect(page).toHaveURL(/\/agents\/agt_/);
  const agent = new URL(page.url()).pathname.split("/").pop()!;
  const { chat, turn, question, messages, current } = await welcome(app, ws, agent);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  await page.getByRole("link", { name: "First task", exact: true }).click();
  const card = page.getByRole("region", { name: "First task", exact: true });
  await expect(page.getByRole("article", { name: "Researcher said" }).getByText(question.text)).toBeVisible();
  await expect(card.getByRole("button")).toHaveCount(4);

  const custom = card.getByRole("textbox", { name: "Your answer" });
  await custom.fill("Count the paper stacks first.");
  await card.getByRole("button", { name: "Send", exact: true }).click();
  await expect(card.getByRole("alert")).toContainText("Test send failed");
  await expect(custom).toHaveValue("Count the paper stacks first.");
  expect(await current()).toEqual(question);

  const picked = question.options![1]!;
  await app.call("messages.send", { conversation_id: chat.id, text: picked, reply_to: turn.id }, ws);
  await expect
    .poll(async () => (await app.call("runs.list", { conversation_id: chat.id }, ws)) as Run[])
    .toMatchObject([{ state: "done" }]);
  expect(await current()).toEqual(question);

  await card.getByRole("button", { name: picked, exact: true }).evaluate((button: HTMLButtonElement) => {
    button.click();
    button.click();
  });
  await expect(card.getByText(picked, { exact: true })).toBeVisible();
  await expect(card.getByRole("textbox")).toHaveCount(0);
  await expect.poll(current).toMatchObject({ answer: picked, answered_by: { kind: "owner" } });
  expect(requests).toHaveLength(2);
  await expect(app.call("messages.send", requests[1]!, ws)).rejects.toThrow();
  expect((await messages()).filter((m) => m.sender.kind === "owner")).toHaveLength(2);
  await page.reload();
  await expect(card.getByText(picked, { exact: true })).toBeVisible();
});

test("the Hindi welcome keeps the exact free-text answer after an engine restart", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Local counts");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const agent = (await fresh.call("agents.create", { name: "मीरा", origin: "first-task:hi" }, ws)) as Agent;
  const { chat, current } = await welcome(fresh, ws, agent.id);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 844 });
  const path = `/chat/${chat.id}`;
  await fresh.open(page, path, ws);
  const card = page.getByRole("region", { name: "पहला काम", exact: true });
  await expect(card.getByText("आप मुझसे सबसे पहले कौन-सा काम करवाना चाहेंगे?")).toBeVisible();
  await expect(card.getByRole("button", { name: /मौजूदा काम देखें/ })).toBeVisible();
  const words = "पहले नीले कागज़ के बंडल गिनें।";
  await card.getByRole("textbox", { name: "आपका जवाब" }).fill(words);
  await card.getByRole("button", { name: "भेजें", exact: true }).click();
  await expect.poll(current).toMatchObject({ answer: words });
  await fresh.kill();
  await fresh.restart();
  await page.goto(fresh.url + path);
  await expect(card.getByText(words, { exact: true })).toBeVisible();
  await expect(card.getByRole("textbox")).toHaveCount(0);
});

test("an in-flight first task is rejected after the member loses access", async ({ app, page }) => {
  const ws = await app.workspace("Local bindery");
  const agent = (await app.call("agents.create", { name: "Mira", origin: "first-task:en" }, ws)) as Agent;
  const { chat, question, messages, current } = await welcome(app, ws, agent.id);
  const { code } = (await app.call("devices.pair_start", {
    name: "Sample member",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const pair = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok: member } = (await pair.json()) as { ok: { token: string; device_id: string } };
  const grants = (level: "chat" | "view") =>
    app.call(
      "devices.set_agents",
      { id: member.device_id, workspace_id: ws, agents: { [agent.id]: level } },
      ws,
    );
  await grants("chat");
  let pending: MessageSend | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "messages.send") pending = frame.input;
      else server.send(raw);
    });
    server.onMessage((raw) => socket.send(raw));
  });
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(`${app.url}/#token=${member.token}`);
  await page.goto(`${app.url}/chat/${chat.id}`);
  const card = page.getByRole("region", { name: "First task", exact: true });
  await card.getByRole("button", { name: question.options![0]!, exact: true }).click();
  await expect.poll(() => pending?.request_id).toBe(question.id);
  await grants("view");
  // Changing grants closes the original socket. Submit the same request under the
  // same member credential on a new connection, as a retry would.
  await expect(caller(app.url, member.token)("messages.send", pending!, ws)).rejects.toThrow(
    "You need permission to chat with this agent.",
  );
  await expect(card.getByRole("button")).toHaveCount(0);
  expect(await current()).toEqual(question);
  expect(await messages()).toHaveLength(1);
});
