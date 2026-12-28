import type { Page } from "@playwright/test";
import type { Ops, WorkflowDefinition, WorkflowNode } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const offer = "Retry with published settings";
const input = { request: "Fixture batch" };
const originalNote = { title: "Request received", body: input.request };
const badValue = "{{ trigger.request | money }}";
const runPath = (id: string) => `/workflows/runs/${encodeURIComponent(id)}`;

function note(id: string, title: string, body: string): WorkflowNode {
  return {
    id,
    title,
    kind: "tool",
    config: { tool: "objects.create", input: { type: "note", fields: { title, body } } },
  };
}

function workflow(...steps: WorkflowNode[]): WorkflowDefinition {
  const nodes: WorkflowNode[] = [
    { id: "start", kind: "trigger", config: { on: "manual" } },
    note("record", originalNote.title, "{{ trigger.request }}"),
    ...steps,
  ];
  return {
    inputs: [{ id: "request", label: "Request", kind: "text", required: true }],
    nodes,
    edges: nodes.slice(1).map((node, index) => ({ from: nodes[index]!.id, to: node.id })),
  };
}

function withValue(value: string) {
  return workflow(
    { id: "shape", kind: "transform", title: "Prepare the result", config: { value } },
    note("finish", "Request completed", "{{ nodes.shape.output }}"),
    {
      id: "end",
      kind: "end",
      config: { result: { note: "{{ nodes.record.output.id }}", value: "{{ nodes.shape.output }}" } },
    },
  );
}

async function failedRun(app: Stage, title: string, definition: WorkflowDefinition, failedStep: string) {
  const ws = await app.workspace(title);
  const call = <Op extends keyof Ops>(op: Op, value: Ops[Op]["input"]) =>
    app.call(op, value, ws) as Promise<Ops[Op]["output"]>;
  const saved = await call("workflows.save", { title, definition });
  const publishVersion = ({ id, version, hash }: typeof saved) =>
    call("workflows.publish", { id, version, hash });
  await publishVersion(saved);
  const { id } = await call("workflows.run", { id: saved.id, input });
  const run = (id: string) => call("workflows.run_get", { id });
  await expect.poll(() => run(id)).toMatchObject({ state: "failed", error: { node_id: failedStep } });
  const notes = () => call("objects.query", { type: "note" });
  const before = await notes();
  expect(before).toMatchObject({ total: 1, rows: [{ fields: originalNote }] });
  return {
    ws,
    call,
    run,
    notes,
    before,
    old: await run(id),
    async publish(definition: WorkflowDefinition) {
      return publishVersion(await call("workflows.save", { id: saved.id, definition }));
    },
    async runIds() {
      const { runs } = await call("workflows.runs", { workflow_id: saved.id, trials: true });
      return runs.map((run) => run.id).sort();
    },
  };
}

async function openReview(page: Page) {
  await page.getByRole("button", { name: offer, exact: true }).click();
  return page.getByRole("dialog", { name: offer, exact: true });
}

test("the reviewed retry links both live runs and carries forward the completed write", async ({
  app,
  page,
}) => {
  const fixture = await failedRun(app, "Retry a request", withValue(badValue), "shape");
  const { old, before } = fixture;
  const value = "Ready for filing";
  const published = await fixture.publish(withValue(value));

  await app.open(page, runPath(old.id), fixture.ws);
  const dialog = await openReview(page);
  await expect(dialog.getByText(`Earlier run used version ${old.version}`, { exact: true })).toBeVisible();
  await expect(dialog.getByText(`Published version ${published.version}`, { exact: true })).toBeVisible();
  await expect(dialog.getByText("Failed step · Prepare the result", { exact: true })).toBeVisible();
  await expect(dialog.getByRole("listitem").filter({ hasText: "Request received" })).toContainText(
    "objects.create",
  );
  await expect(dialog.getByText(badValue, { exact: true })).toBeVisible();
  await expect(dialog.getByText(value, { exact: true })).toBeVisible();
  expect(await fixture.runIds()).toEqual([old.id]);
  expect(await fixture.notes()).toEqual(before);

  await dialog.getByRole("button", { name: "Start new attempt", exact: true }).click();
  const original = page.getByRole("link", { name: "Open the original run", exact: true });
  await expect(original).toHaveAttribute("href", runPath(old.id));
  const attemptPath = new URL(page.url()).pathname;
  const attempt = decodeURIComponent(attemptPath.slice("/workflows/runs/".length));
  expect(attempt).not.toBe(old.id);

  const recordId = before.rows![0]!.id;
  const recorded = old.steps.find((step) => step.node_id === "record")?.output;
  expect(recorded).toMatchObject({ id: recordId });
  await expect
    .poll(() => fixture.run(attempt))
    .toMatchObject({
      mode: "live",
      state: "done",
      version: published.version,
      input,
      options: { retry_of: old.id },
      output: { note: recordId, value },
      steps: expect.arrayContaining([
        expect.objectContaining({ node_id: "record", state: "done", pinned: true, output: recorded }),
      ]),
    });

  await original.click();
  await expect(page).toHaveURL(app.url + runPath(old.id));
  await expect(page.getByRole("button", { name: offer, exact: true })).toHaveCount(0);
  await page.getByRole("link", { name: "Open the new attempt", exact: true }).click();
  await expect(page).toHaveURL(app.url + attemptPath);
  expect(await fixture.run(old.id)).toEqual(old);
  expect(await fixture.runIds()).toEqual([old.id, attempt].sort());
  expect(await fixture.notes()).toMatchObject({
    total: 2,
    rows: expect.arrayContaining([
      expect.objectContaining({ id: recordId, fields: originalNote }),
      expect.objectContaining({ fields: { title: "Request completed", body: value } }),
    ]),
  });
});

test("publishing during review disables confirmation until the owner opens a fresh review", async ({
  app,
  page,
}) => {
  const fixture = await failedRun(app, "Review a changing request", withValue(badValue), "shape");
  const { old, before } = fixture;
  const first = await fixture.publish(withValue("Ready for filing"));
  await app.open(page, runPath(old.id), fixture.ws);
  const dialog = await openReview(page);
  const start = dialog.getByRole("button", { name: "Start new attempt", exact: true });
  await expect(dialog.getByText(`Published version ${first.version}`, { exact: true })).toBeVisible();
  await expect(start).toBeEnabled();

  const latest = await fixture.publish(withValue("Hold for review"));
  await expect(dialog.getByRole("alert")).toContainText("The review changed.");
  await expect(start).toBeDisabled();
  await expect(dialog.getByText(`Published version ${first.version}`, { exact: true })).toBeVisible();
  expect(await fixture.runIds()).toEqual([old.id]);
  expect(await fixture.notes()).toEqual(before);

  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await openReview(page);
  await expect(dialog.getByText(`Published version ${latest.version}`, { exact: true })).toBeVisible();
  await expect(dialog.getByText("Hold for review", { exact: true })).toBeVisible();
  await expect(start).toBeEnabled();
});

test("an attempted tool blocks a new attempt while the original can still go on", async ({ app, page }) => {
  const originalPath = "request-source.txt";
  const read = (path: string) =>
    workflow({ id: "read", kind: "tool", config: { tool: "files.read", input: { path } } });
  const fixture = await failedRun(app, "Recover a missing file", read(originalPath), "read");
  const { old, before } = fixture;
  expect(old.error?.message).toContain(originalPath);
  expect(old.steps.find((step) => step.node_id === "read")).toMatchObject({
    state: "failed",
    input: { tool: "files.read", input: { path: originalPath } },
  });
  await fixture.publish(read("replacement-source.txt"));

  await app.open(page, runPath(old.id), fixture.ws);
  const dialog = await openReview(page);
  await expect(dialog.getByRole("alert")).toContainText("The new settings cannot safely continue this run.");
  await expect(dialog.getByRole("button", { name: "Start new attempt", exact: true })).toHaveCount(0);
  expect(await fixture.runIds()).toEqual([old.id]);
  expect(await fixture.notes()).toEqual(before);

  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  const text = "The original request is ready.";
  await fixture.call("files.write", { path: originalPath, text });
  await page.getByRole("button", { name: "Go on from there", exact: true }).click();
  await expect
    .poll(() => fixture.run(old.id))
    .toMatchObject({
      state: "done",
      version: old.version,
      output: { text },
    });
  await expect(page).toHaveURL(app.url + runPath(old.id));
  expect(await fixture.runIds()).toEqual([old.id]);
  expect(await fixture.notes()).toEqual(before);
});
