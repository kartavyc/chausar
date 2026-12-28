import type { Agent, WorkflowRunsPage, WorkflowView } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("an owner reviews and publishes a scheduled step's AI without changing the agent", async ({
  fresh,
  page,
}) => {
  const model = "gpt-5-fixture";
  fresh.ai.models = ["small-test-1", model];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Paper studio");
  const agent = (await fresh.call(
    "agents.create",
    { name: "Mira", provider_id: "openai", model: "small-test-1" },
    ws,
  )) as Agent;
  const saved = (await fresh.call(
    "workflows.save",
    {
      title: "Scheduled stock review",
      definition: {
        nodes: [
          {
            id: "start",
            kind: "trigger",
            title: "Morning schedule",
            config: { on: "schedule", schedule: { at: "2099-01-01T09:00:00Z" }, skip_if_running: true },
          },
          {
            id: "work",
            position: { x: 300, y: 0 },
            kind: "agent",
            title: "Review stock",
            config: { agent_id: agent.id, prompt: "Summarize the stock notes", context: "Fictional notes" },
          },
          {
            id: "done",
            position: { x: 600, y: 0 },
            kind: "end",
            title: "Finish",
            config: { result: "Review complete" },
          },
        ],
        edges: [
          { from: "start", to: "work" },
          { from: "work", to: "done" },
        ],
        settings: { timeout_minutes: 180 },
      },
    },
    ws,
  )) as { id: string };
  const read = () => fresh.call("workflows.get", { id: saved.id }, ws) as Promise<WorkflowView>;
  const before = await read();
  const agentBefore = await fresh.call("agents.get", { id: agent.id }, ws);
  fresh.ai.asked = [];
  await page.setViewportSize({ width: 1440, height: 900 });
  await fresh.open(page, "/workflows/" + saved.id, ws);
  await page.getByRole("group", { name: /^Review stock/ }).click();
  await page.getByRole("combobox", { name: "AI for this step" }).click();
  await page.getByRole("option", { name: /OpenAI/ }).click();
  await page.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: model, exact: true }).click();
  await page.getByRole("combobox", { name: "How much it thinks" }).click();
  await page.getByRole("option", { name: "A lot", exact: true }).click();
  const pick = { provider_id: "openai", model, effort: "high" };
  await expect
    .poll(async () => (await read()).definition.nodes?.find((node) => node.id === "work")?.config?.step_ai)
    .toMatchObject(pick);
  const checked = await fresh.call("workflows.validate", { id: saved.id }, ws);
  expect(checked, JSON.stringify(checked)).toMatchObject({ ok: true });
  await page.getByRole("main").getByRole("button", { name: "Make it live", exact: true }).click();
  const review = page.getByRole("dialog", { name: 'Make "Scheduled stock review" live?' });
  await expect(review).toContainText("Review stock");
  await expect(review).toContainText("OpenAI");
  await expect(review).toContainText(model);
  await expect(review).toContainText("A lot");
  await review.getByRole("button", { name: "Make it live", exact: true }).click();
  await expect(review).toBeHidden();
  await expect.poll(async () => (await read()).state).toBe("live");
  const after = await read();
  expect(after.live_version).toBe(after.shown_version);
  const expected = structuredClone(before.definition);
  const step = expected.nodes!.find((node) => node.id === "work")!;
  step.config = { ...step.config, step_ai: pick };
  expect(after.definition).toEqual(expected);
  expect(await fresh.call("agents.get", { id: agent.id }, ws)).toEqual(agentBefore);
  expect(
    ((await fresh.call("workflows.runs", { workflow_id: saved.id }, ws)) as WorkflowRunsPage).runs,
  ).toEqual([]);
  expect(fresh.ai.asked).toEqual([]);
});
