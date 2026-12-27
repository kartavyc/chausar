import type { Conversation } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

function latest(app: Stage, role: "developer" | "user") {
  type Item = { role: string; content: { text: string }[] };
  const items = app.ai.asked?.at(-1)?.input as Item[] | undefined;
  return items?.findLast((item) => item.role === role)?.content[0]?.text ?? "";
}

test("the agent's own form and table examples produce one reviewed chat reply", async ({ app, page }) => {
  const ws = await app.workspace("Paper Studio");
  const chat = (await app.call("conversations.create", { title: "Workshop plan" }, ws)) as Conversation;
  const prompt = "Let me enter a workshop topic and choose between the Fern and Oak rooms.";
  const question = "What materials should I bring?";
  const answer = "Bring a stack of square paper.";
  app.ai.asked = [];
  app.ai.turns.push(
    {
      when: prompt,
      steps: [
        () => {
          // Return the exact examples the engine sent, so a schema mismatch breaks the real UI.
          const blocks = latest(app, "developer").match(/^```(?:form|table)\n[\s\S]*?^```$/gm);
          return { text: blocks?.join("\n\n") ?? "Missing examples" };
        },
      ],
    },
    { when: question, steps: [() => ({ text: answer })] },
  );

  await app.open(page, "/chat/" + chat.id, ws);
  const draft = page.locator("textarea[data-message]");
  await draft.fill(prompt);
  await draft.press("Enter");
  await expect.poll(() => app.ai.asked?.length).toBe(1);
  const guide = latest(app, "developer");
  expect(guide).toContain("```form\n");
  expect(guide).toContain("```table\n");
  expect(guide).toContain("prefer view.show");
  expect(guide).toContain("No sensitive fields");
  expect(guide).toContain("choose when to send");

  await page.getByLabel("Topic", { exact: true }).fill("Paper folding");
  const rooms = page.getByRole("table", { name: "Rooms" });
  await rooms.getByRole("row").filter({ hasText: "Oak" }).getByRole("checkbox").click();
  await expect(draft).toHaveValue("");
  await page.getByRole("button", { name: "Quote answers in draft" }).click();
  await page.getByRole("button", { name: "Quote rows in draft" }).click();
  const form = "> Workshop\n> Topic: Paper folding";
  const table = "> Rooms\n> Room\n> Oak";
  const reviewed = await draft.inputValue();
  expect(reviewed.trim().split(/\n{2,}/)).toEqual([form, table]);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  expect(app.ai.asked).toHaveLength(1);

  await draft.fill(reviewed + question);
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(
    page.getByRole("log", { name: "Conversation" }).getByText(answer, { exact: true }),
  ).toBeVisible();
  expect(app.ai.asked).toHaveLength(2);
  const next = latest(app, "user");
  for (const quote of [form, table]) {
    expect(next).toContain('<outside source="quoted text">\n' + quote + "\n</outside>");
  }
  expect(next.split("</outside>").at(-1)?.trim()).toBe(question);
});

test("agents.ask omits chat examples even with the usual tools", async ({ app }) => {
  const ws = await app.workspace("Paper Studio");
  app.ai.asked = [];
  await app.call("agents.ask", { prompt: "Suggest a workshop title.", tools: ["*"] }, ws);
  const guide = latest(app, "developer");
  expect(guide).toContain("prefer view.show");
  expect(guide).not.toMatch(/^```(?:form|table)$/m);
});
