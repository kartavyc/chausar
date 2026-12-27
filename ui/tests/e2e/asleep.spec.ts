import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

// After an update, or when a backup is brought back, a business is asleep until the owner looks. Somebody
// who writes to it then must be told, on the page they are on, and what they wrote goes on afterwards.
test("a sleeping business says so on every page and answers once it is switched on", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Mehta Homes");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  db.exec("PRAGMA busy_timeout = 5000");
  db.prepare("INSERT INTO holds(workspace_id,why,since) VALUES(?,?,?)").run(ws, "put_back", Date.now());
  db.close();
  await app.open(page, "/", ws);
  const notice = page.getByRole("status").filter({ hasText: "Mehta Homes is asleep" });
  await expect(notice).toBeVisible();

  await page.getByRole("textbox").first().fill("Hi, what model is this?");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/chat\/.+/);
  await expect(notice).toBeVisible();
  await expect(page.getByText(/starts when this business is switched on/)).toBeVisible();
  await expect(page.getByText(/will start in a moment/)).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("asleep.png") });
  const chat = page.url();

  await notice.getByRole("button", { name: "Look and switch on" }).click();
  await expect(page).toHaveURL(/\/settings\/data/);
  await page.getByRole("button", { name: "Switch it on" }).click();
  await expect(page.getByRole("heading", { name: "Mehta Homes is asleep" })).toBeHidden();
  await page.goto(chat);
  await expect(page.getByText(/starts when this business is switched on/)).toHaveCount(0, {
    timeout: 20_000,
  });
  await expect(notice).toBeHidden();
  // It began by itself: nobody wrote again.
  const id = chat.split("/chat/")[1]!.split(/[?#]/)[0]!;
  await expect
    .poll(
      async () =>
        ((await app.call("runs.list", { conversation_id: id }, ws)) as { items?: { state: string }[] })
          .items?.[0]?.state ?? "none",
      { timeout: 20_000 },
    )
    .not.toBe("queued");
});
test("a paused Home keeps the chosen agent and does not offer suggestions or start work", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Paused studio");
  const agent = (await app.call("agents.create", { name: "Aruna" }, ws)) as { id: string };
  await app.call("briefings.primary_save", { agent_id: agent.id, daily: 3, expected: 0 }, ws);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 5000");
    db.prepare("INSERT INTO holds(workspace_id,why,since) VALUES(?,?,?)").run(ws, "put_back", Date.now());
  } finally {
    db.close();
  }
  await app.open(page, "/", ws);
  await expect(page.getByText(/Paused studio is asleep/)).toBeVisible();
  const picker = page.getByRole("button", { name: /Primary agent · Aruna.*Primary agent and daily updates/ });
  await expect(picker).toBeDisabled();
  await expect(page.getByRole("region", { name: "Daily updates" })).toHaveCount(0);
  const box = page.locator("textarea[data-message]");
  await box.fill("Keep this for after the review");
  await box.press("Enter");
  await expect(page).toHaveURL(/\/chat\/.+/);
  await expect(page.getByText(/starts when this business is switched on/)).toBeVisible();
  const id = page.url().split("/chat/")[1]!.split(/[?#]/)[0]!;
  expect(await app.call("conversations.get", { id }, ws)).toMatchObject({ agent_ids: [agent.id] });
  expect(app.ai.turns).toHaveLength(0);
});
