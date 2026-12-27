import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type { Task } from "../../src/contracts";
import { test, expect } from "./fixtures";

const action = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const openNote = (page: Page, name: string) =>
  page
    .getByRole("complementary", { name: "Saved notes" })
    .getByRole("button", { name: new RegExp(name) })
    .click();
async function add(page: Page, title: string, body: string) {
  await action(page, "New note").click();
  const editor = page.getByRole("dialog", { name: "New note" });
  await expect(editor).toContainText("On this device only");
  await editor.getByLabel("Note title").fill(title);
  await editor.getByLabel("Note details").fill(body);
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(editor).toBeHidden();
  await expect(page.getByRole("article")).toContainText(title);
}

test("review shares only an edited title, never a note, and never starts an agent", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Placement studio");
  const outgoing: string[] = [];
  page.on("websocket", (socket) => socket.on("framesent", (frame) => outgoing.push(String(frame.payload))));
  page.on("request", (request) => outgoing.push(request.url(), request.postData() ?? ""));
  await app.open(page, "/work", ws);
  await page.getByRole("link", { name: "My notes" }).click();
  await add(page, "Prepare interview pack", "Keep the sample short.");
  await add(page, "Check preferred time slots", "Offer Tuesday or Friday.");
  await add(
    page,
    "Salary discussion",
    "Private fee range\n\nConfirm availability with the hiring manager by Thursday.",
  );
  const selected = page.getByRole("complementary", { name: "Saved notes" }).locator('[aria-current="true"]');
  await expect(selected).toHaveCount(1);
  await expect(selected).toContainText("Salary discussion");
  await page.screenshot({ path: info.outputPath("desktop.png"), animations: "disabled" });
  await action(page, "Save for later").click();
  await expect(page.getByRole("radio", { name: /Later/ })).toBeChecked();
  await page.reload();
  await page.getByRole("radio", { name: /Later/ }).click();
  await page.getByRole("searchbox").fill("Private fee");
  await openNote(page, "Salary discussion");
  await action(page, "Reopen").click();
  await action(page, "Make a shared task").click();
  await expect(page.getByRole("dialog")).toContainText("Placement studio");
  const include = page.getByRole("checkbox", { name: "Include details from the note" });
  await expect(include).not.toBeChecked();
  await include.click();
  await action(page, "Cancel").click();
  expect(await app.call("tasks.list", {}, ws)).toHaveLength(0);
  await action(page, "Make a shared task").click();
  await expect(include).not.toBeChecked();
  await page.getByLabel("Shared title").fill("Check the interview dates");
  await page.screenshot({ path: info.outputPath("review.png") });
  await action(page, "Create shared task").click();
  await expect(page.getByRole("link", { name: "Open shared task" })).toBeVisible();
  const list = (await app.call("tasks.list", {}, ws)) as Task[];
  expect(list).toHaveLength(1);
  expect(list[0]).toMatchObject({
    title: "Check the interview dates",
    state: "todo",
    brief: "",
    attempts: 0,
  });
  expect(list[0]?.agent_id).toBeFalsy();
  expect(await app.call("runs.list", {}, ws)).toHaveLength(0);
  expect(outgoing.join(" ")).not.toMatch(/Private fee|Salary discussion|hiring manager/);
  await page.getByRole("link", { name: "Open shared task" }).click();
  await expect(page.getByRole("heading", { name: "Check the interview dates" })).toBeVisible();
});

test("a missing receipt cannot cause duplicate tasks or share unapproved details", async ({ page, app }) => {
  const ws = await app.workspace("Follow ups");
  let sent = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let id: number | undefined;
    socket.onMessage((msg) => {
      const frame = JSON.parse(String(msg));
      if (frame.op === "tasks.create") {
        sent++;
        id = frame.id;
      }
      server.send(msg);
    });
    server.onMessage((msg) => {
      const frame = JSON.parse(String(msg));
      if (id !== undefined && frame.id === id && frame.ok)
        socket.send(JSON.stringify({ id, error: { code: "uncertain", message: "Dropped receipt" } }));
      else socket.send(msg);
    });
  });
  await app.open(page, "/work/notes", ws);
  await add(page, "Client meeting", "Do not include my travel arrangements.");
  await action(page, "Make a shared task").click();
  await page.getByRole("checkbox", { name: "Include details from the note" }).click();
  await page.getByLabel("Shared details").fill("Prepare a one-page timeline.");
  await action(page, "Create shared task").click();
  await expect(action(page, "Check for task")).toBeVisible();
  await page.reload();
  await openNote(page, "Client meeting");
  await expect(action(page, "Make a shared task")).toHaveCount(0);
  await action(page, "Check for task").click();
  await expect(page.getByRole("link", { name: "Open shared task" })).toBeVisible();
  expect(await app.call("tasks.list", {}, ws)).toMatchObject([
    { title: "Client meeting", brief: "Prepare a one-page timeline." },
  ]);
  expect(sent).toBe(1);
});

test("export, clear, preview import and finish on a phone", async ({ page, app }, info) => {
  const ws = await app.workspace("Art studio");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("button", { name: /Quick switch/ }).click();
  await page
    .getByRole("dialog", { name: "Agents and chats" })
    .getByRole("link", { name: "My notes" })
    .click();
  await add(page, "Prepare samples", "Three options for a gallery visit.");
  await page.screenshot({ path: info.outputPath("phone.png") });
  await action(page, "Manage notes").click();
  const download = page.waitForEvent("download");
  await action(page, "Back up my notes").click();
  const raw = await readFile(await (await download).path());
  expect(JSON.parse(raw.toString()).notes).toEqual([
    { title: "Prepare samples", text: "Three options for a gallery visit.", state: "open" },
  ]);
  await action(page, "Clear my notes").click();
  await page
    .getByRole("dialog", { name: "Clear all my notes here?" })
    .getByRole("button", { name: "Clear my notes" })
    .click();
  await expect(page.getByText("No notes in this list.")).toBeVisible();
  await action(page, "Manage notes").click();
  await page
    .locator('input[type=file][accept*="json"]')
    .setInputFiles({ name: "demo.json", mimeType: "application/json", buffer: raw });
  await expect(page.getByRole("dialog")).toContainText("1 new note");
  await action(page, "Import notes").click();
  await openNote(page, "Prepare samples");
  await action(page, "Mark done").click();
  await action(page, "All notes").click();
  await expect(page.getByRole("radio", { name: /Done/ })).toBeChecked();
});

test("the same browser keeps workspaces and paired readers separate", async ({ page, app }) => {
  const ws = await app.workspace("Blue desk");
  const other = await app.workspace("Green desk");
  await app.open(page, "/work/notes", ws);
  await add(page, "Owner plan", "Friday collection.");
  const next = await page.context().newPage();
  try {
    await app.open(next, "/work/notes", other);
    await expect(next.getByText("No notes in this list.")).toBeVisible();
    await add(next, "Green plan", "Monday collection.");
  } finally {
    await next.close();
  }
  await page.reload();
  await expect(page.getByText("Owner plan")).toBeVisible();
  await expect(page.getByText("Green plan")).toHaveCount(0);
  const pair = (await app.call("devices.pair_start", {
    name: "Observer",
    role: "viewer",
    workspaces: [ws],
  })) as { code: string };
  const res = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: pair.code, name: "Observer" }),
  });
  const { ok } = (await res.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/work/notes");
  await expect(page.getByText("No notes in this list.")).toBeVisible();
  await add(page, "Reader notes", "Review the delivery list.");
  await expect(action(page, "Make a shared task")).toHaveCount(0);
  await expect(page.getByText("Owner plan")).toHaveCount(0);
});

test("an old window cannot restore cleared notes, even through a shared task", async ({ app, page }) => {
  const ws = await app.workspace("Restricted");
  await app.open(page, "/work/notes", ws);
  await add(page, "Move the order", "Hold this until Friday");
  const next = await page.context().newPage();
  try {
    await app.open(next, "/work/notes", ws);
    await openNote(next, "Move the order");
    await action(next, "Make a shared task").click();
    await action(page, "Manage notes").click();
    await action(page, "Clear my notes").click();
    await page
      .getByRole("dialog", { name: "Clear all my notes here?" })
      .getByRole("button", { name: "Clear my notes" })
      .click();
    await expect(page.getByText("No notes in this list.")).toBeVisible();
    await action(next, "Create shared task").click();
    await expect(next.getByRole("alert")).toContainText("Notes changed in another window");
    expect(await app.call("tasks.list", {}, ws)).toHaveLength(0);
    await next.reload();
    await expect(next.getByText("No notes in this list.")).toBeVisible();
  } finally {
    await next.close();
  }
});

test("Hindi controls fit a small phone and explain privacy before typing", async ({ page, app }, info) => {
  const ws = await app.workspace("नई योजना");
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/work/notes", ws);
  await expect(page.getByText("इस सूची में कोई नोट नहीं है।")).toBeVisible();
  await page.screenshot({ path: info.outputPath("hindi.png") });
  await action(page, "नया नोट").click();
  const editor = page.getByRole("dialog");
  await expect(editor).toContainText("सिर्फ़ इस डिवाइस पर");
  await editor.getByLabel("नोट का शीर्षक").fill("नया अनुरोध");
  await page.keyboard.press("ControlOrMeta+s");
  await expect(page.getByRole("article")).toContainText("नया अनुरोध");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});
