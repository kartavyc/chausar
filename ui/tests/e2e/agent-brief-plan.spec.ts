import type { Agent, Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a short opening plan updates in place and never turns off required approval", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Cedar Supplies");
  const agent = (await app.call("agents.create", { name: "Anika" }, ws)) as Agent;
  const address = "/agents/" + agent.id;
  await app.open(page, address, ws);
  const requirement = page.getByRole("switch", { name: /Show its plan and wait/ });
  const brief = page.getByRole("switch", { name: /Start longer work with a short plan/ });
  await expect(brief).not.toBeChecked();
  await brief.press("Space");
  await expect(brief).toBeChecked();
  await expect(requirement).not.toBeChecked();
  await page.reload();
  await expect(brief).toBeChecked();
  await brief.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("plan-setting.png") });
  const prompt = "Prepare a list of deliveries from my notes";
  const end = "The delivery list is ready for review.";
  const one = "Check the delivery notes";
  const two = "Group the deliveries by day";
  const plan = (complete: boolean) => ({
    tool: {
      name: "runs.plan",
      input: {
        steps: [
          { text: one, state: complete ? "done" : "active" },
          { text: two, state: complete ? "done" : "pending" },
        ],
      },
    },
  });
  app.ai.asked = [];
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => plan(false),
      () => ({ tool: { name: "files.list", input: {} } }),
      () => plan(true),
      () => ({ text: end }),
    ],
  });
  const room = (await app.call("conversations.create", { agent_ids: [agent.id] }, ws)) as Conversation;
  await app.open(page, "/chat/" + room.id, ws);
  const text = page.locator("textarea[data-message]").last();
  await text.fill(prompt);
  await text.press("Enter");
  await expect(page.getByText(end, { exact: true })).toBeVisible();
  expect(JSON.stringify(app.ai.asked)).toContain("Start longer jobs with a short plan.");
  const preview = page.getByRole("article").filter({ hasText: end });
  await expect(preview.getByText(one, { exact: false })).toHaveCount(1);
  await expect(preview.getByText(two, { exact: false })).toHaveCount(1);
  await expect(preview.getByText("All 2 steps done")).toBeVisible();
  await expect(page.getByText("Start with this plan?")).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await expect(preview.getByText("All 2 steps done")).toBeVisible();
  await page.screenshot({ path: info.outputPath("plan-card.png") });
  await app.open(page, address, ws);
  await requirement.click();
  await expect(requirement).toBeChecked();
  await expect(brief).toBeDisabled();
  await expect(brief).toBeChecked();
  await expect(page.getByText(/Waiting for your approval takes priority/)).toBeVisible();
  await page.reload();
  await expect(brief).toBeDisabled();
  await expect(brief).toBeChecked();
  await expect(requirement).toBeChecked();
  await brief.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("strict-plan.png") });
  expect(await app.call("agents.get", { id: agent.id }, ws)).toMatchObject({
    brief_plan: true,
    plan_first: true,
  });
});
