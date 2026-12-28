import { expect, test } from "./fixtures";
import type { ChatJobs, Conversation, MessageSent, Run, TaskDelegate } from "../../src/contracts";

test("an agent leaves a live task in the chat after its reply and the next turn finish", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Autumn catalogue");
  const chat = (await app.call("conversations.create", { title: "Cover review" }, ws)) as Conversation;
  await app.call("agents.create", { name: "Nila" }, ws);
  const request = "Start a separate palette check";
  const task = { agent: "Nila", title: "Verify the cover colours", background: true } satisfies TaskDelegate;
  const result = "The cover uses fern green.";
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  app.ai.turns.push(
    {
      when: request,
      steps: [() => ({ tool: { name: "tasks.delegate", input: task } }), () => ({ text: "Nila started." })],
    },
    {
      when: task.title,
      steps: [
        async () => {
          await gate;
          return { text: result };
        },
      ],
    },
    { when: "Review the typeface", steps: [() => ({ text: "The typeface is legible." })] },
  );
  const send = (text: string) =>
    app.call("messages.send", { conversation_id: chat.id, text }, ws) as Promise<MessageSent>;
  const run = (id: string) => app.call("runs.get", { id }, ws) as Promise<Run>;
  const jobs = () => app.call("tasks.chat_jobs", { id: chat.id }, ws) as Promise<ChatJobs>;
  const chip = page
    .getByRole("region", { name: "Background tasks" })
    .getByRole("button", { name: /Verify the cover colours/ });
  try {
    const first = await send(request);
    await expect.poll(() => run(first.run_id!)).toMatchObject({ state: "done", waiting: [] });
    await expect.poll(jobs).toMatchObject({ active: 1, jobs: [{ run_state: "working" }] });
    const child = (await jobs()).jobs[0]!;
    const next = await send("Review the typeface");
    expect(next.run_id).not.toEqual(first.run_id);
    await expect.poll(() => run(next.run_id!)).toMatchObject({ state: "done" });
    await app.open(page, "/chat/" + chat.id, ws);
    await expect(chip).toHaveAccessibleName(/Working/);
    await page.reload();
    await expect(chip).toHaveAccessibleName(/Working/);
    release();
    await expect(chip).toHaveAccessibleName(/New result/);
    await chip.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("region", { name: "Background tasks" }).getByText(result)).toBeVisible();
    expect(await jobs()).toMatchObject({
      completed: 1,
      active: 0,
      jobs: [{ id: child.id, run_id: child.run_id, result }],
    });
    expect(await run(first.run_id!)).toMatchObject({ state: "done", turn: 1 });
  } finally {
    release();
  }
});
