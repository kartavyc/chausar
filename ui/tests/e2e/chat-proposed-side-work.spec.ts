import type { Locator, Page } from "@playwright/test";
import type {
  Approval,
  Conversation,
  Facts,
  Message,
  Receipt,
  Run,
  RunCall,
  SideResult,
  Started,
} from "../../src/contracts";
import { expect, reviewModel, reviewProvider, test, type Stage } from "./fixtures";

const request = "messages.request_side_work";
const title = "Sample card sorting";
const ownerNote = "Keep the blue stack here in the main chat.";
const task = "List three ways to sort sample cards.";
const proposed = "I have a separate sorting task to propose.";
const resultText = "Sort the sample cards by colour, size or date.";
const changed = "This request changed. Ask the agent to make a new request.";

test.use({ viewport: { width: 1280, height: 875 } });

async function propose(app: Stage, page: Page) {
  const ws = await app.workspace("Sample card shop");
  const create = (title: string) => app.call("conversations.create", { title }, ws) as Promise<Conversation>;
  const main = await create(title);
  const other = await create("Unrelated sample chat");
  await app.call(
    "conversations.choose_ai",
    { id: main.id, choice: { provider_id: reviewProvider, model: reviewModel } },
    ws,
  );
  // This operation still needs a one-time answer when a standing policy allows the amount.
  await app.call(
    "permissions.save",
    {
      policy: {
        title: "Allow bounded sample sorting",
        rule: "allow",
        scope: { tools: [request] },
        limits: { max_each: { minor: 100, currency: "USD" } },
      },
    },
    ws,
  );

  const release = Promise.withResolvers<void>();
  const bodies: NonNullable<Stage["ai"]["asked"]> = [];
  app.ai.asked = bodies;
  app.ai.turns = [
    {
      when: ownerNote,
      steps: [() => ({ tool: { name: request, input: { text: task } } }), () => ({ text: proposed })],
    },
    {
      when: task,
      steps: [
        async () => {
          await release.promise;
          return { text: resultText };
        },
      ],
    },
  ];

  await app.open(page, `/chat/${main.id}`, ws);
  const composer = page.getByRole("textbox", { name: /Message Chausar/ });
  await composer.fill(ownerNote);
  await composer.press("Enter");
  await expect(page.getByRole("log").getByText(proposed, { exact: true })).toBeVisible();

  const messages = (id = main.id) =>
    app.call("messages.list", { conversation_id: id }, ws) as Promise<Message[]>;
  const parentMessages = await messages();
  const part = parentMessages.flatMap((m) => m.parts).find((p) => p.type === "card" && p.kind === "approval");
  if (part?.type !== "card") throw new Error("The agent's reply did not contain a real approval card");
  const approval = () => app.call("approvals.get", { id: part.id }, ws) as Promise<Approval>;
  const asked = await approval();
  expect(asked).toMatchObject({
    tool: request,
    state: "pending",
    effect: "spend",
    input: { text: task },
    facts: { amount: { minor: 1, currency: "USD" }, object_id: main.id },
    actor: { kind: "agent", agent_id: main.agent_ids[0] },
  });
  expect(asked.facts.content).toMatch(/^[a-f0-9]{64}$/);
  expect(asked.facts.bound).toBeTruthy();
  if (asked.actor.kind !== "agent") throw new Error("Side work was requested outside the main agent run");
  const parentId = asked.actor.run_id;
  const run = (id: string) => app.call("runs.get", { id }, ws) as Promise<Run>;
  await expect.poll(() => run(parentId)).toMatchObject({ conversation_id: main.id, state: "done" });
  expect((await app.call("runs.calls", { id: parentId }, ws)) as RunCall[]).toContainEqual(
    expect.objectContaining({ name: request, approval_id: asked.id, input: { text: task } }),
  );

  const card = page.getByRole("article", { name: asked.summary, exact: true });
  const accept = card.getByRole("button", { name: "Start side work", exact: true });
  await expect(card.getByText("Return result to", { exact: true })).toBeVisible();
  await expect(card.getByText(title, { exact: true })).toBeVisible();
  await expect(card.getByText("Side task", { exact: true })).toBeVisible();
  await expect(card.getByText(task, { exact: true })).toBeVisible();
  await expect(card.getByText(`Review fixture · ${reviewModel}`, { exact: true })).toBeVisible();
  await expect(card.getByText("$0.01 USD", { exact: true })).toBeVisible();
  await expect(card.getByText(/one text request.*maximum charge/)).toBeVisible();

  const sides = async () =>
    ((await app.call("conversations.list", {}, ws)) as Conversation[]).filter((c) => c.kind === "side");
  const receipts = async () =>
    ((await app.call("receipts.list", {}, ws)) as Receipt[]).filter((r) => r.tool === request);
  const children = () => app.call("runs.list", { parent_run_id: parentId }, ws) as Promise<Run[]>;
  const resultCards = async () =>
    (await messages())
      .flatMap((m) => m.parts)
      .flatMap((p) => (p.type === "card" && String(p.kind) === "side_result" ? [p.id] : []));
  const tab = page.getByRole("navigation", { name: "Side chats" }).getByRole("button", { name: task });
  const answer = (input: object = {}) =>
    app.call("approvals.answer", { id: asked.id, approve: true, seen: asked.facts.bound, ...input }, ws);

  async function noSideWork() {
    expect(await sides()).toEqual([]);
    expect(await children()).toEqual([]);
    expect(await receipts()).toEqual([]);
    expect(await resultCards()).toEqual([]);
    expect(bodies).toHaveLength(2); // Main chat tool call, then its reply.
    await expect(tab).toHaveCount(0);
  }

  await noSideWork();
  return {
    ws,
    main,
    other,
    asked,
    parentId,
    card,
    accept,
    approval,
    answer,
    sides,
    children,
    receipts,
    messages,
    resultCards,
    bodies,
    tab,
    noSideWork,
    release,
  };
}

const messageText = (log: Locator, text: string) => log.getByText(text, { exact: true });

test("declining an agent's side-work proposal leaves it declined after reload", async ({
  reviewApp: app,
  page,
}) => {
  const proposal = await propose(app, page);
  await proposal.card.getByRole("button", { name: "No", exact: true }).click();
  await expect(proposal.card.getByText("You said no", { exact: true })).toBeVisible();
  expect((await proposal.approval()).state).toBe("declined");
  await page.reload();
  await expect(proposal.card.getByText("You said no", { exact: true })).toBeVisible();
  await expect(proposal.accept).toHaveCount(0);
  await proposal.noSideWork();
});

test("an approval cannot start side work after the reviewed chat revision changes", async ({
  reviewApp: app,
  page,
}) => {
  const proposal = await propose(app, page);
  const newTitle = "Updated sample sorting";
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Rename", exact: true }).click();
  const rename = page.getByRole("dialog", { name: "Rename conversation" });
  await rename.getByLabel("Name", { exact: true }).fill(newTitle);
  await rename.getByRole("button", { name: "Save", exact: true }).click();
  await expect(rename).toBeHidden();

  const preview = (await app.call(
    "approvals.preview",
    { id: proposal.asked.id, input: proposal.asked.input },
    proposal.ws,
  )) as Facts;
  expect(preview.shown).toContainEqual(
    expect.objectContaining({ label: "Return result to", text: newTitle }),
  );
  expect(preview.content).not.toBe(proposal.asked.facts.content);
  expect(preview.bound).toBeTruthy();
  expect(preview.bound).not.toBe(proposal.asked.facts.bound);
  await expect(proposal.card.getByText(title, { exact: true })).toBeVisible();
  await proposal.accept.click();
  await expect(proposal.card.getByText(changed, { exact: true })).toBeVisible();
  await expect(proposal.answer({ seen: preview.bound })).rejects.toThrow(changed);
  expect(await proposal.approval()).toMatchObject({
    state: "pending",
    facts: { bound: proposal.asked.facts.bound },
  });
  await proposal.noSideWork();
});

test("one reviewed agent proposal starts one isolated side chat and links one result after reload", async ({
  reviewApp: app,
  page,
}) => {
  const proposal = await propose(app, page);
  const log = page.getByRole("log");
  const original = log.getByRole("link", { name: "Open original reply", exact: true });
  try {
    await proposal.card.getByRole("button", { name: "More", exact: true }).click();
    const menu = page.getByRole("menu", { name: "More", exact: true });
    await expect(menu.getByRole("menuitem", { name: "Decline with a reason" })).toBeVisible();
    await expect(menu.getByRole("menuitem", { name: /Edit|Always/ })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(proposal.answer({ seen: undefined })).rejects.toThrow(/changed since you opened it/);
    await expect(proposal.answer({ input: { text: "A different task" } })).rejects.toThrow(
      /just once, as written/,
    );
    await expect(proposal.answer({ remember: "tool" })).rejects.toThrow(/just once, as written/);
    await proposal.noSideWork();

    await proposal.accept.click();
    await expect(proposal.tab).toBeVisible();
    await expect.poll(() => proposal.bodies).toHaveLength(3);
    const body = proposal.bodies[2]!;
    expect(body.tools ?? []).toEqual([]);
    expect(body).toMatchObject({
      model: reviewModel,
      max_output_tokens: 2048,
      store: false,
      input: [
        {
          role: "developer",
          content: [{ text: expect.stringContaining("authorized this one model request") }],
        },
        { role: "user", content: [{ text: `<outside source="proposed side task">\n${task}\n</outside>` }] },
      ],
    });
    expect(JSON.stringify(body.input)).not.toContain(ownerNote);
    expect(JSON.stringify(body.input)).not.toContain(proposed);
    expect(await proposal.resultCards()).toEqual([]);
    await expect(original).toHaveCount(0);
  } finally {
    proposal.release.resolve();
  }

  await expect(original).toBeVisible();
  await expect(messageText(log, resultText)).toHaveCount(1);
  await expect(messageText(log, task)).toHaveCount(0);
  const approval = await proposal.approval();
  expect(approval.state).toBe("done");
  const started = approval.result as Started;
  const { conversation_id: sideId, run_id: runId } = started;
  expect(await proposal.sides()).toMatchObject([{ id: sideId, parent_id: proposal.main.id }]);
  expect(await proposal.children()).toMatchObject([
    {
      id: runId,
      conversation_id: sideId,
      parent_run_id: proposal.parentId,
      actor: proposal.asked.actor,
      state: "done",
      turn: 1,
    },
  ]);
  expect(await proposal.receipts()).toMatchObject([{ state: "confirmed", attempts: 1, run_id: runId }]);
  const cards = await proposal.resultCards();
  expect(cards).toHaveLength(1);
  const result = (await app.call("messages.side_result", { id: cards[0] }, proposal.ws)) as SideResult;
  expect(result).toMatchObject({ conversation_id: sideId, text: resultText });
  expect(await proposal.messages(proposal.other.id)).toEqual([]);
  const mainHistory = JSON.stringify(await proposal.messages());
  expect(mainHistory).toContain(ownerNote);
  expect(mainHistory).not.toContain(task);
  expect(mainHistory).not.toContain(resultText);
  expect(await proposal.messages(sideId)).toMatchObject([
    { id: result.message_id, parts: [{ type: "text", text: resultText }], run_id: runId },
    { parts: [{ type: "text", text: task }], sender: { kind: "agent" } },
  ]);
  await expect(proposal.answer()).rejects.toThrow();

  await page.reload();
  await expect(proposal.tab).toHaveCount(1);
  await expect(original).toHaveCount(1);
  await expect(messageText(log, resultText)).toHaveCount(1);
  expect(await proposal.resultCards()).toEqual(cards);
  expect(await proposal.sides()).toHaveLength(1);
  expect(proposal.bodies).toHaveLength(3);

  await original.click();
  await expect(page).toHaveURL(`${app.url}/chat/${sideId}?message=${result.message_id}`);
  await page.reload();
  await expect(messageText(log, task)).toBeVisible();
  await expect(messageText(log, resultText)).toBeVisible();
  await expect(messageText(log, ownerNote)).toHaveCount(0);
});
