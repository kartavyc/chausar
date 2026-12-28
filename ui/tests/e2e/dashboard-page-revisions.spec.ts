import type { Comment, Conversation, Dashboard, PageRoutineList } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("the page maker retries a failed draft and the owner publishes only the reviewed title", async ({
  fresh: app,
  page,
}) => {
  test.setTimeout(60_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const providers = (await app.call("providers.list", {})) as {
    connected: boolean;
    id: string;
    base_url?: string;
  }[];
  expect(providers.filter((p) => p.connected)).toMatchObject([{ id: "openai", base_url: app.ai.url }]);
  const ws = await app.workspace("Sample bakery");
  const call = <T>(op: string, input: unknown = {}) => app.call(op, input, ws) as Promise<T>;
  const chat = await call<Conversation>("conversations.create", { title: "Morning shift" });
  const initial = "Make a bakery page. Private reminder for the chat only.";
  const prompt = "Suggest a revision of one dashboard page";
  let count = 0;
  const first = Promise.withResolvers<void>();
  app.ai.turns.push(
    {
      when: initial,
      steps: [
        () => ({
          tool: {
            name: "dashboards.save",
            input: {
              title: "Bakery week",
              pages: [
                {
                  title: "Plan",
                  widgets: [
                    { kind: "text", title: "Oven", options: { text: "Heat at six." } },
                    { kind: "text", title: "Till", options: { text: "Keep the spare key upstairs." } },
                  ],
                },
              ],
            },
          },
        }),
        () => ({ text: "The bakery page is saved." }),
      ],
    },
    {
      when: prompt,
      steps: [
        async () => {
          count++;
          if (count === 1) {
            await first.promise;
            return { text: JSON.stringify({ changes: [] }) };
          }
          return {
            text: JSON.stringify({
              changes: [
                { card: 1, field: "title", value: "Ovens" },
                { card: 0, field: "add_note", value: "Check both ovens." },
                { card: 2, field: "title", value: "Out of scope" },
              ],
            }),
          };
        },
      ],
    },
  );
  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill(initial);
  await box.press("Enter");
  await expect(page.getByRole("log")).toContainText("The bakery page is saved.", { timeout: 15_000 });
  const [board] = await call<Dashboard[]>("dashboards.list");
  const id = board!.id;
  const read = () => call<Dashboard>("dashboards.get", { id });
  const comments = () => call<Comment[]>("dashboards.comments", { id });
  const before = await read();
  expect(await call<PageRoutineList[]>("dashboards.page_routines", { id })).toMatchObject([
    {
      page: before.pages[0]!.id,
      origin: { agent_id: chat.agent_ids[0], conversation_id: chat.id },
    },
  ]);
  app.ai.asked = [];
  await page.goto(app.url + "/dashboards/" + id);
  const dialog = page.getByRole("dialog");
  const click = (name: string) => dialog.getByRole("button", { name, exact: true }).click();
  const discussion = async () => {
    await page.getByRole("button", { name: "About Oven", exact: true }).click();
    await page.getByRole("menuitem", { name: "Comments" }).click();
  };
  await discussion();
  await dialog.getByLabel("Add a comment").fill("We have two ovens.");
  await click("Comment");
  await click("Ask the original agent");
  await dialog.getByLabel("What should change?").fill("Use a plural");
  await click("Review request");
  await dialog.getByText("Exact request and selected data").click();
  const exact = dialog.locator("pre");
  await expect(exact).toContainText(prompt);
  await expect(exact).toContainText("We have two ovens.");
  await expect(exact).toContainText("Use a plural");
  for (const hidden of ["Heat at six.", "Till", "spare key", "Private reminder"])
    await expect(exact).not.toContainText(hidden);
  expect(count).toBe(0);
  await click("Request draft");
  await expect(dialog).toContainText("working on a draft");
  await page.reload();
  await discussion();
  await expect(dialog).toContainText("working on a draft");
  first.resolve();
  await expect(dialog).toContainText("The agent could not make a draft.", { timeout: 15_000 });
  const failed = (await comments())[0]!;
  expect(failed.request).toMatchObject({ agent_id: chat.agent_ids[0], state: "failed" });
  expect(failed.draft).toBeFalsy();
  expect((await read()).version).toBe(1);
  await click("Ask the original agent again");
  await expect(dialog.getByLabel("What should change?")).toHaveValue("Use a plural");
  await click("Review request");
  expect(count).toBe(1);
  await click("Request draft");
  await expect(dialog.getByRole("button", { name: "Review draft" })).toBeVisible({ timeout: 15_000 });
  const ready = (await comments())[0]!;
  expect(ready.request?.id).not.toBe(failed.request?.id);
  expect(ready.request).toMatchObject({ agent_id: chat.agent_ids[0], state: "ready", left_out: 1 });
  expect(count).toBe(2);
  const turns = app.ai.asked.filter((body) => JSON.stringify(body.input).includes(prompt));
  expect(turns).toHaveLength(2);
  for (const body of turns) {
    expect(body.tools ?? []).toHaveLength(0);
    const input = JSON.stringify(body.input);
    expect(input).toContain("We have two ovens.");
    for (const hidden of ["Heat at six.", "Till", "spare key", "Private reminder", id])
      expect(input).not.toContain(hidden);
  }
  await click("Review draft");
  await expect(dialog).toContainText("One suggestion could not be used.");
  await expect(dialog).toContainText("Check both ovens.");
  await expect(dialog).not.toContainText("Out of scope");
  await dialog.getByRole("checkbox", { name: "Title · Oven", exact: true }).click();
  await click("Save draft (1)");
  await expect.poll(async () => (await comments())[0]?.draft).not.toBe(ready.draft);
  await click("Review draft");
  await expect(dialog).toContainText("Ovens");
  await expect(dialog).not.toContainText("Check both ovens.");
  expect((await read()).pages).toEqual(before.pages);
  await click("Publish to dashboard");
  await expect(dialog).toContainText("No open comments");
  const after = await read();
  expect(after.version).toBe(2);
  expect(after.pages[0]!.widgets).toEqual([
    { ...before.pages[0]!.widgets![0], title: "Ovens" },
    before.pages[0]!.widgets![1],
  ]);
  expect((await comments())[0]).toMatchObject({ state: "resolved", published_version: 2 });
  expect(await call("receipts.list")).toEqual([]);
});
