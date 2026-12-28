import type { Agent, SkillTeachingSession } from "../../src/contracts";
import { test, expect, KEYS } from "./fixtures";

test("a lesson survives a reload and cancelling discards its unassigned proposal", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Print samples");
  const agent = (await app.call("agents.create", { name: "Sample clerk" }, ws)) as Agent;
  const current = () =>
    app.call("skills.teaching_session", { id: agent.id }, ws) as Promise<SkillTeachingSession | null>;
  const steps = "Count the samples and seal the envelope.";
  app.ai.turns = [
    { when: steps, steps: [() => ({ text: "I have the two steps." })] },
    {
      when: "Propose a new skill",
      steps: [
        () => ({
          tool: {
            name: "skills.save",
            input: { name: "seal-samples", description: "Pack sample sheets", body: steps },
          },
        }),
        () => ({ text: "The proposal is ready." }),
      ],
    },
  ];
  await app.open(page, "/agents/" + agent.id + "?tab=may", ws);
  const start = page.getByRole("button", { name: "Learn a skill", exact: true });
  await start.click();
  const dialog = page.getByRole("dialog", { name: /Teach .*Sample clerk.* a skill/i });
  const box = dialog.getByRole("textbox", { name: /Message Sample clerk/ });
  await box.fill(steps);
  await box.press("Enter");
  await expect(dialog.getByText("I have the two steps.")).toBeVisible();
  const first = await current();
  expect(first?.id).toBeTruthy();
  await dialog.getByRole("button", { name: "Continue later" }).click();
  await page.reload();
  await page.getByRole("button", { name: "Resume teaching" }).click();
  expect((await current())?.id).toBe(first!.id);
  await expect(dialog.getByText(steps, { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Ask for a proposal" }).click();
  const review = dialog.getByRole("button", { name: "Review skill proposal" });
  await expect(review).toBeVisible();
  const id = (await current())?.proposal_id;
  expect(id).toBeTruthy();
  await review.click();
  const proposal = page.getByRole("dialog").filter({ hasText: "seal-samples" }).last();
  await expect(proposal).toContainText("Pack sample sheets");
  await page.keyboard.press("Escape");
  await dialog.getByRole("button", { name: "Cancel lesson" }).click();
  await page.getByRole("button", { name: "Cancel lesson", exact: true }).last().click();
  await expect(start).toBeVisible();
  expect(await current()).toBeNull();
  expect(await app.call("skills.list", {}, ws)).not.toContainEqual(
    expect.objectContaining({ id, state: "active" }),
  );
});
