import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import type { Conversation, File, Message, Pairing, Part } from "../../src/contracts";
import { expect, KEYS, type Stage, test } from "./fixtures";
import { png } from "./pictures";
import { caller } from "./seed";

const words = "The paper lanterns are ready. @everyone";
const otherWords = "Private earlier note";
const sendToChannel = "Forward to channel";
const useBackdrop = "Use as chat backdrop";

async function room(app: Stage, ws: string, title: string, kind: "direct" | "group" = "group") {
  return (await app.call("conversations.create", { title, kind }, ws)) as Conversation;
}

function storeMessage(app: Stage, chat: Conversation, id: string, parts: Part[], replyTo?: string) {
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    const now = Date.now();
    db.prepare(
      `INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,reply_to,created_at,updated_at)
       VALUES (?,?,?,'owner','complete',?,?,?,?)`,
    ).run(
      id,
      chat.workspace_id,
      chat.id,
      parts.find((p) => p.type === "text")?.text ?? "",
      replyTo ?? null,
      now,
      now,
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES (?,?,?)");
    parts.forEach((p, i) => part.run(id, i, JSON.stringify(p)));
  } finally {
    db.close();
  }
}

async function photo(app: Stage, ws: string, path: string, hue = 0): Promise<Part & { type: "file" }> {
  const file = (await app.call("files.write", { path, base64: png(80, 60, hue) }, ws)) as File;
  return {
    type: "file",
    file_id: file.id,
    name: file.name,
    mime: file.mime,
    size: file.size,
    version: file.version,
    sha256: file.sha256,
  };
}

async function actor(app: Stage, ws: string, name: string, role: "viewer" | "member" = "member") {
  const pairing = (await app.call("devices.pair_start", { role, workspaces: [ws] }, ws)) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name, code: pairing.code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string; id: string } };
  const call = caller(app.url, ok.token);
  const me = (await call("people.me", {}, ws)) as { device_id: string };
  return {
    id: me.device_id,
    async open(page: Page, chat: Conversation) {
      await page.addInitScript(
        ([host, workspace]) => {
          sessionStorage.setItem(`chausar.window-workspace.${host}`, workspace);
        },
        [new URL(app.url).host, ws] as const,
      );
      await page.goto(`${app.url}/#token=${ok.token}`);
      await expect(page.locator("main").first()).toBeVisible();
      await visit(app, page, chat);
    },
  };
}

const visit = (app: Stage, page: Page, chat: Conversation) => page.goto(`${app.url}/chat/${chat.id}`);
const messages = async (app: Stage, chat: Conversation) =>
  (await app.call("messages.list", { conversation_id: chat.id }, chat.workspace_id)) as Message[];
const message = (page: Page, id: string) => page.locator(`article[id="${id}"]`);
const menu = (page: Page, id: string, name = "More for this message") =>
  message(page, id).getByRole("button", { name });
const dialog = (page: Page) => page.getByRole("dialog", { name: sendToChannel });
const backdrop = (page: Page) => page.locator("[data-chat-backdrop]");

async function selectChannel(page: Page, target: Conversation) {
  await dialog(page).getByRole("combobox", { name: "Destination channel" }).click();
  await page.getByRole("option", { name: target.title, exact: true }).click();
}

async function reviewForward(page: Page, chat: Conversation, id = "msg_reviewed") {
  await menu(page, id).click();
  await page.getByRole("menuitem", { name: sendToChannel }).click();
  await selectChannel(page, chat);
  await dialog(page).getByRole("button", { name: "Review message" }).click();
  await expect(dialog(page).getByRole("region", { name: "Forward preview" })).toBeVisible();
}

async function source(app: Stage, ws: string) {
  const chat = await room(app, ws, "Lantern notes", "direct");
  const file = await photo(app, ws, "Private swatch.png");
  storeMessage(app, chat, "msg_parent", [{ type: "text", text: otherWords }]);
  storeMessage(
    app,
    chat,
    "msg_reviewed",
    [
      { type: "thinking", text: "Private reasoning" },
      {
        type: "tool",
        call: "fictional-call",
        name: "files.read",
        title: "Fictional read",
        state: "done",
        output: { text: "Private tool result" },
      },
      { type: "text", text: `${words}\n\n<!-- Private comment -->` },
      file,
    ],
    "msg_parent",
  );
  return chat;
}

test("a member reviews the exact text, file revisions and audience before forwarding to one internal channel", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  app.ai.asked = [];
  const ws = await app.workspace("Fictional lantern studio");
  const nia = await actor(app, ws, "Nia");
  await actor(app, ws, "Dev", "viewer");
  const original = await source(app, ws);
  const target = await room(app, ws, "Workshop channel");
  const archived = await room(app, ws, "Archived channel");
  const paused = await room(app, ws, "Paused channel");
  await room(app, ws, "One agent only", "direct");
  await app.call("conversations.archive", { id: archived.id }, ws);
  await app.call("conversations.pause", { id: paused.id }, ws);
  await app.call("conversations.discuss", { channel_id: target.id, title: "Separate discussion" }, ws);
  const elsewhere = await app.workspace("Fictional other studio");
  const other = await room(app, elsewhere, "Other workspace channel");
  await app.call("devices.set_workspaces", { id: nia.id, workspaces: [ws, elsewhere] });

  await nia.open(page, original);
  const more = menu(page, "msg_reviewed");
  await more.press("Enter");
  await page.getByRole("menuitem", { name: sendToChannel }).press("Enter");
  await expect(dialog(page).getByRole("button", { name: "Review message" })).toBeDisabled();
  await dialog(page).getByRole("combobox", { name: "Destination channel" }).click();
  await expect(page.getByRole("option")).toHaveText([target.title]);
  await page.getByRole("option", { name: target.title }).click();
  await dialog(page).getByRole("button", { name: "Review message" }).press("Enter");
  const preview = dialog(page).getByRole("region", { name: "Forward preview" });
  await expect(preview).toContainText(words);
  await expect(preview).toContainText(target.title);
  await expect(preview).toContainText("Nia · Member");
  await expect(preview).toContainText("Dev · Viewer");
  await expect(preview).not.toContainText(/Private (earlier note|reasoning|tool result|comment)/);
  await expect(preview.getByRole("list", { name: "Attachments" })).toContainText("Private swatch.png");
  await expect(preview.getByRole("list", { name: "Attachments" })).toContainText("Version 1");
  await expect(preview.getByRole("img", { name: "Private swatch.png" })).toBeVisible();
  const sourceFile = (await messages(app, original))
    .find((m) => m.id === "msg_reviewed")!
    .parts.find((p) => p.type === "file")!;
  const { type: _type, ...attachment } = sourceFile;
  await expect(messages(app, target)).resolves.toEqual([]);
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(more).toBeFocused();
  await expect(messages(app, target)).resolves.toEqual([]);

  await reviewForward(page, target);
  await dialog(page).getByRole("button", { name: "Forward message" }).press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(messages(app, target)).resolves.toMatchObject([
    {
      parts: [{ type: "team_post", text: words, attachments: [attachment] }],
      sender: { kind: "person", device_id: nia.id },
      run_id: null,
      reply_to: null,
    },
  ]);
  await expect(messages(app, other)).resolves.toEqual([]);
  await expect(app.call("runs.list", {}, ws)).resolves.toEqual([]);
  await expect(app.call("messages.queue", { conversation_id: target.id }, ws)).resolves.toEqual([]);
  expect(app.ai.asked).toEqual([]);
  await visit(app, page, target);
  const posted = page.getByRole("article").filter({ hasText: words });
  await expect(posted).toBeVisible();
  await expect(posted.getByRole("img", { name: "Private swatch.png" })).toBeVisible();
});

test("a changed audience or revoked workspace grant invalidates a forward review", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("Fictional kite studio");
  const mina = await actor(app, ws, "Mina");
  const original = await source(app, ws);
  const target = await room(app, ws, "Kite workshop channel");
  await mina.open(page, original);
  await reviewForward(page, target);
  await actor(app, ws, "Ravi", "viewer");
  await dialog(page).getByRole("button", { name: "Forward message" }).click();
  await expect(dialog(page).getByRole("alert")).toContainText("The message, channel or access changed");
  await expect(messages(app, target)).resolves.toEqual([]);
  await dialog(page).getByRole("button", { name: "Review message" }).click();
  await expect(dialog(page).getByRole("region", { name: "Forward preview" })).toContainText("Ravi");
  const revised = "Bring the blue kites.";
  await app.call("messages.edit", { id: "msg_reviewed", text: revised }, ws);
  await dialog(page).getByRole("button", { name: "Forward message" }).click();
  await expect(dialog(page).getByRole("alert")).toContainText("The message changed");
  await expect(messages(app, target)).resolves.toEqual([]);
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await expect(message(page, "msg_reviewed")).toContainText(revised);
  await reviewForward(page, target);
  await expect(dialog(page).getByRole("region", { name: "Forward preview" })).toContainText(revised);
  const elsewhere = await app.workspace("Fictional second room");
  await app.call("devices.set_workspaces", { id: mina.id, workspaces: [elsewhere] });
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText(revised, { exact: true })).toHaveCount(0);
  await expect(messages(app, target)).resolves.toEqual([]);
});

test("an attachment-only message stops forwarding when its file changes after review", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("Fictional fabric workshop");
  const nia = await actor(app, ws, "Nia");
  const original = await room(app, ws, "Swatch channel");
  const target = await room(app, ws, "Sewing channel");
  const file = await photo(app, ws, "Wool swatch.png");
  storeMessage(app, original, "msg_swatch", [file]);

  await nia.open(page, original);
  await reviewForward(page, target, "msg_swatch");
  const preview = dialog(page).getByRole("region", { name: "Forward preview" });
  await expect(preview.getByRole("list", { name: "Attachments" })).toContainText("Version 1");
  await photo(app, ws, file.name, 120);
  await dialog(page).getByRole("button", { name: "Forward message" }).click();
  await expect(dialog(page).getByRole("alert")).toContainText("A file changed or is unavailable");
  await expect(preview).toHaveCount(0);
  await expect(messages(app, target)).resolves.toEqual([]);

  await dialog(page).getByRole("button", { name: "Review message" }).click();
  await expect(dialog(page).getByRole("alert")).toContainText("A file changed or is unavailable");
  await expect(preview).toHaveCount(0);
  await expect(messages(app, target)).resolves.toEqual([]);
});

test("Hindi backdrop settings stay on this device and in the chosen conversation", async ({
  fresh: app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Fictional paper studio");
  const mine = await actor(app, ws, "Mina");
  const viewer = await actor(app, ws, "Dev", "viewer");
  const original = await source(app, ws);
  const target = await room(app, ws, "Paper channel");
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" }));
  });
  await mine.open(page, original);
  const more = menu(page, "msg_reviewed", "इस संदेश के लिए और");
  await more.press("Enter");
  await page.getByRole("menuitem", { name: "चैनल में फ़ॉरवर्ड करें" }).press("Enter");
  const hindi = page.getByRole("dialog", { name: "चैनल में फ़ॉरवर्ड करें" });
  await hindi.getByRole("combobox", { name: "जिस चैनल में भेजना है" }).click();
  await page.getByRole("option", { name: target.title }).click();
  await hindi.getByRole("button", { name: "संदेश जाँचें" }).press("Enter");
  await expect(hindi.getByRole("region", { name: "फ़ॉरवर्ड किए जाने वाले संदेश का पूर्वावलोकन" })).toContainText(
    words,
  );
  await expect(hindi.getByText("संस्करण 1", { exact: false })).toBeVisible();
  await expect(hindi.getByRole("img", { name: "Private swatch.png" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  await page.keyboard.press("Escape");
  await expect(hindi).toHaveCount(0);
  await expect(messages(app, target)).resolves.toEqual([]);

  await more.press("Enter");
  await page.getByRole("menuitem", { name: "चैट की पृष्ठभूमि बनाएँ" }).press("Enter");
  await expect(backdrop(page)).toBeVisible();
  await expect(backdrop(page)).toHaveAttribute("aria-hidden", "true");
  await expect.poll(() => backdrop(page).evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(80);
  const saved = await page.evaluate(() => localStorage.getItem("chausar.chat-backdrops"));
  expect(saved).toContain("msg_reviewed");
  expect(saved).not.toMatch(/swatch|blob:|base64/);
  await visit(app, page, target);
  await expect(backdrop(page)).toHaveCount(0);
  await visit(app, page, original);
  await expect(backdrop(page)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);

  const separate = await browser.newPage();
  try {
    await viewer.open(separate, original);
    await expect(backdrop(separate)).toHaveCount(0);
    await menu(separate, "msg_reviewed").click();
    await expect(separate.getByRole("menuitem", { name: useBackdrop })).toHaveCount(0);
    await expect(separate.getByRole("menuitem", { name: sendToChannel })).toHaveCount(0);
  } finally {
    await separate.close();
  }

  await page.locator(`[data-conversation-menu="${original.id}"]`).click();
  await page.getByRole("menuitem", { name: "चैट की पृष्ठभूमि हटाएँ" }).click();
  await expect(backdrop(page)).toHaveCount(0);
  await page.reload();
  await expect(message(page, "msg_reviewed")).toBeVisible();
  await expect(backdrop(page)).toHaveCount(0);
});

test("a backdrop follows its attachment version and disappears when the file is removed", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Fictional scenery studio");
  const original = await room(app, ws, "Backdrop tests", "direct");
  const file = await photo(app, ws, "Backdrop.png");
  storeMessage(app, original, "msg_picture", [file]);
  await app.call(
    "files.write",
    { path: file.name, base64: png(120, 60, 10), expect_version: file.version },
    ws,
  );
  await app.open(page, `/chat/${original.id}`, ws);
  await message(page, "msg_picture").click({ button: "right" });
  await page.getByRole("menuitem", { name: useBackdrop }).click();
  await expect.poll(() => backdrop(page).evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(80);
  await menu(page, "msg_picture").press("Enter");
  await page.getByRole("menuitem", { name: "Clear chat backdrop" }).press("Enter");
  await expect(backdrop(page)).toHaveCount(0);
  await menu(page, "msg_picture").press("Enter");
  await page.getByRole("menuitem", { name: useBackdrop }).press("Enter");
  await expect(backdrop(page)).toBeVisible();
  await app.call("files.remove", { path: file.name }, ws);
  await expect(backdrop(page)).toHaveCount(0);
});
