import type { Agent, Message, Part, Run, Task } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("a task opens two live questions and resumes from its remaining question after an engine restart", async ({
  fresh: app,
  page,
}) => {
  test.setTimeout(60_000);
  const title = "Prepare the carton for the sample shipment";
  const label = "What should the display card say?";
  const handling = "Which handling marks belong on the carton?";
  const mark = "Keep dry";
  const note = "Add a blue border";
  const handlingAnswer = `${mark}, ${note}`;
  const labelAnswer = "Sample stock only";
  const partial = "The handling marks are set. I still need the display card text.";
  const result = "The carton instructions are ready.";

  await page.setViewportSize({ width: 1280, height: 900 });
  await page.route("**/*", (route) =>
    new URL(route.request().url()).origin === app.url ? route.continue() : route.abort(),
  );
  await page.addInitScript(
    ({ url, token }) => {
      if (location.origin !== url) return;
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "en" }));
    },
    { url: app.url, token: app.token },
  );
  await app.call("providers.connect", { id: "openai", base_url: app.ai.url, key: KEYS.good });
  const ws = await app.workspace("Sample dispatch");
  const agent = (await app.call(
    "agents.create",
    { name: "Packing desk", provider_id: "openai", wait_for_ai: true, plan_first: false, skills: ["@none"] },
    ws,
  )) as Agent;

  const showHandling = Promise.withResolvers<void>();
  const finishTurn = Promise.withResolvers<void>();
  app.ai.turns = [
    {
      when: title,
      steps: [
        () => ({ tool: { name: "messages.ask", input: { question: label, person_only: true } } }),
        async () => {
          await showHandling.promise;
          return {
            tool: {
              name: "messages.ask",
              input: { question: handling, options: [mark, "Fragile"], multiple: true, person_only: true },
            },
          };
        },
        async () => {
          await finishTurn.promise;
          return { text: "Waiting for the carton choices." };
        },
      ],
    },
    // The model replies only when the engine gives it the answer paired with its question.
    {
      when: `${handling}\n</note>\nThe owner answers: ${handlingAnswer}`,
      steps: [() => ({ text: partial })],
    },
    {
      when: `${label}\n</note>\nThe owner answers: ${labelAnswer}`,
      steps: [() => ({ text: result })],
    },
  ];

  try {
    const task = (await app.call("tasks.create", { title, agent_id: agent.id }, ws)) as Task;
    const { conversation_id: chat, run_id: runId } = task;
    if (!chat || !runId) throw new Error("The task did not start a run in a chat");
    const run = () => app.call("runs.get", { id: runId }, ws) as Promise<Run>;
    const questions = async () => {
      const messages = (await app.call("messages.list", { conversation_id: chat }, ws)) as Message[];
      return messages
        .filter((m) => m.run_id === runId && m.sender.kind === "agent" && m.sender.agent_id === agent.id)
        .flatMap((m) => m.parts)
        .filter((part): part is Extract<Part, { type: "question" }> => part.type === "question");
    };

    await app.open(page, `/chat/${chat}`, ws);
    const nav = page.getByRole("navigation", { name: "Open questions" });
    const labelLink = nav.getByRole("button", { name: label, exact: true });
    const handlingLink = nav.getByRole("button", { name: handling, exact: true });
    const labelForm = page.getByRole("region", { name: label, exact: true });
    const handlingForm = page.getByRole("region", { name: handling, exact: true });
    const input = { name: "Your answer", exact: true };
    const submit = { name: "Answer", exact: true };

    await expect(labelLink).toBeVisible();
    await expect(handlingLink).toHaveCount(0);
    showHandling.resolve();
    await expect(handlingLink).toBeVisible();
    await expect(labelLink).toBeVisible();
    await expect(labelForm.getByRole("textbox", input)).toBeEnabled();
    await expect(handlingForm.getByRole("textbox", input)).toBeEnabled();
    const open = await questions();
    expect(open.map((q) => q.text).sort()).toEqual([label, handling].sort());
    const labelId = open.find((q) => q.text === label)!.id;
    const handlingId = open.find((q) => q.text === handling)!.id;
    expect(labelId).not.toBe(handlingId);
    const answers = async () => Object.fromEntries((await questions()).map((q) => [q.id, q.answer ?? null]));
    expect(await answers()).toEqual({ [labelId]: null, [handlingId]: null });
    const active = await run();
    expect(active).toMatchObject({ state: "working", task_id: task.id, conversation_id: chat });
    expect(active.waiting.map((w) => w.key).sort()).toEqual(
      [labelId, handlingId].map((id) => `question:${id}`).sort(),
    );

    await handlingLink.click();
    await handlingForm.getByRole("checkbox", { name: mark, exact: true }).check();
    await handlingForm.getByRole("textbox", input).fill(note);
    await handlingForm.getByRole("button", submit).click();
    await expect.poll(answers).toEqual({ [labelId]: null, [handlingId]: handlingAnswer });
    await expect(handlingForm).toContainText(handlingAnswer);
    await expect(handlingLink).toHaveCount(0);
    await expect(labelLink).toBeVisible();
    finishTurn.resolve();

    const remaining = [{ kind: "owner", key: `question:${labelId}` }];
    await expect.poll(run).toMatchObject({
      state: "waiting",
      turn: active.turn + 1,
      result: partial,
      waiting: remaining,
    });
    await app.kill();
    await app.restart();
    await page.reload();

    await expect(labelLink).toBeVisible();
    await expect(handlingLink).toHaveCount(0);
    await expect(handlingForm).toContainText(handlingAnswer);
    expect(await answers()).toEqual({ [labelId]: null, [handlingId]: handlingAnswer });
    expect(await run()).toMatchObject({ state: "waiting", turn: active.turn + 1, waiting: remaining });

    await labelLink.click();
    await labelForm.getByRole("textbox", input).fill(labelAnswer);
    await labelForm.getByRole("button", submit).click();
    await expect(labelForm).toContainText(labelAnswer);
    await expect(nav).toHaveCount(0);
    await expect.poll(run).toMatchObject({ state: "done", turn: active.turn + 2, result, waiting: [] });
    expect(await app.call("tasks.get", { id: task.id }, ws)).toMatchObject({
      state: "done",
      attempts: 1,
      run_id: runId,
      conversation_id: chat,
      result,
    });
    expect(await answers()).toEqual({ [labelId]: labelAnswer, [handlingId]: handlingAnswer });
  } finally {
    showHandling.resolve();
    finishTurn.resolve();
  }
});
