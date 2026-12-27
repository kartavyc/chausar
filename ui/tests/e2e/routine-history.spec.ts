import type { Routine, RoutineLog, WorkflowRunView } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("follow a schedule through a child question and back to the original occurrence on a phone", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Glaze samples");
  const workflow = (await app.call(
    "workflows.save",
    {
      title: "Glaze review",
      definition: {
        nodes: [
          { id: "start", kind: "trigger", config: { on: "manual" } },
          {
            id: "sample",
            kind: "human",
            config: { question: "Keep the blue glaze?", choices: [{ id: "keep", label: "Keep blue" }] },
          },
          { id: "end", kind: "end", config: { result: "Blue" } },
        ],
        edges: [
          { from: "start", to: "sample" },
          { from: "sample", port: "keep", to: "end" },
        ],
      },
    },
    ws,
  )) as { id: string };
  await app.call("workflows.publish", { id: workflow.id }, ws);
  const at = new Date(Date.now() + 3500).toISOString();
  const r = (await app.call(
    "routines.save",
    {
      title: "Sample review",
      schedule: { at, timezone: "Europe/Paris" },
      do: { workflow_id: workflow.id },
    },
    ws,
  )) as Routine;
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/routines?open=" + r.id, ws);
  const history = page.getByRole("list", { name: "History", exact: true });
  const answer = page.getByRole("button", { name: "Keep blue", exact: true });
  await expect(answer).toBeVisible({ timeout: 15000 });
  await expect(history).toContainText("Europe/Paris");
  await expect(page.getByRole("button", { name: "Do it now" })).toBeDisabled();
  await answer.click();
  await expect(history).toContainText("Done");
  await history.getByRole("link").click();
  await expect(page.getByRole("main")).toContainText("Europe/Paris");
  await page
    .getByRole("list", { name: "Runs it started" })
    .getByRole("link", { name: "Glaze review" })
    .click();
  await expect(page.getByRole("main")).toContainText("Europe/Paris");
  await page.getByRole("link", { name: "Open the original run" }).click();
  await page.getByRole("link", { name: "Routine history" }).click();
  await expect(history.getByRole("listitem")).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  const [log] = (await app.call("routines.history", { id: r.id }, ws)) as RoutineLog[];
  expect(log).toMatchObject({
    source: "schedule",
    outcome: "done",
    due_at: Date.parse(at),
    provenance: { schedule: { at, timezone: "Europe/Paris" } },
  });
});

test("a request that fails keeps its owner, diagnosis and identity when continued", async ({ app, page }) => {
  const ws = await app.workspace("Paper samples");
  const r = (await app.call(
    "routines.save",
    {
      title: "Find a missing proof",
      schedule: { every: "1d" },
      paused: true,
      do: { op: "workflows.get", input: { id: "missing-proof" } },
    },
    ws,
  )) as Routine;
  await app.open(page, "/routines?open=" + r.id, ws);
  await page.getByRole("button", { name: "Do it now" }).click();
  const history = page.getByRole("list", { name: "History", exact: true });
  await expect(history).toContainText("Requested by the owner");
  await page.getByRole("button", { name: "Start a separate run" }).click();
  const confirm = page.getByRole("dialog", { name: "Start from the beginning?" });
  await expect(confirm).toContainText("can repeat work");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(history.getByRole("listitem")).toHaveCount(1);
  await page.getByRole("link", { name: "Review the failed run" }).click();
  const [entry] = (await app.call("routines.history", { id: r.id }, ws)) as RoutineLog[];
  expect(entry?.outcome).toBe("failed");
  await expect(page).toHaveURL(new RegExp("/runs/" + entry?.run_id));
  await expect(page.getByRole("main")).toContainText("Requested by the owner");
  await page.getByRole("button", { name: "Go on from there" }).click();
  await expect(page.getByText("Going on from where it stopped.").first()).toBeVisible();
  await expect
    .poll(async () => {
      const view = (await app.call("workflows.run_get", { id: entry?.run_id }, ws)) as WorkflowRunView;
      return view.routine_log?.outcome;
    })
    .toBe("failed");
  expect(await app.call("routines.history", { id: r.id }, ws)).toHaveLength(1);
});
