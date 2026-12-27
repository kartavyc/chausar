import { expect, test } from "./fixtures";
import type { WorkflowRunsPage, WorkflowView } from "../../src/contracts";

function plan(config: object) {
  return {
    nodes: [
      { id: "start", title: "Proof start", kind: "trigger", config },
      {
        id: "proof",
        kind: "human",
        config: { question: "Check this proof?", choices: [{ id: "yes", label: "Ready" }] },
      },
      { id: "done", kind: "end", config: { result: "ready" } },
    ],
    edges: [
      { from: "start", to: "proof" },
      { from: "proof", port: "yes", to: "done" },
    ],
  };
}

test("changing a manual start to a time never starts work and a stale Run dialog cannot start another version", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Print studio");
  const call = (op: string, input: object) => app.call(op, input, ws);
  const { id } = (await call("workflows.save", {
    title: "Check proofs",
    definition: plan({ on: "manual" }),
  })) as { id: string };
  const read = async () => (await call("workflows.get", { id })) as WorkflowView;
  const runs = async () => ((await call("workflows.runs", { workflow_id: id })) as WorkflowRunsPage).runs;
  await app.open(page, "/workflows/" + id, ws);
  await page.getByRole("group", { name: /^Proof start/ }).click();
  await page.getByRole("radio", { name: "A time", exact: true }).click();
  const skip = page.getByRole("checkbox", { name: "Skip if an earlier run is still open" });
  await expect(skip).toBeChecked();
  await expect
    .poll(async () => (await read()).definition.nodes?.[0]?.config)
    .toMatchObject({ on: "schedule", skip_if_running: true });
  await expect(page.getByRole("radiogroup", { name: "What sets it off" })).toHaveCount(1);
  await expect(page.getByRole("group", { name: "Ask for", exact: true })).toHaveCount(0);
  await skip.uncheck();
  await expect
    .poll(async () => (await read()).definition.nodes?.[0]?.config?.skip_if_running)
    .toBeUndefined();
  expect(await runs()).toHaveLength(0);
  await call("workflows.publish", { id });
  await page.reload();
  await page.getByRole("button", { name: "Run it", exact: true }).click();
  const review = page.getByRole("dialog", { name: "Run it now" });
  await expect(review.getByText(/The schedule stays the same/)).toBeVisible();
  await call("workflows.save", { id, definition: plan({ on: "manual" }) });
  await call("workflows.publish", { id });
  await review.getByRole("button", { name: "Run it", exact: true }).click();
  await expect(review.getByText("The workflow changed before it could start.")).toBeVisible();
  expect(await runs()).toHaveLength(0);
});

for (const hi of [false, true])
  test(
    "Run now uses the clock and leaves the next start intact " + (hi ? "Hindi mobile" : "English desktop"),
    async ({ page, app }, info) => {
      const ws = await app.workspace("Proof room");
      const { id } = (await app.call(
        "workflows.save",
        {
          title: "Review proofs",
          definition: plan({
            on: "schedule",
            schedule: { every: "1h", timezone: "Asia/Kolkata" },
            skip_if_running: true,
          }),
        },
        ws,
      )) as { id: string };
      await app.call("workflows.publish", { id }, ws);
      const next = async () => ((await app.call("workflows.get", { id }, ws)) as WorkflowView).next_at;
      const runs = async () =>
        ((await app.call("workflows.runs", { workflow_id: id }, ws)) as WorkflowRunsPage).runs;
      const upcoming = await next();
      if (hi) {
        await page.setViewportSize({ width: 390, height: 844 });
        await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", scheme: "dark" })),
        );
      }
      await app.open(page, "/workflows/" + id, ws);
      const text = hi ? "चलाएँ" : "Run it";
      await page.getByRole("button", { name: text, exact: true }).click();
      const review = page.getByRole("dialog", { name: hi ? "अभी चलाएँ" : "Run it now" });
      await expect(review.getByText(/Asia\/Kolkata/)).toBeVisible();
      await expect(review.getByRole("textbox")).toHaveCount(0);
      await expect(review).toBeInViewport();
      await page.screenshot({ path: info.outputPath("clock.png"), animations: "disabled" });
      if (hi)
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
      expect(await runs()).toHaveLength(0);
      await review.getByRole("button", { name: text, exact: true }).click();
      await expect.poll(async () => (await runs()).map((r) => r.state)).toEqual(["waiting"]);
      const run = (await app.call("workflows.run_get", { id: (await runs())[0]!.id }, ws)) as {
        input: { started_at: string; started_at_utc: string };
      };
      expect(run.input).toMatchObject({ timezone: "Asia/Kolkata", missed: 0 });
      expect(Date.parse(run.input.started_at)).toBe(Date.parse(run.input.started_at_utc));
      expect(await next()).toBe(upcoming);
    },
  );

test("a skipped time appears in history next to the earlier run", async ({ page, app }) => {
  const ws = await app.workspace("Print room");
  const { id } = (await app.call(
    "workflows.save",
    {
      title: "Proof check",
      definition: plan({
        on: "schedule",
        schedule: { at: new Date(Date.now() + 5000).toISOString() },
        skip_if_running: true,
      }),
    },
    ws,
  )) as { id: string };
  await app.call("workflows.publish", { id }, ws);
  await app.call("workflows.run", { id }, ws);
  await app.open(page, "/workflows/runs?workflow=" + id, ws);
  await page.getByText("Recently skipped times").click({ timeout: 12000 });
  await expect(page.getByText("An earlier run was still open.")).toBeVisible();
  expect(((await app.call("workflows.runs", { workflow_id: id }, ws)) as WorkflowRunsPage).runs).toHaveLength(
    1,
  );
});
