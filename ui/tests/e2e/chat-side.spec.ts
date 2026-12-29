import { randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import { expect, test, type Stage } from "./fixtures";
import type { Conversation, Task } from "../../src/contracts";
import type { Page } from "@playwright/test";

const side = (page: Page) => page.getByRole("region", { name: "Reply beside chat" });
const keep = (page: Page) => page.getByRole("button", { name: "Keep beside chat" });
const expand = (page: Page) => page.getByRole("button", { name: "Expand interactive reply" });
async function start(app: Stage, page: Page, earlier = 0) {
  const ws = await app.workspace("Weekly service");
  const create = async (title: string) =>
    (await app.call("conversations.create", { title }, ws)) as Conversation;
  const chat = await create("Appointments");
  const other = await create("Other discussion");
  const checked = (text: string, body: unknown) =>
    app.call(
      "view.check",
      { spec: { type: "stack", items: [{ type: "text", size: "heading", text }, body] } },
      ws,
    );
  const chart = await checked("Confirmed visits", {
    type: "chart",
    kind: "bar",
    x: "Day",
    series: [{ key: "y", label: "Booked" }],
    data: [
      { Day: "Monday", y: 2 },
      { Day: "Friday", y: 9 },
    ],
  });
  const form = await checked("Follow-up task", {
    type: "form",
    fields: [{ name: "title", label: "Task title", kind: "text", required: true }],
    label: "Create task",
    submit: { op: "tasks.create", input: {} },
  });
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    const msg = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES(?,?,?,'chausar','complete',?,?,?)",
    );
    const insert = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    for (let i = 0; i < 2 + earlier; i++) {
      const id = "msg_" + randomUUID().replaceAll("-", "");
      const time = Date.now() + i;
      const text = "Visit " + i + " — " + "Appointment notes. ".repeat(12);
      msg.run(id, ws, chat.id, text, time, time);
      insert.run(
        id,
        JSON.stringify(
          i < earlier ? { type: "text", text } : { type: "view", spec: i === earlier ? chart : form },
        ),
      );
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await page.setViewportSize({ width: 1280, height: 875 });
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(keep(page)).toHaveCount(2);
  return { ws, other };
}

test("keep a filtered chart beside a draft, switch to an edited form and submit only once", async ({
  app,
  page,
}, info) => {
  const { ws } = await start(app, page);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  const drawer = side(page);
  const task = page.getByLabel("Task title");
  await task.fill("Check availability");
  await page.getByRole("radio", { name: "Data", exact: true }).click();
  await page.getByPlaceholder("Filter rows").fill("Fri");
  await page.getByRole("row").filter({ hasText: "Friday" }).getByRole("checkbox").click();
  await keep(page).first().press("Enter");
  await expect(drawer).toBeVisible();
  await expect(drawer.getByText("1 selected")).toBeVisible();
  const splitter = page.getByRole("separator", { name: "Reply width" });
  const original = Number(await splitter.getAttribute("aria-valuenow"));
  await splitter.press("ArrowLeft");
  await expect(splitter).toHaveAttribute("aria-valuenow", String(original + 16));
  await splitter.press("End");
  const max = await splitter.getAttribute("aria-valuemax");
  await expect(splitter).toHaveAttribute("aria-valuenow", max!);
  await splitter.dblclick();
  await expect(splitter).toHaveAttribute("aria-valuenow", String(original));
  await box.fill("Review these visits");
  await drawer.getByRole("button", { name: "Quote rows in draft" }).click();
  await expect(box).toHaveValue(
    "Review these visits\n\n> Confirmed visits\n> Day | Booked\n> Friday | 9\n\n",
  );
  await expect(drawer).toBeVisible();
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("beside.png") });
  await keep(page).click();
  await expect(drawer.getByLabel("Task title")).toHaveValue("Check availability");
  await expect(task).toHaveCount(1);
  await expect(page.getByPlaceholder("Filter rows")).toHaveValue("Fri");
  await expect(page.getByText("1 selected")).toBeVisible();
  await task.fill("Confirm Friday");
  await drawer.getByRole("button", { name: "Expand interactive reply" }).click();
  const full = page.getByRole("dialog", { name: "Follow-up task" });
  await expect(full.getByLabel("Task title")).toHaveValue("Confirm Friday");
  await page.keyboard.press("Escape");
  await expect(drawer.getByLabel("Task title")).toHaveValue("Confirm Friday");
  expect(await app.call("tasks.list", {}, ws)).toEqual([]);
  await drawer.getByRole("button", { name: "Create task", exact: true }).click();
  await expect(task).toBeDisabled();
  await drawer.getByRole("button", { name: "Return reply to chat" }).focus();
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await expect(task).toBeDisabled();
  // The form disables at submission. Closing the drawer can beat the write to disk.
  await expect
    .poll(async () => ((await app.call("tasks.list", {}, ws)) as Task[]).map((t) => t.title))
    .toEqual(["Confirm Friday"]);
});

test("narrow displays use expansion and retain edits when moving back to the chat", async ({
  app,
  page,
}, info) => {
  await start(app, page);
  await expand(page).last().click();
  const full = page.getByRole("dialog", { name: "Follow-up task" });
  await full.getByLabel("Task title").fill("Review tomorrow");
  await full.getByRole("button", { name: "Keep beside chat" }).click();
  await expect(side(page).getByLabel("Task title")).toHaveValue("Review tomorrow");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(full.getByLabel("Task title")).toHaveValue("Review tomorrow");
  await expect(page.getByRole("separator", { name: "Reply width" })).toHaveCount(0);
  await expect.poll(async () => (await full.boundingBox())?.width).toBe(390);
  await expect.poll(async () => (await full.boundingBox())?.height).toBe(844);
  await page.screenshot({ path: info.outputPath("narrow.png") });
  await page.keyboard.press("Escape");
  await expect(full).toHaveCount(0);
  await expect(keep(page)).toHaveCount(0);
  await expect(page.getByLabel("Task title")).toHaveValue("Review tomorrow");
  await page.setViewportSize({ width: 1280, height: 875 });
  await expect(keep(page)).toHaveCount(2);
  await expect(side(page)).toHaveCount(0);
});

test("a reply stays available outside the visible messages and cannot follow to another conversation", async ({
  app,
  page,
}) => {
  const { other } = await start(app, page, 75);
  await keep(page).last().click();
  const drawer = side(page);
  await drawer.getByLabel("Task title").fill("Keep this note here");
  await page.getByRole("button", { name: "Add a side tab", exact: true }).click();
  await expect(drawer).toHaveCount(0);
  await expect(page.getByLabel("Task title")).toHaveValue("Keep this note here");
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(drawer.getByLabel("Task title")).toHaveValue("Keep this note here");
  const log = page.getByRole("log");
  await log.evaluate((el) => {
    el.scrollTop = 0;
  });
  await expect(log.getByText(/Visit \d+ —/).first()).toBeVisible();
  await expect(log.getByText("Bring back here")).not.toBeInViewport();
  await expect(log.getByText("Confirmed visits")).toHaveCount(0);
  await expect(drawer.getByLabel("Task title")).toHaveValue("Keep this note here");
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  await page.getByRole("dialog", { name: "Conversations" }).getByRole("link", { name: other.title }).click();
  await expect(page).toHaveURL(new RegExp(other.id + "$"));
  await expect(side(page)).toHaveCount(0);
  await expect(page.getByLabel("Task title")).toHaveCount(0);
});
