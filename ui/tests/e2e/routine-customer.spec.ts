import type {
  Agent,
  Conversation,
  Message,
  RoutineLog,
  RoutineRow,
  WorkflowRunView,
} from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a customer follow-up keeps its reviewed chat and first answer across edits and restart", async ({
  app,
  page,
}) => {
  test.setTimeout(60000);
  const ws = await app.workspace("Paper lanterns");
  const call = <T>(op: string, input: object = {}) => app.call(op, input, ws) as Promise<T>;
  const agent = await call<Agent>("agents.create", {
    name: "Kavi",
    autonomy: "prepare",
    tools: ["routines.save"],
  });
  const chat = (title: string) =>
    call<Conversation>("conversations.create", { title, agent_ids: [agent.id] });
  const planning = await chat("Customer planning");
  const meera = await chat("Meera orders");
  const asha = await chat("Asha orders");
  const draft = {
    title: "Review Meera’s order",
    paused: true,
    schedule: { every: "1d" },
    do: {
      agent_id: agent.id,
      conversation_id: meera.id,
      prompt: "Draft a reminder about Meera’s samples. Send nothing.",
    },
  };
  const list = () => call<RoutineRow[]>("routines.list");
  const propose = async (text: string, input: object) => {
    app.ai.turns.push({
      when: text,
      steps: [
        () => ({ tool: { name: "routines.save", input: { ...input } } }),
        () => ({ text: "Ready for review." }),
      ],
    });
    await call("messages.send", { conversation_id: planning.id, text });
  };
  await propose("Draft a daily follow-up for Meera’s samples in her orders chat.", draft);
  await expect.poll(list).toMatchObject([{ state: "paused", do: draft.do }]);
  const original = (await list())[0]!;
  const id = original.id;
  const history = () => call<RoutineLog[]>("routines.history", { id });
  await app.open(page, "/chat/" + planning.id, ws);
  await page.getByRole("button", { name: "Review routine", exact: true }).click();
  const resume = page.getByRole("button", { name: "Resume", exact: true });
  await resume.click();
  const review = page.getByRole("dialog", { name: /Switch .* on/ });
  await expect(review).toContainText(draft.do.prompt);
  await expect(review).toContainText("Meera orders");
  const current = { ...draft, id, expected: original.revision, schedule: { every: "2d" } };
  await propose("Change the draft to every two days.", current);
  await expect.poll(list).toMatchObject([{ state: "paused", schedule: current.schedule }]);
  await review.getByRole("button", { name: "Switch it on" }).click();
  await expect(page.getByText(/changed since you looked/i).first()).toBeVisible();
  expect((await list())[0]!.state).toBe("paused");
  expect(await history()).toEqual([]);
  await review.getByRole("button", { name: "Not now" }).click();
  await resume.click();
  await expect(review).toContainText("Meera orders");
  await expect(review).toContainText("Every 2 days");
  await review.getByRole("button", { name: "Switch it on" }).click();
  await expect.poll(list).toMatchObject([{ state: "active", schedule: current.schedule }]);
  const result = "Meera, would you like another sample before we print?";
  app.ai.turns.push({ when: draft.do.prompt, steps: [() => ({ text: result })] });
  await page.getByRole("button", { name: "Do it now" }).click();
  await expect.poll(history).toMatchObject([
    {
      outcome: "done",
      note: result,
      source: "manual",
      provenance: { by: "owner" },
      started_on: "this_server",
      chat_id: meera.id,
    },
  ]);
  const log = (await history())[0]!;
  expect(log.thread_id).toBeUndefined();
  const replies = await call<Message[]>("messages.list", { conversation_id: meera.id });
  const answer = replies.find((m) => m.parts.some((part) => part.type === "text" && part.text === result))!;
  const saved = (await list())[0]!;
  // Saving an edit as a draft would also switch off a live schedule.
  // It must ask even though Kavi can prepare drafts without permission.
  await propose("Replace this with a paused draft for Asha’s orders.", {
    ...current,
    expected: saved.revision,
    title: "Review Asha’s order",
    do: { ...draft.do, conversation_id: asha.id, prompt: "Check Asha’s order." },
  });
  await page.goto(app.url + "/chat/" + planning.id);
  const allow = page.getByRole("button", { name: "Allow this", exact: true }).first();
  await expect(allow).toBeVisible({ timeout: 15000 });
  const reviewLines = page.locator("dl").filter({ hasText: "Reports in" }).first();
  await expect(reviewLines).toContainText("Meera orders");
  await expect(reviewLines).toContainText("Asha orders");
  await expect(reviewLines).toContainText("Scheduled runs stop until the routine is switched on again.");
  expect((await list())[0]!.revision).toBe(saved.revision);
  await allow.click();
  await expect.poll(list).toMatchObject([{ state: "paused", do: { conversation_id: asha.id } }]);
  await page.goto("about:blank");
  await app.kill();
  await app.restart();
  expect(await history()).toEqual([log]);
  const view = await call<WorkflowRunView>("workflows.run_get", { id: log.run_id });
  expect(view.routine_log).toEqual(log);
  expect((await list())[0]!.last).toEqual(log);
  await page.goto(app.url + "/routines?open=" + id);
  const past = page.getByRole("list", { name: "History", exact: true });
  await expect(past).toContainText("Requested by the owner");
  await expect(past).toContainText("Started on this Chausar server");
  await expect(past).toContainText("Meera orders");
  await expect(past).not.toContainText("Asha orders");
  await past.getByRole("button", { name: "Open reply" }).click();
  await expect(page).toHaveURL(app.url + "/chat/" + meera.id + "?message=" + answer.id);
  await expect(page.locator("article#" + answer.id)).toContainText(result);
  expect(await call("messages.list", { conversation_id: asha.id })).toEqual([]);
});
