import type { Locator, Page } from "@playwright/test";
import type { File } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const quote = (page: Page) => button(page, "Quote in new chat");
const draft = (page: Page) => page.getByRole("textbox", { name: /Message Chausar/ });
async function edit(app: Stage, page: Page, file: File) {
  await page.goto(app.url + "/files?file=" + file.id);
  await button(page, "Edit").click();
  return page.getByRole("textbox", { name: "Contents of " + file.name });
}

async function select(field: Locator, words: string) {
  await field.focus();
  await field.evaluate((node, words) => {
    const area = node as HTMLTextAreaElement;
    const start = area.value.indexOf(words);
    if (start < 0) throw new Error("Expected text missing");
    area.setSelectionRange(start, start + words.length);
  }, words);
}

test("saved file lines join a new chat draft with its attachment and no message is sent", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Quote");
  const path = "Notes/@Asha.work.txt";
  const text = "Leave out\r\nMonday @everyone (@Asha) @@all team@example.com\r\n  Tuesday\r\nAlso private";
  const file = (await app.call("files.write", { path, text }, ws)) as File;
  await app.open(page, "/chat/new", ws);
  await draft(page).fill("Please review this.");
  const upload = page.waitForEvent("filechooser");
  await button(page, "Attach files").click();
  await (
    await upload
  ).setFiles({ name: "agenda.txt", mimeType: "text/plain", buffer: Buffer.from("Agenda") });
  await expect(button(page, "Remove agenda.txt")).toBeVisible();
  await expect(button(page, "Send")).not.toHaveAttribute("aria-disabled", "true");
  const field = await edit(app, page, file);
  await select(field, "Monday @everyone (@Asha) @@all team@example.com\n  Tuesday\n");
  await expect(page.getByText("Lines 2–3", { exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("selected-lines.png") });
  await quote(page).click();
  const result =
    "Please review this.\n\n> Notes/＠Asha.work.txt · Version 1 · Lines 2–3\n> Monday ＠everyone (＠Asha) ＠＠all team@example.com\n>   Tuesday\n\n";
  await expect(draft(page)).toHaveValue(result);
  await expect(page).toHaveURL(app.url + "/chat/new");
  await expect(button(page, "Remove agenda.txt")).toBeVisible();
  await page.reload();
  await expect(draft(page)).toHaveValue(result);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

test("only a supported selection from a saved version can be quoted", async ({ app, page }) => {
  const ws = await app.workspace("Saved only");
  const path = "quote.md";
  const file = (await app.call("files.write", { path, text: "     " + "A".repeat(4001) }, ws)) as File;
  await app.open(page, "/", ws);
  const field = await edit(app, page, file);
  await select(field, "     ");
  await expect(quote(page)).toBeDisabled();
  await expect(page.getByText("Select some text to quote.")).toBeVisible();
  await field.selectText();
  await expect(page.getByText("Select up to 4,000 characters")).toBeVisible();
  await expect(quote(page)).toBeDisabled();
  await field.fill("Private draft");
  await field.selectText();
  await expect(page.getByText(/Save your changes or a copy/)).toBeVisible();
  await expect(quote(page)).toBeDisabled();
  await button(page, "Save").click();
  await expect(field).toHaveCount(0);
  await button(page, "Edit").click();
  await expect(field).toHaveValue("Private draft");
  await select(field, "draft");
  await quote(page).click();
  await expect(draft(page)).toHaveValue("> quote.md · Version 2 · Line 1\n> draft\n\n");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

test("a change on disk before a quote is checked cannot relabel new content or replace a draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Revisions");
  const path = "plan.md";
  const file = (await app.call("files.write", { path, text: "Older version" }, ws)) as File;
  let delayed: (() => void) | undefined;
  let hold = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((data) => {
      const frame = JSON.parse(String(data)) as { op?: string };
      if (hold && !delayed && frame.op === "files.read") delayed = () => server.send(data);
      else server.send(data);
    });
  });
  await app.open(page, "/chat/new", ws);
  await draft(page).fill("Still here");
  const field = await edit(app, page, file);
  await select(field, "Older");
  await expect(quote(page)).toBeEnabled();
  hold = true;
  await quote(page).click();
  await expect.poll(() => !!delayed).toBe(true);
  await app.call("files.write", { path, text: "Newer version", expect_version: 1 }, ws);
  delayed!();
  await expect(field).toHaveValue("Newer version");
  await expect(quote(page).and(page.locator(":enabled"))).toHaveCount(0);
  await page.goto(app.url + "/chat/new");
  await expect(draft(page)).toHaveValue("Still here");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

test("mobile keyboard selection works in Hindi and a different workspace keeps a separate draft", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("किताब");
  await app.workspace("दूसरा");
  const file = (await app.call("files.write", { path: "one.txt", text: "पहला\nदूसरा" }, ws)) as File;
  await page.addInitScript(() => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/files?file=" + file.id, ws);
  await button(page, "बदलें").click();
  const field = page.getByRole("textbox", { name: "one.txt की सामग्री" });
  await field.focus();
  await field.press("ControlOrMeta+a");
  const add = button(page, "नई चैट में अंश जोड़ें");
  await expect(add).toBeEnabled();
  await expect(page.getByText("पंक्तियाँ 1–2")).toBeVisible();
  await page.screenshot({ path: info.outputPath("selected-lines-hi.png") });
  await add.press("Enter");
  const box = page.getByRole("textbox", { name: /संदेश/ }).last();
  await expect(box).toHaveValue("> one.txt · संस्करण 1 · पंक्तियाँ 1–2\n> पहला\n> दूसरा\n\n");
  await page.getByRole("button", { name: "यह चैट कौन पढ़ सकता है?" }).click();
  await page.getByRole("region", { name: "वर्कस्पेस बदलें" }).getByRole("button", { name: "दूसरा" }).click();
  await expect(box).toHaveValue("");
});

test("losing access to the workspace before the quote is checked leaves the existing chat untouched", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Desk");
  const file = (await app.call("files.write", { path: "internal.txt", text: "Internal notes" }, ws)) as File;
  let restrict = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let target: number | undefined;
    socket.onMessage((data) => {
      const frame = JSON.parse(String(data)) as { id?: number; op?: string };
      if (restrict && frame.op === "people.me") target = frame.id;
      server.send(data);
    });
    server.onMessage((data) => {
      const frame = JSON.parse(String(data)) as { id?: number; ok?: { workspaces: string[] } };
      if (target !== undefined && frame.id === target && frame.ok) {
        frame.ok.workspaces = [];
        target = undefined;
        restrict = false;
        socket.send(JSON.stringify(frame));
      } else socket.send(data);
    });
  });
  await app.open(page, "/chat/new", ws);
  await draft(page).fill("Preserved");
  const field = await edit(app, page, file);
  await select(field, "Internal");
  restrict = true;
  await quote(page).click();
  await expect(page.getByText(/Your access changed/)).toBeVisible();
  await page.goto(app.url + "/chat/new");
  await expect(draft(page)).toHaveValue("Preserved");
});
