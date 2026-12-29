import type { WorkflowView } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("the canvas jumps to a nested tool input and saves a prior step reference without losing siblings", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Tool inputs studio");
  const wrong = "{{ nodes.source.output.labels }}";
  const saved = (await app.call(
    "workflows.save",
    {
      title: "Review an agent's budget",
      definition: {
        nodes: [
          {
            id: "start",
            kind: "trigger",
            title: "Start request",
            config: { on: "manual" },
            position: { x: 0, y: 0 },
          },
          {
            id: "source",
            kind: "transform",
            title: "Prepare values",
            config: { value: { labels: ["sample"], count: 3 } },
            position: { x: 300, y: 0 },
          },
          {
            id: "target",
            kind: "tool",
            title: "Use reviewed limits",
            config: {
              tool: "agents.ask",
              input: { prompt: "Summarize the fixture", budget: { turns: wrong, seconds: 30 } },
            },
            position: { x: 600, y: 0 },
          },
        ],
        edges: [
          { from: "start", to: "source" },
          { from: "source", to: "target" },
        ],
      },
    },
    ws,
  )) as WorkflowView;
  expect(saved.problems).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ node: "target", field: "input.budget.turns", code: "wrong_type" }),
    ]),
  );
  await page.setViewportSize({ width: 1500, height: 900 });
  await app.open(page, `/workflows/${saved.id}`, ws);
  await page.getByRole("button", { name: "Check workflow", exact: true }).click();
  await page.getByRole("button", { name: /Use reviewed limits.*Fix this.*whole number/ }).click();

  await expect(page.getByRole("textbox", { name: "Name of the step" })).toHaveValue("Use reviewed limits");
  const budget = page.getByRole("group", { name: /Budget/ });
  const turns = budget.getByRole("textbox", { name: /Turns/ });
  await expect(turns).toBeFocused();
  await expect(turns).toHaveAttribute("aria-invalid", "true");
  await expect(turns.getByText("Labels")).toHaveAttribute("title", "nodes.source.output.labels");
  await expect(budget.getByRole("textbox", { name: /Seconds/ })).toHaveText("30");
  await budget
    .locator('[data-workflow-input="input.budget.turns"]')
    .getByRole("button", { name: "Insert a value" })
    .click();
  await page
    .getByRole("region", { name: "Prepare values" })
    .getByRole("button", { name: /^Count/ })
    .click();

  const get = () => app.call("workflows.get", { id: saved.id }, ws) as Promise<WorkflowView>;
  await expect
    .poll(async () => (await get()).definition.nodes?.find((n) => n.id === "target")?.config)
    .toMatchObject({
      input: {
        prompt: "Summarize the fixture",
        budget: {
          turns: "{{ nodes.source.output.count }}",
          seconds: 30,
        },
      },
    });
  await expect(turns).not.toHaveAttribute("aria-invalid");
  await expect(turns.getByText("Count")).toHaveAttribute("title", "nodes.source.output.count");
  await page.reload();
  const target = page.locator('[data-workflow-step="target"]');
  await target.click();
  await expect(turns).toHaveText("Count");

  const settings = page.locator('[data-workflow-input="input.budget"]');
  await expect(settings).not.toContainText(/Set to null|Edit as JSON or formula/);
  await settings.getByRole("button", { name: "Advanced options for Budget", exact: true }).press("Enter");
  await page.getByRole("menuitem", { name: "Edit as JSON or formula" }).press("Enter");
  const json = settings.getByRole("textbox", { name: /Budget/ });
  await expect(json).toBeFocused();
  await json.fill('{"seconds":');
  await expect(settings.getByRole("button", { name: "Apply input" })).toBeDisabled();
  await page.getByRole("complementary", { name: "Details" }).getByRole("button", { name: "Close" }).click();
  await target.click();
  await expect(json).toHaveValue('{"seconds":');
  await settings.getByRole("button", { name: "Discard JSON edits" }).click();
  await expect(turns).toHaveText("Count");
  await expect(budget.getByRole("textbox", { name: /Seconds/ })).toHaveText("30");
});
