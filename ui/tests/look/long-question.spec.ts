/**
 * Safety review six, finding 54: an "all of it" question names every item, up to a few hundred. On a
 * phone (390 wide) the list scrolls inside the card, so every line can be read and the buttons stay
 * on the screen. Seeds one question of 300 lines and photographs it.
 */
import { createHash, randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "../e2e/fixtures";

test("three hundred lines scroll inside the card at 390 wide", async ({ page, app }) => {
  const ws = await app.workspace("Long trash");
  const shown = [
    { label: "Everything in the trash", text: "300 items, 1.2 MB" },
    { label: "Put there", text: "Put there by you: 3 items" },
    ...[0, 1, 2].map((n) => ({ label: "Goes", text: `Accounts/ledger-${n}.txt, 20 bytes` })),
    { label: "Put there", text: "Put there by an agent (agt_tidy): 297 items" },
    ...Array.from({ length: 297 }, (_, n) => ({ label: "Goes", text: `tmp/scratch-${n}.txt, 1 byte` })),
  ];
  const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  const id = `apr_${randomUUID().replaceAll("-", "").slice(0, 20)}`;
  const now = Date.now();
  db.prepare(
    "INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,digest,state,expires_at,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,'pending',?,?,?)",
  ).run(
    id,
    ws,
    "files.empty_trash",
    "Empty the trash",
    "Empty the trash",
    "delete",
    "{}",
    JSON.stringify({ summary: "Empty the trash", shown }),
    "No standing permission covers this yet.",
    JSON.stringify({ kind: "agent", agent_id: "agt_tidy", run_id: "run_seed" }),
    createHash("sha256").update(id).digest("hex"),
    now + 86_400_000,
    now,
    now,
  );
  db.close();
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/approvals", ws);
  const list = page.locator("[data-scrolls]").first();
  await expect(list).toBeVisible();
  const box = await list.evaluate((e) => ({
    client: e.clientHeight,
    scroll: e.scrollHeight,
    width: e.scrollWidth,
    seen: e.clientWidth,
  }));
  expect(box.scroll).toBeGreaterThan(box.client);
  expect(box.width).toBeLessThanOrEqual(box.seen + 1);
  // The page itself is no wider than the phone.
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await expect(page.getByText("Accounts/ledger-0.txt, 20 bytes")).toBeVisible();
  await list.evaluate((e) => e.scrollTo(0, e.scrollHeight));
  await expect(page.getByText("tmp/scratch-296.txt, 1 byte")).toBeVisible();
  await page.screenshot({ path: "../test-results/look/long-question-390.png" });
});
