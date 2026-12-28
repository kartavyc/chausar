import type { Page } from "@playwright/test";
import type { Input, OpName, Output, WorkflowDefinition } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const originalTitle = "Show proof";
const savedTitle = "Show signed proof";
const originalReview = { id: "paper", title: "Check paper proof" };
const savedReview = { id: "print", title: "Check print proof" };
const added = "Added by an agent";
const changed = "Changed by an agent";
const suggested = "Agent suggests a change";

function definition(review: typeof originalReview, title: string): WorkflowDefinition {
  return {
    nodes: [
      {
        id: "start",
        title: "Sample arrives",
        kind: "trigger",
        config: { on: "manual" },
        position: { x: 0, y: 0 },
      },
      {
        ...review,
        kind: "human",
        config: { question: "Is the proof clear?", choices: [{ id: "yes", label: "Looks clear" }] },
        position: { x: 0, y: 180 },
      },
      { id: "proof", title, kind: "end", config: { result: "Ready" }, position: { x: 0, y: 360 } },
    ],
    edges: [
      { from: "start", to: review.id },
      { from: review.id, port: "yes", to: "proof" },
    ],
  };
}

async function setup(app: Stage) {
  const ws = await app.workspace("Sample proof desk");
  const call = <N extends OpName>(op: N, input: Input<N>) => app.call(op, input, ws) as Promise<Output<N>>;
  const { id } = await call("workflows.save", {
    title: "Review a sample proof",
    definition: definition(originalReview, originalTitle),
  });
  const lead = await call("agents.lead", {});
  await call("permissions.save", {
    policy: {
      title: "Save sample proof edits",
      rule: "allow",
      scope: { tools: ["workflows.save"], agent_ids: [lead.id] },
    },
  });

  const get = () => call("workflows.get", { id });
  const versions = () => call("workflows.versions", { id });
  async function saveAsAgent(next: WorkflowDefinition) {
    const before = await get();
    const prompt = "Save the revised sample proof steps in this draft workflow.";
    app.ai.turns.push({
      when: prompt,
      steps: [
        () => ({
          tool: { name: "workflows.save", input: { id, revision: before.revision, definition: next } },
        }),
        () => ({ text: "Finished the sample proof edit." }),
      ],
    });
    const { run_id } = await call("agents.ask", {
      agent_id: lead.id,
      prompt,
      tools: ["workflows.save"],
      background: true,
    });
    await expect
      .poll(() => call("runs.get", { id: run_id }), { timeout: 15_000 })
      .toMatchObject({ state: "done" });
    const saved = await get();
    expect(saved).toMatchObject({
      revision: before.revision + 1,
      version: before.version + 1,
      state: "draft",
      definition: next,
    });
    expect(saved.live_version ?? null).toBeNull();
    expect(await versions()).toMatchObject([
      { by: `agent:${lead.id}`, hash: saved.hash, version: saved.version },
      { by: "owner", hash: before.hash, version: before.version },
    ]);
    return saved;
  }
  const runs = () => call("workflows.runs", { workflow_id: id });
  return { ws, path: `/workflows/${id}`, get, versions, saveAsAgent, runs };
}

function editor(page: Page) {
  const main = page.getByRole("main");
  const button = (name: string) => main.getByRole("button", { name, exact: true });
  const card = (title: string) => main.getByRole("group", { name: new RegExp(`^${title}\\.`) });
  const row = (title: string) => main.getByRole("button", { name: new RegExp(`^${title}\\b`) });
  return { main, button, card, row };
}

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1550, height: 940 });
});

test("saved agent edits and a pending suggestion are distinct in the drawing and list", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const { ws, path, get, versions, saveAsAgent, runs } = await setup(app);
  await app.open(page, path, ws);
  const { main, button, card, row } = editor(page);
  await expect(card(originalReview.title)).toBeVisible();

  const saved = await saveAsAgent(definition(savedReview, savedTitle));
  const history = await versions();
  const status = main.getByRole("status").filter({ hasText: "An agent removed Check paper proof." });
  await expect(status).toBeVisible();
  await expect(status).toContainText(savedTitle);
  await expect(card(savedTitle).getByText(changed, { exact: true })).toBeVisible();
  await expect(card(savedReview.title).getByText(added, { exact: true })).toBeVisible();
  await expect(card(originalReview.title)).toHaveCount(0);

  await button("Show as a list").click();
  await expect(row(savedTitle).getByText(changed, { exact: true })).toBeVisible();
  await expect(row(savedReview.title).getByText(added, { exact: true })).toBeVisible();
  await expect(row(originalReview.title)).toHaveCount(0);

  const prompt = "Suggest a different name for the final proof step.";
  const explanation = "The new name says which proof is ready.";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({
        text: JSON.stringify({
          title: saved.title,
          definition: JSON.stringify(definition(savedReview, "Show the ready proof")),
          explanation,
          questions: [],
        }),
      }),
    ],
  });
  await button("Show as a drawing").click();
  await button("Change it in words").click();
  const details = main.getByRole("complementary", { name: "Details" });
  await details.getByRole("textbox", { name: "What should be different?" }).fill(prompt);
  await details.getByRole("button", { name: "Suggest a change", exact: true }).click();
  await expect(details.getByText(explanation, { exact: true })).toBeVisible({ timeout: 20_000 });
  await expect(details.getByRole("button", { name: "Use this", exact: true })).toBeEnabled();
  await expect(card(savedTitle).getByText(suggested, { exact: true })).toBeVisible();
  await expect(card(savedTitle).getByText(changed, { exact: true })).toHaveCount(0);
  await expect(card(savedReview.title).getByText(added, { exact: true })).toBeVisible();

  await button("Show as a list").click();
  await expect(row(savedTitle).getByText(suggested, { exact: true })).toBeVisible();
  await expect(row("Show the ready proof")).toHaveCount(0);
  expect(await get()).toEqual(saved);
  expect(await versions()).toEqual(history);

  await details.getByRole("button", { name: "Leave it as it was", exact: true }).click();
  await expect(row(savedTitle).getByText(changed, { exact: true })).toBeVisible();
  await expect(row(savedTitle).getByText(suggested, { exact: true })).toHaveCount(0);
  expect(await get()).toEqual(saved);
  expect(await runs()).toMatchObject({ runs: [] });
});

test("a saved agent edit leaves the owner's local draft recoverable after reload", async ({ app, page }) => {
  test.setTimeout(60_000);
  const { ws, path, get, versions, saveAsAgent, runs } = await setup(app);
  // Let the agent commit first, then forward the owner's real autosave with its original revision.
  const pending: { release?: () => void } = {};
  await page.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw)) as { op?: string };
      if (frame.op === "workflows.save" && !pending.release) pending.release = () => engine.send(raw);
      else engine.send(raw);
    });
  });
  await app.open(page, path, ws);
  const { main, button, card, row } = editor(page);
  const localTitle = "Show my proof notes";
  await card(originalTitle).click();
  const name = main.getByRole("textbox", { name: "Name of the step" });
  await name.fill(localTitle);
  await expect.poll(() => !!pending.release).toBe(true);

  const saved = await saveAsAgent(definition(originalReview, savedTitle));
  const history = await versions();
  pending.release!();
  const clash = main.getByRole("alert").filter({ hasText: "Someone else changed this workflow" });
  await expect(clash).toBeVisible();
  const status = main.getByRole("status").filter({ hasText: "Your draft is unchanged." });
  await expect(status).toContainText(`An agent updated ${savedTitle}.`);
  await expect(status).toBeVisible();
  await expect(name).toHaveValue(localTitle);
  await expect(card(localTitle)).toBeVisible();
  await expect(card(savedTitle)).toHaveCount(0);
  await expect(card(localTitle).getByText(changed, { exact: true })).toHaveCount(0);

  await button("Show as a list").click();
  await expect(row(localTitle)).toBeVisible();
  await expect(row(localTitle).getByText(changed, { exact: true })).toHaveCount(0);
  expect(await get()).toEqual(saved);

  await page.reload();
  await expect(row(savedTitle)).toBeVisible();
  await expect(row(localTitle)).toHaveCount(0);
  const kept = main.getByRole("list", { name: "Changes kept on this device" });
  await expect(kept.getByText("Unsaved changes are kept on this device.")).toBeVisible();
  await kept.getByRole("button", { name: "See what differs", exact: true }).click();
  await expect(kept).toContainText(`Renamed ${savedTitle} to ${localTitle}`);
  await kept.getByRole("button", { name: "Bring them back", exact: true }).click();
  await expect(clash).toBeVisible();
  await expect(row(localTitle)).toBeVisible();
  expect(await get()).toEqual(saved);
  expect(await versions()).toEqual(history);
  expect(await runs()).toMatchObject({ runs: [] });
});
