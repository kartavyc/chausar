import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

type Message = { id: string; run_id?: string | null; sender: { kind: string } };

test("an edited message shows what it said before, and work stopped at a limit can carry on", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Champak Sweets");
  const c = (await app.call("conversations.create", {}, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: c.id, text: "Make forty boxes of ladoo" }, ws);
  let said: Message[] = [];
  await expect
    .poll(async () => {
      said = (await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[];
      return said.some((m) => m.run_id);
    })
    .toBe(true);
  const mine = said.find((m) => m.sender.kind === "owner");
  await app.call("messages.edit", { id: mine?.id, text: "Make fifty boxes of ladoo" }, ws);

  await app.open(page, `/chat/${c.id}`, ws);
  await page.getByRole("button", { name: "Edited" }).click();
  const before = page.getByRole("dialog", { name: "Before it was edited" });
  await expect(before.getByText("Make forty boxes of ladoo")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Edited" })).toBeFocused();

  // Stopped at its limit: the run panel says so and lets it go on with more.
  const run = said.find((m) => m.run_id)?.run_id ?? "";
  await expect
    .poll(async () => ((await app.call("runs.get", { id: run }, ws)) as { ended_at?: number }).ended_at)
    .toBeTruthy();
  const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare("UPDATE runs SET state='over_budget' WHERE id=?").run(run);
  db.close();
  await page.goto(`${app.url}/chat/${c.id}?panel=run:${run}`);
  await expect(page.getByText(/It stopped at a limit/)).toBeVisible();
  await page.getByLabel("Turns").fill("20");
  await page.getByLabel("Anything it should know before it goes on").fill("Fifty, not forty");
  await page.getByRole("button", { name: "Carry on" }).click();
  await expect
    .poll(async () => ((await app.call("runs.get", { id: run }, ws)) as { state: string }).state)
    .not.toBe("over_budget");
});
