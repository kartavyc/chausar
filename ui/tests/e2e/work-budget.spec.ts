import type { Conversation, Run } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("stop a tool loop, inspect the total and extend this run without repeating the reads", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Stockroom");
  const chat = (await app.call("conversations.create", { title: "Check labels" }, ws)) as Conversation;
  const agent = chat.agent_ids[0]!;
  await app.call("agents.update", { id: agent, budget: { tool_calls: 2, tokens: 5000 } }, ws);
  const prompt = "Check the sample label files.";
  const read = () => ({ tool: { name: "files.list", input: {} } });
  app.ai.asked = [];
  app.ai.turns.push({
    when: prompt,
    steps: [read, read, read, () => ({ text: "This request must not be sent." })],
  });
  const { run_id: id } = (await app.call(
    "messages.send",
    { conversation_id: chat.id, text: prompt },
    ws,
  )) as { run_id: string };
  const run = () => app.call("runs.get", { id }, ws) as Promise<Run>;
  await expect.poll(async () => (await run()).state).toBe("over_budget");
  expect((await run()).used.tool_calls).toBe(2);
  expect(await app.call("runs.calls", { id }, ws)).toHaveLength(2);
  expect(app.ai.asked).toHaveLength(3);
  await app.open(page, `/chat/${chat.id}?panel=run:${id}`, ws);
  const field = page.getByLabel("Tool calls", { exact: true });
  const button = page.getByRole("button", { name: "Carry on", exact: true });
  await field.fill("2");
  await expect(button).toBeDisabled();
  await field.fill("3");
  const note = "Return only the number of completed reads.";
  await page.getByLabel("Anything it should know before it goes on").fill(note);
  app.ai.turns.push({ when: note, steps: [() => ({ text: "Two reads." })] });
  await button.click();
  await expect.poll(async () => (await run()).state).toBe("done");
  expect(await run()).toMatchObject({
    used: { tool_calls: 2 },
    budget: { tool_calls: 3, tokens: 5000 },
    result: "Two reads.",
  });
  expect(app.ai.asked).toHaveLength(4);
});
