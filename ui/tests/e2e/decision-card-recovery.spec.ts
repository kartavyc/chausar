import type {
  Agent,
  Answer,
  Approval,
  Conversation,
  Message,
  MessageAnswer,
  Policy,
} from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function desk(app: Stage) {
  const ws = await app.workspace("Sample tea shop");
  const call = (name: string, input: object = {}) => app.call(name, input, ws);
  const agent = (await call("agents.lead")) as Agent;
  await call("agents.update", { id: agent.id, autonomy: "suggest" });
  const chat = (await call("conversations.create", {
    title: "Tea stock",
    agent_ids: [agent.id],
  })) as Conversation;
  const thread = { conversation_id: chat.id };
  const when = "Prepare the sample stock sheet";
  const ask = async (name: string, input: Record<string, unknown>) => {
    app.ai.turns = [
      {
        when,
        steps: [() => ({ tool: { name, input } }), () => ({ text: "Waiting for a decision." })],
      },
    ];
    await call("messages.send", { ...thread, text: when });
  };
  const question = async () =>
    ((await call("messages.list", thread)) as Message[])
      .flatMap((m) => m.parts)
      .find((p) => p.type === "question");
  const pending = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
  return { ws, call, agent, path: "/chat/" + chat.id, ask, question, pending };
}

for (const delivered of [false, true]) {
  test(`a lost question ${delivered ? "reply" : "request"} never resends the answer`, async ({
    app,
    page,
  }) => {
    const { ws, path, ask, question } = await desk(app);
    const text = "What should go in the box?";
    await ask("messages.ask", {
      question: text,
      multiple: true,
      options: ["Tea", "Milk", "Sugar"],
      person_only: true,
    });
    await expect.poll(question).toMatchObject({ text });
    const id = (await question())!.id;
    const sent: MessageAnswer[] = [];
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      let lose: number | undefined;
      socket.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.op === "messages.answer") {
          sent.push(frame.input);
          if (sent.length === 1) {
            if (!delivered) return void socket.close();
            lose = frame.id;
          }
        }
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (lose !== undefined) {
          if (frame.id === lose) void socket.close();
          return;
        }
        socket.send(raw);
      });
    });
    await app.open(page, path, ws);
    const card = page.getByRole("region", { name: text });
    const submit = card.getByRole("button", { name: "Answer", exact: true });
    const own = card.getByRole("textbox");
    const tea = card.getByRole("checkbox", { name: "Tea" });
    const sugar = card.getByRole("checkbox", { name: "Sugar" });
    await own.fill("  ");
    await expect(submit).toBeDisabled();
    await tea.check();
    await sugar.check();
    await own.fill("  two small bags  ");
    await page
      .getByRole("navigation", { name: "Main", exact: true })
      .getByRole("link", { name: "Work", exact: true })
      .click();
    await expect(card).toHaveCount(0);
    await page.goBack();
    await expect(tea).toBeChecked();
    await expect(sugar).toBeChecked();
    await expect(own).toHaveValue("  two small bags  ");
    await submit.evaluate((button: HTMLButtonElement) => {
      button.click();
      button.click();
    });
    const request = { id, answer: "Tea, Sugar, two small bags" };
    await expect.poll(() => sent).toEqual([request]);
    if (!delivered) {
      await expect(card.getByRole("status")).toContainText("This question is still open");
      await expect(own).toHaveValue("  two small bags  ");
      await expect(tea).toBeChecked();
      await expect(sugar).toBeChecked();
      await expect(submit).toBeEnabled();
      expect((await question())?.answer ?? null).toBeNull();
      expect(sent).toEqual([request]);
      await own.press("Enter");
    }
    await expect(card).toContainText(request.answer);
    await expect(submit).toHaveCount(0);
    expect(await question()).toMatchObject(request);
    expect(sent).toEqual(delivered ? [request] : [request, request]);
  });
}

test("a conflicting free-text answer reads back the saved choice even when the chat update is missed", async ({
  app,
  page,
}) => {
  const { ws, call, path, ask, question } = await desk(app);
  const text = "Where should we put the tea?";
  await ask("messages.ask", { question: text, options: ["Shelf", "Drawer"], person_only: true });
  await expect.poll(question).toMatchObject({ text });
  const id = (await question())!.id;
  const attempts: MessageAnswer[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage(async (raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "messages.answer") {
        attempts.push(frame.input);
        await call("messages.answer", { id, answer: "Shelf" });
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (attempts.length && (frame.signal || frame.event)) return;
      socket.send(raw);
    });
  });
  await app.open(page, path, ws);
  const card = page.getByRole("region", { name: text });
  const input = card.getByRole("textbox");
  await input.fill("Behind the till");
  await input.press("Enter");
  await expect(input).toHaveCount(0);
  await expect(card.getByText("Shelf", { exact: true })).toBeVisible();
  await expect(card.getByRole("button")).toHaveCount(0);
  expect(await question()).toMatchObject({ id, answer: "Shelf" });
  expect(attempts).toEqual([{ id, answer: "Behind the till" }]);
});

for (const conflict of [false, true]) {
  test(`a permanent file grant needs review and ${conflict ? "cannot override another decision" : "is saved once"}`, async ({
    app,
    page,
  }) => {
    const { ws, call, agent, path, ask, pending } = await desk(app);
    const file = { path: "stock.txt", text: "12 tins" };
    await ask("files.write", file);
    await expect.poll(pending).toMatchObject([{ tool: "files.write", input: file }]);
    const [request] = await pending();
    const decisions: Answer[] = [];
    const release = Promise.withResolvers<void>();
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage(async (raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.op === "approvals.answer") {
          decisions.push(frame.input);
          await release.promise;
        }
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (conflict && decisions.length && (frame.event || frame.signal)) return;
        socket.send(raw);
      });
    });
    await app.open(page, path, ws);
    const card = page.getByRole("article", { name: /stock\.txt/ });
    await expect(card).toContainText("this file change once");
    const review = async () => {
      await card.getByRole("button", { name: "More", exact: true }).click();
      await page.getByRole("menuitem", { name: /^Always/ }).click();
      await expect(card).toContainText("any file in this workspace across chats, including linked folders");
      await expect(card).toContainText("no end date");
      expect(await call("permissions.list")).toEqual([]);
      expect(decisions).toEqual([]);
    };
    await review();
    await card.getByRole("button", { name: "Back", exact: true }).click();
    await review();
    const save = card.getByRole("button", { name: "Approve and save rule" });
    await save.evaluate((button: HTMLButtonElement) => {
      button.click();
      button.click();
    });
    await expect
      .poll(() => decisions)
      .toEqual([{ id: request!.id, approve: true, remember: "tool", seen: request!.facts.bound }]);
    if (conflict) await call("approvals.answer", { id: request!.id, approve: false });
    release.resolve();
    await expect(save).toHaveCount(0);
    if (conflict) {
      await expect(card).toContainText("You said no");
      expect(await call("permissions.list")).toEqual([]);
      await expect(call("files.read", { path: file.path })).rejects.toThrow();
    } else {
      await expect.poll(() => call("approvals.get", { id: request!.id })).toMatchObject({ state: "done" });
      const rules = (await call("permissions.list")) as Policy[];
      expect(rules).toHaveLength(1);
      expect(rules[0]!.scope).toMatchObject({ tools: ["files.write"], agent_ids: [agent.id] });
      expect(rules[0]!.limits.expires_at ?? null).toBeNull();
      expect(await call("files.read", { path: file.path })).toMatchObject({ text: file.text });
    }
    expect(decisions).toHaveLength(1);
  });
}
