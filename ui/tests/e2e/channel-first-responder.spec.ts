import type { Agent, Conversation, Message, Run } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a team routes requests and replies to the right agent as its roster changes", async ({ app, page }) => {
  const ws = await app.workspace("Fictional paper workshop");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const reviewer = (await app.call(
    "agents.create",
    { name: "Asha", role: "Review paper layouts" },
    ws,
  )) as Agent;
  const channel = (await app.call(
    "conversations.create",
    { title: "Paper planning", kind: "group", agent_ids: [lead.id, reviewer.id] },
    ws,
  )) as Conversation;
  const room = { conversation_id: channel.id };
  const chat = () => app.call("conversations.get", { id: channel.id }, ws) as Promise<Conversation>;
  const history = () => app.call("messages.list", room, ws) as Promise<Message[]>;
  const runs = () => app.call("runs.list", room, ws) as Promise<Run[]>;
  const requests = [
    ["Plan the paper workshop", "First plan ready."],
    ["@Asha review the paper layout", "Review ready."],
    ["Plan the next workshop", "Next plan ready."],
    ["Please expand that first plan", "Expanded plan ready."],
    ["Plan the final workshop", "Final plan ready."],
  ] as const;
  for (const [when, text] of requests) app.ai.turns.push({ when, steps: [() => ({ text })] });

  await app.open(page, "/chat/" + channel.id, ws);
  const box = page.locator("[data-chat-main] textarea[data-message]");
  const send = async (index: number, recipient: Agent) => {
    const [request, answer] = requests[index]!;
    const before = await runs();
    await box.fill(request);
    await box.press("Enter");
    const article = page.getByRole("article", { name: `${recipient.name} said` }).filter({ hasText: answer });
    await expect(article).toBeVisible();
    await expect.poll(async () => (await runs()).length).toBe(before.length + 1);
    const added = (await runs()).filter((run) => !before.some((old) => old.id === run.id));
    expect(added).toMatchObject([{ agent_id: recipient.id }]);
    await expect.poll(async () => (await runs()).find((run) => run.id === added[0]!.id)?.state).toBe("done");
    const messages = await history();
    const reply = messages.find(
      (message) => message.run_id === added[0]!.id && message.sender.kind === "agent",
    );
    expect(reply).toMatchObject({ sender: { kind: "agent", agent_id: recipient.id }, state: "complete" });
    return { article, reply: reply! };
  };

  const first = await send(0, lead);
  await send(1, reviewer);

  await page.getByRole("button", { name: "Team and tasks", exact: true }).click();
  const team = page.getByRole("dialog", { name: "Team and tasks", exact: true });
  await team.getByRole("button", { name: `Let ${reviewer.name} answer first`, exact: true }).click();
  await team.getByRole("button", { name: "Save team", exact: true }).click();
  await expect(team).toHaveCount(0);
  expect((await chat()).agent_ids).toEqual([reviewer.id, lead.id]);
  await page.reload();
  await page.getByRole("button", { name: "Team and tasks", exact: true }).click();
  await expect(team.getByRole("listitem").filter({ hasText: "Answers first" })).toContainText(reviewer.name);
  await page.keyboard.press("Escape");
  await send(2, reviewer);

  await first.article.hover();
  await first.article.getByRole("button", { name: "Reply to this" }).click();
  await expect(page.getByText("Replying to")).toBeVisible();
  await send(3, lead);
  const messages = await history();
  const quoted = messages.find(
    (message) => message.sender.kind === "owner" && message.reply_to === first.reply.id,
  );
  expect(quoted).toBeTruthy();

  await page.getByRole("button", { name: "Team and tasks", exact: true }).click();
  await team.getByRole("checkbox", { name: lead.name, exact: true }).uncheck();
  await team.getByRole("button", { name: "Save team", exact: true }).click();
  const removal = page.getByRole("dialog", { name: "Remove agents from this chat?", exact: true });
  await expect(removal.getByRole("listitem")).toHaveText(lead.name);
  await removal.getByRole("button", { name: "Remove and save", exact: true }).click();
  await expect(team).toHaveCount(0);
  expect((await chat()).agent_ids).toEqual([reviewer.id]);
  await page.reload();
  expect((await chat()).agent_ids).toEqual([reviewer.id]);
  await send(4, reviewer);
});
