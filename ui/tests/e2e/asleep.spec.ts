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
