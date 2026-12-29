import type { Input, OpName, Output, WorkflowDefinition } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a verified save points to the actual cards and lets the owner inspect the price without running", async ({
  app,
  page,
}, info) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Sample press", { fal: true });
  const call = <N extends OpName>(op: N, input: Input<N>) => app.call(op, input, ws) as Promise<Output<N>>;
  const definition = (changed: boolean): WorkflowDefinition => ({
    nodes: [
      {
        id: "start",
        kind: "trigger",
        title: "New issue",
        config: { on: "manual" },
        position: { x: 0, y: 0 },
      },
      {
        id: "cover",
        kind: "media",
        title: changed ? "Draw tea fields" : "Draw a cover",
        position: { x: 300, y: 0 },
        config: {
          tool: "content.generate",
          input: {
            kind: "image",
            provider: "fal",
            prompt: changed ? "Tea fields" : "Hills",
            confirm_cost: true,
          },
        },
      },
      {
        id: "end",
        kind: "end",
        title: changed ? "Review the cover" : "Finish",
        position: { x: 600, y: 0 },
        config: { result: "Ready" },
      },
    ],
    edges: [
      { from: "start", to: "cover" },
      { from: "cover", to: "end" },
    ],
  });
  const { id, revision } = await call("workflows.save", {
    title: "Prepare the magazine",
    definition: definition(false),
  });
  const lead = await call("agents.lead", {});
  await call("permissions.save", {
    policy: {
      title: "Edit the example",
      rule: "allow",
      scope: { tools: ["workflows.save"], agent_ids: [lead.id] },
    },
  });
  await page.setViewportSize({ width: 1550, height: 940 });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await app.open(page, `/workflows/${id}`, ws);
  const pointer = page.locator("[data-workflow-cursor]");
  await expect(pointer).toBeAttached();
  await expect(pointer).toBeHidden();
  const prompt = "Update the sample cover and final step.";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "workflows.save", input: { id, revision, definition: definition(true) } } }),
      () => ({ text: "Saved both steps." }),
    ],
  });
  // Freeze the real animation as soon as it arrives so timing assertions do not depend on machine speed.
  const motion = page.waitForFunction(
    () => {
      const cursor = document.querySelector("[data-workflow-cursor]");
      if (!cursor?.getAnimations().length) return false;
      for (const animation of cursor.getAnimations({ subtree: true })) animation.pause();
      return true;
    },
    undefined,
    { timeout: 20_000 },
  );
  const { run_id } = await call("agents.ask", {
    agent_id: lead.id,
    prompt,
    tools: ["workflows.save"],
    background: true,
  });
  await motion;
  await expect
    .poll(() => call("runs.get", { id: run_id }), { timeout: 15_000 })
    .toMatchObject({ state: "done" });
  const main = page.getByRole("main");
  await expect(
    main.getByRole("status").filter({ hasText: "An agent updated Draw tea fields, Review the cover." }),
  ).toBeVisible();
  for (const [index, step] of ["cover", "end"].entries()) {
    await pointer.evaluate((el, i) => {
      for (const animation of el.getAnimations({ subtree: true })) {
        animation.currentTime = (Number(animation.effect!.getComputedTiming().endTime) * (i + 0.7)) / 2;
      }
    }, index);
    await expect(pointer).toBeVisible();
    const tip = await pointer.boundingBox();
    const card = await page.locator(`[data-workflow-step="${step}"]`).boundingBox();
    expect(tip!.x).toBeGreaterThan(card!.x);
    expect(tip!.x).toBeLessThan(card!.x + card!.width);
    expect(tip!.y).toBeGreaterThan(card!.y);
    expect(tip!.y).toBeLessThan(card!.y + card!.height);
    if (!index) await page.screenshot({ path: info.outputPath("agent-save.png") });
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(pointer).toBeHidden();
  await main.getByRole("button", { name: "Review changes", exact: true }).press("Enter");
  await expect(page.getByRole("dialog").getByRole("region", { name: "Media costs" })).toContainText(
    "About $0.01",
  );
  const row = page
    .getByRole("dialog")
    .getByRole("listitem")
    .filter({ hasText: "Renamed Draw a cover to Draw tea fields" });
  await row.getByRole("button", { name: "Details" }).press("Enter");
  await expect(row).toContainText("Hills");
  await expect(row).toContainText("Tea fields");
  await row.getByRole("button", { name: "Show" }).press("Enter");
  await expect(main.getByRole("textbox", { name: "Name of the step" })).toHaveValue("Draw tea fields");
  await main.getByRole("button", { name: "Check workflow", exact: true }).click();
  const costs = main.getByRole("region", { name: "Media costs" });
  await expect(costs).toContainText("About $0.01, from the published price list");
  await expect(costs).toContainText("You are asked to approve before it is sent.");
  await expect(costs).toContainText("fal is not connected");
  await page.screenshot({ path: info.outputPath("media-prices.png") });
  expect(await call("workflows.get", { id })).toMatchObject({ revision: revision + 1, state: "draft" });
  expect(await call("workflows.runs", { workflow_id: id })).toMatchObject({ runs: [] });
  expect(await call("content.generations", {})).toEqual([]);
});
