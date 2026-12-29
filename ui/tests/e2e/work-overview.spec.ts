import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Task, TaskState } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function make(app: Stage, ws: string, title: string, state: TaskState = "todo", prior?: string) {
  const t = (await app.call("tasks.create", { title, depends_on: prior ? [prior] : [] }, ws)) as Task;
  const move = (event: string, extra: object = {}) =>
    app.call("tasks.update", { id: t.id, event, ...extra }, ws);
  if (state === "done")
    await move("finish", { evidence: [{ kind: "note", text: "Client review is pending." }] });
  if (state === "cancelled") await move("cancel");
  if (["working", "failed", "stuck"].includes(state)) await move("start");
  if (state === "failed") await move("fail", { problem: "Need the revised brief" });
  if (state === "stuck") await move("stick", { problem: "Need final sign-off" });
  return t.id;
}

test("see exactly what finished, inspect the evidence and open the blocker", async ({ app, page }, info) => {
  const personal = await app.workspace("Separate desk");
  await make(app, personal, "Personal purchase", "done");
  const ws = await app.workspace("Studio");
  const jobs = [
    await make(app, ws, "Cut the interview reel", "done"),
    await make(app, ws, "Prepare a quote", "done"),
    await make(app, ws, "Edit the cover photo", "done"),
    await make(app, ws, "Book a review", "done"),
  ];
  await make(app, ws, "Dropped idea", "cancelled");
  const working = await make(app, ws, "Review the brief", "working");
  await make(app, ws, "Check details", "waiting", working);
  await make(app, ws, "Send an estimate", "stuck");
  await make(app, ws, "Prepare a budget", "failed");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const finish = db.prepare("UPDATE tasks SET created_at=?, ended_at=? WHERE id=?");
    jobs.forEach((id, i) => {
      const ended = Date.now() - [1, 2, 4, 9][i]! * 86400000;
      finish.run(ended - [3, 5, 11, 4][i]! * 3600000, ended, id);
    });
  } finally {
    db.close();
  }
  await app.open(page, "/work", ws);
  const area = page.getByRole("region", { name: "Task overview" });
  const stat = (name: string) => area.getByRole("button", { name, exact: true });
  const modal = page.getByRole("dialog");
  await expect(stat("Marked done 3")).toBeVisible();
  await expect(stat("Previous 7 days 1")).toBeVisible();
  await expect(stat("Typical time 5 h")).toBeVisible();
  await expect(stat("Waiting 1")).toBeVisible();
  await expect(stat("Working 1")).toBeVisible();
  await expect(stat("Blocked 2")).toBeVisible();
  await page.screenshot({ path: info.outputPath("board.png"), animations: "disabled" });
  await stat("Marked done 3").click();
  await expect(modal).toContainText("does not confirm customer acceptance");
  await expect(modal).toContainText("Cut the interview reel");
  await expect(modal).not.toContainText(/Dropped idea|Personal purchase|Book a review/);
  await expect(modal).toContainText("1 piece of evidence");
  await page.screenshot({ path: info.outputPath("proof.png"), animations: "disabled" });
  await modal.getByRole("button", { name: "Cut the interview reel" }).click();
  await expect(page.getByText("Client review is pending.")).toBeVisible();
  await page.getByRole("button", { name: "Close panel" }).click();
  await stat("Previous 7 days 1").click();
  await expect(modal).toContainText("Book a review");
  await page.keyboard.press("Escape");
  await expect(modal).toHaveCount(0);
  await page.setViewportSize({ width: 375, height: 820 });
  await expect(stat("Blocked 2")).toBeVisible();
  await page.screenshot({ path: info.outputPath("narrow.png"), animations: "disabled" });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  await stat("Blocked 2").click();
  await modal.getByRole("button", { name: "Send an estimate" }).click();
  await expect(page.getByText("Need final sign-off").last()).toBeVisible();
  await page.getByRole("button", { name: "Close panel" }).click();
  await page.getByRole("searchbox", { name: "Search tasks, side chats or agents" }).fill("quote");
  await expect(area).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search tasks, side chats or agents" }).fill("");
  await app.call("tasks.update", { id: jobs[0], event: "reopen" }, ws);
  await expect(stat("Marked done 2")).toBeVisible();
  await expect(stat("Typical time 8 h")).toBeVisible();
});

test("a longer board only reads extra pages on request, then invalidates the summary when any task changes", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Busy desk");
  const finished = await make(app, ws, "First delivery", "done");
  for (let i = 0; i < 50; i++) await make(app, ws, "Waiting in line " + i);
  let extra = 0;
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "tasks.board" && frame.input.offset > 0) extra++;
    }),
  );
  await app.open(page, "/work", ws);
  const load = page.getByRole("button", { name: "Load overview" });
  await expect(load).toBeVisible();
  await expect(page.getByRole("region", { name: "Task overview" })).toHaveCount(0);
  expect(extra).toBe(0);
  await load.click();
  const done = page.getByRole("button", { name: "Marked done 1", exact: true });
  await expect(done).toBeVisible();
  expect(extra).toBe(1);
  await done.click();
  await expect(page.getByRole("dialog")).toContainText("First delivery");
  await app.call("tasks.update", { id: finished, event: "reopen" }, ws);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const retry = page.getByRole("button", { name: "Refresh overview" });
  await expect(retry).toBeVisible();
  expect(extra).toBe(1);
  await retry.click();
  await expect(page.getByRole("button", { name: "Marked done 0", exact: true })).toBeVisible();
  expect(extra).toBe(2);
});

test("follow a blocked task from Work to its recent updates by keyboard on a narrow dark screen", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Print shop");
  const id = await make(app, ws, "Confirm paper size", "stuck");
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "en", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/work", ws);
  const blocked = page.getByRole("region", { name: "Needs your help", exact: true });
  await expect(blocked.getByRole("button", { name: "Confirm paper size", exact: true })).toBeVisible();
  await expect(blocked).toContainText("Need final sign-off");
  await page
    .getByRole("navigation", { name: "Work views" })
    .getByRole("link", { name: "Recent activity" })
    .press("Enter");
  const today = page.getByRole("region", { name: "Today", exact: true });
  const task = today.getByRole("button", { name: "Confirm paper size", exact: true });
  await expect(task).toHaveCount(1);
  const changes = today
    .getByRole("listitem")
    .filter({ has: page.getByRole("button", { name: "Confirm paper size", exact: true }) })
    .locator("summary");
  await changes.press("Enter");
  await expect(today.getByText("Task added", { exact: false })).toBeVisible();
  await task.press("Enter");
  await expect.poll(() => new URL(page.url()).searchParams.get("panel")).toBe(`task:${id}`);
  await expect(page.getByRole("heading", { name: "Confirm paper size", exact: true })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
