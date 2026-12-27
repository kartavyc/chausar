import type { Agent, Approval, Conversation, Entry, Policy, Run } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a limited file-writing permission covers a second draft and asks again at the cap", async ({
  app,
  page,
}, info) => {
  test.setTimeout(60000);
  const ws = await app.workspace("Local drafts");
  const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.name === "Chausar")!;
  await app.call("agents.update", { id: agent.id, autonomy: "suggest" }, ws);
  const chat = (await app.call("conversations.create", { title: "Drafting" }, ws)) as Conversation;
  const request = async (when: string, start: number, count: number) => {
    app.ai.turns.push({
      when,
      steps: [
        ...Array.from({ length: count }, (_, index) => () => ({
          tool: {
            name: "files.write",
            input: { path: "note" + (start + index) + ".txt", text: "Draft copy " + index },
          },
        })),
        () => ({ text: "Finished the series." }),
      ],
    });
    await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  };
  const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
  await request("Write my first draft", 0, 1);
  await expect.poll(async () => (await pending())[0]?.tool).toBe("files.write");
  const original = (await pending())[0]!;
  await app.open(page, "/approvals", ws);
  const card = page
    .getByRole("article")
    .filter({ has: page.getByRole("button", { name: "No", exact: true }) })
    .first();
  await card.getByRole("button", { name: "More", exact: true }).click();
  const once = page.getByRole("menuitem", { name: /Allow for one hour/ });
  await expect(once).toContainText("up to 10 more");
  await expect(once).toContainText("any file in this workspace");
  expect(await app.call("permissions.list", {}, ws)).toEqual([]);
  await page.screenshot({ path: info.outputPath("hour.png") });
  const start = Date.now();
  await once.click();
  const policies = async () => (await app.call("permissions.list", {}, ws)) as Policy[];
  await expect.poll(async () => (await policies()).length).toBe(1);
  const [saved] = await policies();
  expect(saved!.scope.agent_ids).toEqual([agent.id]);
  expect(saved!.scope.tools).toEqual(["files.write"]);
  expect(saved!.limits.count_per_day).toBe(10);
  expect(saved!.limits.expires_at!).toBeGreaterThanOrEqual(start + 3600000 - 500);
  expect(saved!.limits.expires_at!).toBeLessThanOrEqual(Date.now() + 3600000 + 500);
  await expect.poll(async () => (await pending()).length).toBe(0);
  await request("Make a run of text drafts", 1, 11);
  await expect
    .poll(async () => (await pending()).find((a) => a.id !== original.id)?.input, { timeout: 24000 })
    .toMatchObject({ path: "note11.txt" });
  await page.reload();
  await card.getByRole("button", { name: "No", exact: true }).click();
  await expect.poll(pending).toEqual([]);
  expect((await policies()).length).toBe(1);
});

test("two pending approvals share ten file saves and one host clock", async ({ app, page }) => {
  test.setTimeout(60000);
  const ws = await app.workspace("Briefs");
  const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.name === "Chausar")!;
  await app.call("agents.update", { id: agent.id, autonomy: "suggest" }, ws);
  const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
  const send = async (when: string, stem: string, n: number) => {
    const chat = (await app.call("conversations.create", { title: when }, ws)) as Conversation;
    app.ai.turns.push({
      when,
      steps: [
        ...Array.from({ length: n }, (_, i) => () => ({
          tool: { name: "files.write", input: { path: stem + i + ".txt", text: "Local text" } },
        })),
        () => ({ text: "Finished." }),
      ],
    });
    await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
    return chat.id;
  };
  // Use a full prompt because the stand-in also sees filenames in approval results.
  const chat = await send("Save two meeting briefs", "Brief", 2);
  const run = async () => ((await app.call("runs.list", { conversation_id: chat }, ws)) as Run[])[0];
  const briefFiles = async () =>
    ((await app.call("files.list", {}, ws)) as Entry[])
      .map((entry) => entry.name)
      .filter((name) => /^Brief\d+\.txt$/.test(name))
      .sort();
  await expect.poll(async () => (await pending()).length, { timeout: 15000 }).toBe(2);
  await expect.poll(run).toMatchObject({ state: "waiting" });
  const { turn } = (await run())!;
  const requests = await pending();
  const first = requests.find((a) => a.summary === "Write Brief1.txt")!;
  const second = requests.find((a) => a.summary === "Write Brief0.txt")!;
  const allow = (a: Approval) => ({ id: a.id, seen: a.facts.bound, approve: true, remember: "file_hour" });
  // A client cannot supply its own deadline, limits or replacement contents.
  await expect(
    app.call("approvals.answer", { ...allow(first), limits: { count_per_day: 99 } }, ws),
  ).rejects.toThrow();
  expect(await app.call("permissions.list", {}, ws)).toEqual([]);
  expect(await pending()).toHaveLength(2);
  expect(await briefFiles()).toEqual([]);
  await page.clock.setFixedTime(new Date(Date.now() + 1200000));
  await app.open(page, "/approvals", ws);
  const start = Date.now();
  const card = page.getByRole("article", { name: first.summary, exact: true });
  await card.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /Allow for one hour/ }).click();
  await expect.poll(async () => (await pending()).length).toBe(1);
  const policies = async () => (await app.call("permissions.list", {}, ws)) as Policy[];
  const original = await policies();
  expect(original).toHaveLength(1);
  expect(original[0]!.limits.expires_at!).toBeGreaterThanOrEqual(start + 3600000 - 500);
  expect(original[0]!.limits.expires_at!).toBeLessThanOrEqual(Date.now() + 3600000 + 500);
  // Let the agent process the first decision before reviewing the other pending write.
  await expect.poll(run).toMatchObject({ state: "waiting", turn: turn + 1 });
  expect(await briefFiles()).toEqual(["Brief1.txt"]);
  expect(await pending()).toEqual([second]);
  await app.call("approvals.answer", allow(second), ws);
  await expect.poll(() => app.call("approvals.get", { id: second.id }, ws)).toMatchObject({ state: "done" });
  expect(await briefFiles()).toEqual(["Brief0.txt", "Brief1.txt"]);
  expect(await policies()).toEqual(original);
  await send("Prepare a batch of sample pages", "Copy", 11);
  await expect
    .poll(async () => (await pending())[0]?.input, { timeout: 24000 })
    .toMatchObject({ path: "Copy10.txt" });
  expect(await policies()).toEqual(original);
});
