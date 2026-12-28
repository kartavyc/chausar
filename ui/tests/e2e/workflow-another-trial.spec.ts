import { expect, test } from "./fixtures";
import type { WorkflowRunsPage, WorkflowRunView, WorkflowView } from "../../src/contracts";

const plan = (label = "Places") => ({
  inputs: [
    { id: "count", label, kind: "integer", required: true },
    { id: "person", label: "Customer", required: true },
    { id: "items", label: "Materials", kind: "list" },
  ],
  nodes: [
    { id: "start", kind: "trigger", config: { on: "manual" } },
    { id: "end", kind: "end", config: { result: "{{ trigger.count * 2 }}" } },
  ],
  edges: [{ from: "start", to: "end" }],
});

for (const hindi of [false, true])
  test(
    "a changed form starts a separate trial with no old results " + (hindi ? "Hindi" : "desktop"),
    async ({ page, app }, info) => {
      if (hindi) {
        await page.setViewportSize({ width: 375, height: 736 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
        );
      }
      const ws = await app.workspace("Workshops");
      const call = (op: string, input: object) => app.call(op, input, ws);
      const { id } = (await call("workflows.save", { title: "Prepare class sets", definition: plan() })) as {
        id: string;
      };
      await call("workflows.publish", { id });
      const original = (await call("workflows.run", {
        id,
        input: {
          count: 4,
          person: "Earlier person",
          items: ["Old private list"],
          extra: "Private trigger detail",
        },
      })) as { id: string };
      const read = async (id: string) => (await call("workflows.run_get", { id })) as WorkflowRunView;
      const all = async () =>
        ((await call("workflows.runs", { workflow_id: id, trials: true })) as WorkflowRunsPage).runs;
      await expect.poll(async () => (await read(original.id)).state).toBe("done");
      // An unpublished edit must not replace the form the owner is testing.
      await call("workflows.save", { id, definition: plan("Seats in draft") });
      await app.open(page, "/workflows/runs/" + original.id, ws);
      await page
        .getByRole("button", { name: hindi ? "अलग जानकारी डालकर आज़माएँ" : "Try different inputs" })
        .click();
      const dialog = page.getByRole("dialog");
      await expect(dialog.getByText(hindi ? "प्रकाशित संस्करण 1" : "Published version 1")).toBeVisible();
      await expect(dialog.getByLabel("Places")).toHaveValue("4");
      await expect(dialog.getByLabel("Customer")).toHaveValue("");
      await expect(dialog.getByLabel(/Materials/)).toHaveValue("");
      await dialog.getByLabel("Places").fill("7");
      const start = dialog.getByRole("button", { name: hindi ? "परीक्षण शुरू करें" : "Start trial" });
      await start.click();
      await expect(dialog.getByRole("alert")).toContainText("Customer");
      await dialog.getByLabel("Customer").fill("New example");
      await expect(dialog.getByRole("alert")).toHaveCount(0);
      expect(await all()).toHaveLength(1);
      await page.screenshot({ path: info.outputPath("trial.png") });
      await start.click();
      await expect.poll(async () => (await all()).length).toBe(2);
      const row = (await all()).find((r) => r.id !== original.id)!;
      await expect.poll(async () => (await read(row.id)).state).toBe("done");
      const other = await read(row.id);
      expect(other.mode).toBe("dry");
      expect(other.version).toBe(1);
      expect(other.input).toMatchObject({ count: 7, person: "New example" });
      expect(JSON.stringify(other.input)).not.toMatch(
        /Earlier person|Private trigger detail|Old private list/,
      );
      expect(other.options.from_run).toBeFalsy();
      expect((await read(original.id)).input).toMatchObject({ count: 4, person: "Earlier person" });
      expect((await read(original.id)).mode).toBe("live");
      await expect(dialog).toHaveCount(0);
    },
  );

test("a newly published form never receives answers from an older review", async ({ page, app }) => {
  const ws = await app.workspace("Proof desk");
  const call = (op: string, input: object) => app.call(op, input, ws);
  const { id } = (await call("workflows.save", { title: "Class sets", definition: plan() })) as {
    id: string;
  };
  await call("workflows.publish", { id });
  const r = (await call("workflows.run", { id, input: { count: 5, person: "Earlier person" } })) as {
    id: string;
  };
  await app.open(page, "/workflows/runs/" + r.id, ws);
  const open = page.getByRole("button", { name: "Try different inputs" });
  const reviewed = (await call("workflows.get", { id })) as WorkflowView;
  await open.click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Customer").fill("Edited example");
  await call("workflows.save", { id, definition: plan("Changed meaning") });
  await call("workflows.publish", { id });
  const start = dialog.getByRole("button", { name: "Start trial" });
  // A publication can arrive between checking the button and pressing it.
  // Exercise the stale submission itself as well as the UI's response to the event.
  await expect(
    call("workflows.run", {
      id,
      version: reviewed.shown_version,
      expected_hash: reviewed.hash,
      trigger_node: "start",
      input: { count: 5, person: "Edited example" },
      dry_run: true,
    }),
  ).rejects.toThrow(/workflow changed/i);
  await expect(start).toBeDisabled();
  await expect(dialog.getByText(/The workflow changed/)).toBeVisible();
  await expect(dialog.getByLabel("Customer")).toHaveValue("Edited example");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await open.click();
  await expect(dialog.getByLabel("Changed meaning")).toHaveValue("");
  await expect(dialog.getByText("The earlier run used a different version.")).toBeVisible();
  expect(
    ((await call("workflows.runs", { workflow_id: id, trials: true })) as WorkflowRunsPage).runs,
  ).toHaveLength(1);
});
