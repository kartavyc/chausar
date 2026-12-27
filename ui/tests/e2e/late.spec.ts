import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

type Approval = { id: string; state: string };

/** Moves the time a request may be answered until. */
function answerableUntil(home: string, id: string, at: number) {
  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare("UPDATE approvals SET expires_at=? WHERE id=?").run(at, id);
  db.close();
}
async function ask(page: import("@playwright/test").Page, app: import("./fixtures").Stage, name: string) {
  const ws = await app.workspace(name, { gemini: true });
  await app.open(page, "/", ws);
  await page.getByRole("textbox").first().fill("Make an advert for the garlands");
  await page.keyboard.press("Enter");
  const card = page.getByRole("article", { name: /Generate a picture/ });
  await expect(card.getByText(/^Estimated .*0\.07/)).toBeVisible();
  await expect(card.getByRole("button", { name: "Approve order", exact: true })).toBeVisible();
  const [a] = (await app.call("approvals.list", {}, ws)) as Approval[];
  return { ws, card, id: a?.id ?? "" };
}

test("a request too old to answer says so on the card, and offers no answer", async ({ page, app }) => {
  const { card, id } = await ask(page, app, "Bela Flowers");
  answerableUntil(app.home, id, Date.now() - 60_000);
  await page.reload();
  await expect(card.getByText("Not answered in time")).toBeVisible();
  await expect(card.getByRole("button", { name: "Approve order", exact: true })).toHaveCount(0);
  await expect(card.getByRole("button", { name: "No", exact: true })).toHaveCount(0);
});

test("when this computer's clock is behind, the engine's refusal is said on the card", async ({
  page,
  app,
}) => {
  const { ws, card, id } = await ask(page, app, "Gulab Flowers");
  // Still open by this page's clock, already too old by the engine's.
  answerableUntil(app.home, id, Date.now() - 1000);
  await page.clock.install({ time: Date.now() - 3_600_000 });
  await page.reload();
  await card.getByRole("button", { name: "Approve order", exact: true }).click();
  await expect(card.getByText("Not answered in time")).toBeVisible();
  await expect(card.getByRole("button", { name: "Approve order", exact: true })).toHaveCount(0);
  // Not as an English message in a corner.
  await expect(page.getByText("This request is too old to answer.")).toHaveCount(0);
  const [a] = (await app.call("approvals.list", {}, ws)) as Approval[];
  expect(a?.state).toBe("expired");
});
