import { expect, test } from "./fixtures";

test("a workflow's question to the owner is on Home, counted once under the one heading", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Sitara Sweets");
  const node = (id: string, kind: string, config: object) => ({ id, kind, config });
  const w = (await app.call(
    "workflows.save",
    {
      title: "Festival order",
      definition: {
        nodes: [
          node("start", "trigger", { on: "manual" }),
          node("ask", "human", {
            question: "Send the festival order to Ravi?",
            choices: [{ id: "yes", label: "Send it" }],
          }),
          node("done", "end", { result: "ok" }),
        ],
        edges: [
          { from: "start", to: "ask" },
          { from: "ask", port: "yes", to: "done" },
        ],
      },
    },
    ws,
  )) as { id: string };
  await app.call("workflows.publish", { id: w.id }, ws);
  await app.call("workflows.run", { id: w.id, input: {} }, ws);
  await expect
    .poll(async () => ((await app.call("workflows.questions", {}, ws)) as unknown[]).length)
    .toBe(1);
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  await expect(main.getByRole("heading", { level: 2, name: "One thing needs you" })).toBeVisible();
  const question = main.getByText("Send the festival order to Ravi?");
  await expect(question).toBeVisible();
  await expect(main.getByText("Ways to start")).toHaveCount(0);
  await expect(main.getByRole("button", { name: "Ideas to start with" })).toBeVisible();
  const editor = main.locator("textarea[data-message]");
  expect((await question.boundingBox())!.y).toBeLessThan((await editor.boundingBox())!.y);
  await expect(main.getByText(/things need you|Nothing needs you/)).toHaveCount(0);
});
