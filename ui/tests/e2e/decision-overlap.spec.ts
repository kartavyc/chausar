import type { Agent, Approval, Conversation, Message, MessageAnswer, Part } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("matching questions in a main and side chat stay separate through a file decision and restart", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 1360, height: 880 });
  const ws = await app.workspace("Sample dispatch");
  const call = (op: string, input: object = {}) => app.call(op, input, ws);
  const agent = (await call("agents.lead")) as Agent;
  await call("agents.update", { id: agent.id, autonomy: "suggest" });
  const main = (await call("conversations.create", {
    title: "Dispatch desk",
    agent_ids: [agent.id],
  })) as Conversation;
  const side = (await call("conversations.create", {
    kind: "side",
    title: "Labels",
    parent_id: main.id,
    agent_ids: [agent.id],
  })) as Conversation;
  const question = "Which samples go in the parcel?";
  const ask = () => ({
    tool: {
      name: "messages.ask",
      input: { question, options: ["Tea", "Milk"], multiple: true, person_only: true },
    },
  });
  const file = { path: "orders/sample-label.txt", text: "One trial parcel" };
  const first = "Choose the samples for dispatch";
  const second = "Prepare a label for the sample parcel";
  app.ai.turns = [
    { when: first, steps: [ask, () => ({ text: "Waiting for the dispatch choice." })] },
    {
      when: second,
      steps: [
        ask,
        () => ({ tool: { name: "files.write", input: file } }),
        () => ({ text: "Waiting for the label choice." }),
      ],
    },
  ];
  const part = async (conversation_id: string) =>
    ((await call("messages.list", { conversation_id })) as Message[])
      .flatMap((m) => m.parts)
      .find((p): p is Extract<Part, { type: "question" }> => p.type === "question" && p.text === question);
  await call("messages.send", { conversation_id: main.id, text: first });
  await expect.poll(() => part(main.id)).toBeDefined();
  await call("messages.send", { conversation_id: side.id, text: second });
  const waiting = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
  await expect.poll(waiting).toMatchObject([{ tool: "files.write", input: file }]);
  const [approval] = await waiting();
  const mainId = (await part(main.id))!.id;
  const sideId = (await part(side.id))!.id;
  expect(mainId).not.toEqual(sideId);

  const sent: MessageAnswer[] = [];
  let hideUpdates = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "messages.answer") sent.push(frame.input);
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (!hideUpdates || (!frame.event && !frame.signal)) socket.send(raw);
    });
  });
  await app.open(page, "/chat/" + main.id, ws);
  const pane = (chat: Conversation) => page.locator(`[data-decision-chat="${chat.id}"]`);
  const form = (chat: Conversation) => pane(chat).getByRole("region", { name: question, exact: true });
  const mainDraft = form(main).getByRole("textbox");
  await expect(form(main)).toContainText("Main chat · Dispatch desk");
  await form(main).getByRole("checkbox", { name: "Tea" }).check();
  await mainDraft.fill("Two cartons");
  await pane(main)
    .getByRole("button", { name: /^Labels/ })
    .press("Enter");
  await expect(form(side)).toContainText("Side chat · Labels");
  await expect(form(side).getByRole("textbox")).toHaveValue("");
  await form(side).getByRole("checkbox", { name: "Milk" }).check();
  await form(side).getByRole("textbox").fill("One carton");
  const requests = pane(side).getByRole("navigation", { name: "Open requests" });
  const review = requests.getByRole("button", { name: /Review approval.*sample-label/ });
  await expect(pane(main).getByRole("button", { name: /Review approval/ })).toHaveCount(0);
  await review.press("Enter");
  const card = pane(side).getByRole("article", { name: /sample-label/ });
  await expect(card).toBeFocused();
  await expect(card).toContainText("Side chat · Labels");
  await expect(card).toContainText(file.path);
  expect(await waiting()).toHaveLength(1);
  await call("approvals.answer", { id: approval!.id, approve: false });
  await expect(card).toContainText("You said no");
  await expect(review).toHaveCount(0);
  await expect(mainDraft).toHaveValue("Two cartons");
  await expect(form(side).getByRole("textbox")).toHaveValue("One carton");
  await expect(form(side).getByRole("checkbox", { name: "Milk" })).toBeChecked();

  // The other client answers while this window misses the change. Even an
  // explicit Enter on the obsolete form must send no second answer.
  hideUpdates = true;
  await call("messages.answer", { id: sideId, answer: "No samples" });
  await form(side).getByRole("textbox").press("Enter");
  await expect(form(side)).toContainText("No samples");
  await expect(form(side).getByRole("textbox")).toHaveCount(0);
  expect(sent).toEqual([]);
  hideUpdates = false;
  await page.getByRole("button", { name: "Close panel", exact: true }).click();
  await page.setViewportSize({ width: 360, height: 760 });
  await expect(mainDraft).toHaveValue("Two cartons");
  await expect(form(main).getByRole("checkbox", { name: "Tea" })).toBeChecked();
  await pane(main).getByRole("button", { name: question, exact: true }).press("Enter");
  await expect(form(main)).toBeFocused();
  expect(await form(main).evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await mainDraft.press("Enter");
  await expect.poll(() => part(main.id)).toMatchObject({ answer: "Tea, Two cartons" });
  expect(sent).toEqual([{ id: mainId, answer: "Tea, Two cartons" }]);

  await app.kill();
  await app.restart();
  await page.reload();
  await expect(form(main)).toContainText("Tea, Two cartons");
  await expect(form(main).getByRole("button")).toHaveCount(0);
  await page.goto(app.url + "/chat/" + side.id);
  await expect(form(side)).toContainText("No samples");
  await expect(card).toContainText("You said no");
  await expect(requests).toHaveCount(0);
  expect(await waiting()).toEqual([]);
  expect(await call("permissions.list")).toEqual([]);
  await expect(call("files.read", { path: file.path })).rejects.toThrow();
  expect(sent).toHaveLength(1);
});
