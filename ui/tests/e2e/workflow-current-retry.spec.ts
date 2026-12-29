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

function batch(value: string): WorkflowDefinition {
  return {
    nodes: [
      { id: "start", kind: "trigger", config: { on: "manual" } },
      { id: "each", kind: "each", config: { items: ["Asha", "Ravi", "Mia"] } },
      note("record", "Record request", "{{ item }}"),
      { id: "pick", kind: "condition", config: { rules: [{ value: "{{ index }}", op: "eq", to: 1 }] } },
      { id: "shape", kind: "transform", title: "Prepare result", config: { value } },
      { id: "keep", kind: "transform", config: { value: "{{ nodes.record.output.id }}" } },
      { id: "end", kind: "end", config: { result: "{{ nodes.each.output.results }}" } },
    ],
    edges: [
      { from: "start", to: "each" },
      { from: "each", port: "item", to: "record" },
      { from: "record", to: "pick" },
      { from: "pick", port: "yes", to: "shape" },
      { from: "pick", port: "no", to: "keep" },
      { from: "each", port: "done", to: "end" },
    ],
  };
}

for (const language of ["en", "hi"] as const) {
  test(`review a failed loop after restart and keep both recorded requests (${language})`, async ({
    fresh,
    page,
  }) => {
    const hindi = language === "hi";
    const ws = await fresh.workspace("Retry pending request");
    const call = <Op extends keyof Ops>(op: Op, value: Ops[Op]["input"]) =>
      fresh.call(op, value, ws) as Promise<Ops[Op]["output"]>;
    const publish = async (value: string, id?: string) => {
      const saved = await call("workflows.save", { id, title: "File requests", definition: batch(value) });
      await call("workflows.publish", { id: saved.id, version: saved.version, hash: saved.hash });
      return saved.id;
    };
    const workflowId = await publish("{{ item | money }}");
    const { id } = await call("workflows.run", { id: workflowId, input: {} });
    const run = (id: string, iter?: string) => call("workflows.run_get", { id, iter });
    const records = () => call("objects.query", { type: "note" });
    await expect
      .poll(() => run(id))
      .toMatchObject({ state: "failed", error: { node_id: "shape", iter: "each:1" } });
    const before = await records();
    expect(before.total).toBe(2);
    await publish("Reviewed {{ item }}", workflowId);
    await fresh.kill();
    await fresh.restart();

    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      lookedAround: [ws],
    });
    await page.setViewportSize({ width: 1550, height: 940 });
    await fresh.open(page, runPath(id), ws);
    const pass = hindi ? "चक्र" : "pass";
    await page.getByRole("button", { name: hindi ? "कदम दिखाएँ" : "Show the step", exact: true }).click();
    await expect(page.getByText(`Prepare result (${pass} 2)`, { exact: true })).toBeVisible();
    const reviewLabel = hindi ? "प्रकाशित सेटिंग के साथ दोबारा चलाएँ" : offer;
    await page.getByRole("button", { name: reviewLabel, exact: true }).click();
    const dialog = page.getByRole("dialog", { name: reviewLabel, exact: true });
    await expect(
      dialog.getByText(`${hindi ? "असफल चरण" : "Failed step"} · Prepare result (${pass} 2)`, { exact: true }),
    ).toBeVisible();
    for (const n of [1, 2]) {
      await expect(
        dialog.getByRole("listitem").filter({ hasText: `Record request (${pass} ${n})` }),
      ).toContainText("objects.create");
    }
    expect(await records()).toEqual(before);
    await dialog
      .getByRole("button", { name: hindi ? "नया प्रयास शुरू करें" : "Start new attempt", exact: true })
      .click();
    await expect(
      page.getByRole("link", { name: hindi ? "मूल रन खोलें" : "Open the original run", exact: true }),
    ).toHaveAttribute("href", runPath(id));
    const next = decodeURIComponent(new URL(page.url()).pathname.slice("/workflows/runs/".length));
    expect(next).not.toBe(id);
    await expect.poll(() => run(next)).toMatchObject({ state: "done", options: { retry_of: id } });
    const after = await records();
    expect(after.total).toBe(3);
    expect(after.rows).toEqual(expect.arrayContaining(before.rows!));
    const ids = ["Asha", "Ravi", "Mia"].map(
      (name) => after.rows!.find((row) => row.fields.body === name)?.id,
    );
    expect(ids.every(Boolean)).toBe(true);
    const output = (await run(next)).output;
    expect(output).toEqual([ids[0], "Reviewed Ravi", ids[2]]);
    const result = hindi ? "रन का नतीजा" : "Run result";
    const showResult = page.getByRole("button", { name: result, exact: true });
    await expect(showResult).toHaveCount(1);
    await showResult.click();
    const shown = page.getByRole("dialog", { name: result, exact: true }).locator("pre");
    expect(JSON.parse(await shown.innerText())).toEqual(output);
    await page.keyboard.press("Escape");
    for (const index of [0, 1]) {
      const passRun = await run(next, `each:${index}`);
      expect(passRun.steps.find((s) => s.node_id === "record")).toMatchObject({
        pinned: true,
        output: { id: ids[index] },
      });
    }
    expect((await run(id)).state).toBe("failed");
  });
}

test("review and retry a nested loop after restart without recording requests twice", async ({
  fresh,
  page,
}) => {
  const ws = await fresh.workspace("Retry nested requests");
  const call = <Op extends keyof Ops>(op: Op, value: Ops[Op]["input"]) =>
    fresh.call(op, value, ws) as Promise<Ops[Op]["output"]>;
  const definition = (value: string): WorkflowDefinition => ({
    nodes: [
      { id: "start", kind: "trigger", config: { on: "manual" } },
      { id: "outer", kind: "each", title: "Regions", config: { items: ["North", "South"] } },
      { id: "inner", kind: "each", title: "Requests", config: { items: ["Asha", "Ravi"] } },
      note("record", "Record request", "{{ loops.outer.item }} {{ item }}"),
      {
        id: "pick",
        kind: "condition",
        config: { expression: "loops.outer.index == 0 and index == 1" },
      },
      { id: "shape", kind: "transform", title: "Prepare result", config: { value } },
      { id: "keep", kind: "transform", config: { value: "{{ nodes.record.output.id }}" } },
      { id: "batch", kind: "transform", config: { value: "{{ nodes.inner.output.results }}" } },
      { id: "end", kind: "end", config: { result: "{{ nodes.outer.output.results }}" } },
    ],
    edges: [
      { from: "start", to: "outer" },
      { from: "outer", port: "item", to: "inner" },
      { from: "inner", port: "item", to: "record" },
      { from: "record", to: "pick" },
      { from: "pick", port: "yes", to: "shape" },
      { from: "pick", port: "no", to: "keep" },
      { from: "inner", port: "done", to: "batch" },
      { from: "outer", port: "done", to: "end" },
    ],
  });
  const saved = await call("workflows.save", {
    title: "File regional requests",
    definition: definition("{{ item | money }}"),
  });
  await call("workflows.publish", { id: saved.id, version: saved.version, hash: saved.hash });
  const { id } = await call("workflows.run", { id: saved.id, input: {} });
  const run = (id: string, iter?: string) => call("workflows.run_get", { id, iter });
  const failed = { state: "failed", error: { node_id: "shape", iter: "outer:0/inner:1" } };
  await expect.poll(() => run(id)).toMatchObject(failed);
  const records = () => call("objects.query", { type: "note" });
  const before = await records();
  expect(before.total).toBe(2);
  const updated = await call("workflows.save", {
    id: saved.id,
    definition: definition("Reviewed {{ loops.outer.item }} {{ item }}"),
  });
  await call("workflows.publish", { id: updated.id, version: updated.version, hash: updated.hash });
  await fresh.kill();
  await fresh.restart();

  await page.addInitScript(
    (id) => localStorage.setItem("chausar.prefs", JSON.stringify({ lookedAround: [id] })),
    ws,
  );
  await fresh.open(page, runPath(id), ws);
  const dialog = await openReview(page);
  await expect(
    dialog.getByText("Failed step · Prepare result (pass 1 of Regions and pass 2 of Requests)", {
      exact: true,
    }),
  ).toBeVisible();
  for (const n of [1, 2]) {
    await expect(
      dialog
        .getByRole("listitem")
        .filter({ hasText: `Record request (pass 1 of Regions and pass ${n} of Requests)` }),
    ).toContainText("objects.create");
  }
  expect(await records()).toEqual(before);
  await dialog.getByRole("button", { name: "Start new attempt", exact: true }).click();
  await expect(page.getByRole("link", { name: "Open the original run", exact: true })).toHaveAttribute(
    "href",
    runPath(id),
  );
  const next = decodeURIComponent(new URL(page.url()).pathname.slice("/workflows/runs/".length));
  expect(next).not.toBe(id);
  await expect.poll(() => run(next)).toMatchObject({ state: "done", options: { retry_of: id } });
  expect(await run(id)).toMatchObject(failed);

  const after = await records();
  expect(after.total).toBe(4);
  expect(after.rows).toEqual(expect.arrayContaining(before.rows!));
  const ids = ["North Asha", "North Ravi", "South Asha", "South Ravi"].map(
    (request) => after.rows!.find((row) => row.fields.body === request)?.id,
  );
  expect(ids.every(Boolean)).toBe(true);
  expect((await run(next)).output).toEqual([
    [ids[0], "Reviewed North Ravi"],
    [ids[2], ids[3]],
  ]);
  for (const index of [0, 1]) {
    const passRun = await run(next, `outer:0/inner:${index}`);
    expect(passRun.steps.find((step) => step.node_id === "record")).toMatchObject({
      pinned: true,
      output: { id: ids[index] },
    });
  }
});
