import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { CDPSession, Locator, Page } from "@playwright/test";
import type { Conversation, File, Message, Part } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";
import { png } from "./pictures";

const words = "The paper boats are ready.";
const more = (row: Locator) => row.getByRole("button", { name: "More for this message" });
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const message = (page: Page, id: string) => page.locator(`article[id="${id}"]`);
const deleteDialog = (page: Page) => page.getByRole("dialog", { name: "Delete this message?" });

async function create(app: Stage, workspace: string, title: string, kind: "direct" | "group" = "direct") {
  return (await app.call("conversations.create", { title, kind }, workspace)) as Conversation;
}

function seed(app: Stage, chat: Conversation, parts: Part[], sender: "owner" | "chausar", suffix: string) {
  const id = `msg_${chat.id}_${suffix}`;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    const now = Date.now();
    db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES (?,?,?,?,'complete',?,?,?)",
    ).run(id, chat.workspace_id, chat.id, sender, parts.find((p) => p.type === "text")?.text ?? "", now, now);
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES (?,?,?)");
    parts.forEach((value, index) => part.run(id, index, JSON.stringify(value)));
  } finally {
    db.close();
  }
  return id;
}

async function setup(app: Stage, page: Page, { picture = false, later = false } = {}) {
  const ws = await app.workspace("Fictional paper boat studio");
  const chat = await create(app, ws, "Paper boat notes");
  const channel = await create(app, ws, "Boat workshop", "group");
  const parts: Part[] = [{ type: "text", text: words }];
  if (picture) {
    await pairMember(app, ws);
    const f = (await app.call("files.write", { path: "Paper boat.png", base64: png(80, 60) }, ws)) as File;
    parts.push({
      type: "file",
      file_id: f.id,
      name: f.name,
      mime: f.mime,
      size: f.size,
      version: f.version,
      sha256: f.sha256,
    });
  }
  const id = seed(app, chat, parts, "owner", "source");
  const first = later
    ? seed(app, chat, [{ type: "text", text: "First reply about the boats." }], "chausar", "first")
    : undefined;
  if (later) seed(app, chat, [{ type: "text", text: "Later reply with the tally." }], "chausar", "later");
  await app.open(page, "/chat/" + chat.id, ws);
  const row = message(page, id);
  await expect(row).toBeVisible();
  await expect(more(row)).toBeVisible();
  const get = async () => (await app.call("messages.get", { id }, ws)) as Message;
  return { ws, chat, channel, id, row, first, get };
}

async function touchStart(touch: CDPSession, target: Locator) {
  await target.scrollIntoViewIfNeeded();
  const box = await target.boundingBox();
  if (!box) throw new Error("The message is outside the rendered transcript");
  const point = { x: Math.round(box.x + box.width / 2), y: Math.round(box.y + box.height / 2) };
  await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [point] });
  return point;
}

async function hold(page: Page, touch: CDPSession, target: Locator) {
  await touchStart(touch, target);
  try {
    await expect(item(page, "Copy message")).toBeVisible();
  } finally {
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  }
  await expect(item(page, "Copy message")).toBeVisible();
}

async function clipboardAndVoice(page: Page) {
  await page.addInitScript(() => {
    const output = { copied: "", speech: [] as string[], stops: 0 };
    Object.assign(window, { messageMenuOutput: output });
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (text: string) => {
          output.copied = text;
        },
      },
    });
    Object.defineProperty(window, "SpeechSynthesisUtterance", {
      value: class {
        constructor(public text: string) {}
      },
    });
    Object.defineProperty(window, "speechSynthesis", {
      value: {
        getVoices: () => [{ name: "Local", lang: "en-IN", localService: true }],
        speak: (entry: SpeechSynthesisUtterance) => {
          output.speech.push(entry.text);
          entry.onstart?.({} as SpeechSynthesisEvent);
        },
        cancel: () => {
          output.stops++;
        },
        addEventListener: () => {},
        removeEventListener: () => {},
      },
    });
  });
}

async function output(page: Page) {
  return page.evaluate(
    () =>
      (
        window as unknown as {
          messageMenuOutput: { copied: string; speech: string[]; stops: number };
        }
      ).messageMenuOutput,
  );
}

test.describe("message actions on a phone", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 360, height: 740 } });

  test("a hold opens the same actions, including a reaction, backdrop, forwarding review and reply", async ({
    app,
    page,
  }) => {
    await clipboardAndVoice(page);
    const { ws, channel, row, get } = await setup(app, page, { picture: true });
    const touch = await page.context().newCDPSession(page);
    const body = row.getByText(words, { exact: true });

    await hold(page, touch, row.getByRole("img", { name: "Paper boat.png" }));
    await expect(page.getByRole("dialog")).toHaveCount(0);
    for (const name of ["React", "Reply", "Pin", "Continue separately from here", "Read aloud", "Delete"]) {
      await expect(item(page, name)).toBeVisible();
    }
    await item(page, "React").tap();
    await item(page, "👍").tap();
    await expect.poll(async () => (await get()).reactions).toMatchObject([{ emoji: "👍" }]);

    await hold(page, touch, body);
    await item(page, "Pin").tap();
    await expect.poll(async () => (await get()).pinned).toBe(true);
    await hold(page, touch, body);
    await expect(item(page, "Unpin")).toBeVisible();
    await item(page, "Use as chat backdrop").tap();
    await expect(page.locator("[data-chat-backdrop]")).toBeVisible();

    await hold(page, touch, body);
    await item(page, "Forward to channel").tap();
    const forward = page.getByRole("dialog", { name: "Forward to channel" });
    await forward.getByRole("combobox", { name: "Destination channel" }).tap();
    await page.getByRole("option", { name: channel.title }).tap();
    await forward.getByRole("button", { name: "Review message" }).tap();
    await expect(forward.getByRole("region", { name: "Forward preview" })).toContainText(words);
    await forward.getByRole("button", { name: "Cancel" }).tap();
    await expect(forward).toHaveCount(0);
    await expect(app.call("messages.list", { conversation_id: channel.id }, ws)).resolves.toEqual([]);

    await hold(page, touch, body);
    await item(page, "Copy message").tap();
    await expect.poll(async () => (await output(page)).copied).toBe(words);

    await hold(page, touch, body);
    await item(page, "Read aloud").tap();
    await expect.poll(async () => (await output(page)).speech).toEqual([words]);
    const stops = (await output(page)).stops;
    await hold(page, touch, body);
    await item(page, "Stop reading").tap();
    await expect(page.getByRole("group", { name: "Message playback" })).toHaveCount(0);
    expect((await output(page)).stops).toBeGreaterThan(stops);

    await hold(page, touch, body);
    await item(page, "Reply").tap();
    await expect(page.getByText("Replying to", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Do not reply to this" })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  });

  test("moving or cancelling a touch leaves selection and deletion under explicit control", async ({
    app,
    page,
  }) => {
    await clipboardAndVoice(page);
    const { ws, chat, row, get } = await setup(app, page);
    const touch = await page.context().newCDPSession(page);
    const body = row.getByText(words, { exact: true });

    const point = await touchStart(touch, body);
    await touch.send("Input.dispatchTouchEvent", {
      type: "touchMove",
      touchPoints: [{ x: point.x, y: point.y + 40 }],
    });
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await touchStart(touch, body);
    await touch.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
    await page.waitForTimeout(800);
    await expect(page.getByRole("menu")).toHaveCount(0);

    await hold(page, touch, body);
    await expect(item(page, "Forward to channel")).toHaveCount(0);
    await item(page, "Select text").tap();
    const selection = page.getByRole("dialog", { name: "Select text" });
    const text = selection.getByRole("textbox", { name: "Message text" });
    await expect(text).toHaveValue(words);
    await expect(text).toHaveAttribute("readonly");
    await text.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(4, 15));
    expect(
      await text.evaluate((el: HTMLTextAreaElement) => el.value.slice(el.selectionStart, el.selectionEnd)),
    ).toBe("paper boats");
    await selection.getByRole("button", { name: "Cancel" }).tap();
    await expect(selection).toHaveCount(0);
    expect((await output(page)).copied).toBe("");

    await hold(page, touch, body);
    await item(page, "Delete").tap();
    const confirm = deleteDialog(page);
    await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
    await confirm.getByRole("button", { name: "Cancel" }).tap();
    await expect(confirm).toHaveCount(0);
    await expect(row).toBeVisible();
    await expect(get()).resolves.toMatchObject({ state: "complete" });

    await hold(page, touch, body);
    await item(page, "Delete").tap();
    await confirm.getByRole("button", { name: "Delete", exact: true }).tap();
    await expect(row).toHaveCount(0);
    await expect(app.call("messages.list", { conversation_id: chat.id }, ws)).resolves.toEqual([]);
  });

  test("marking from a specific reply survives read-through and branch copies only through the chosen row", async ({
    app,
    page,
  }) => {
    const { ws, chat, first, row } = await setup(app, page, { later: true });
    const touch = await page.context().newCDPSession(page);
    const unread = async () =>
      ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).unread;
    await expect.poll(unread).toBe(0);

    await hold(page, touch, message(page, first!).getByText("First reply about the boats."));
    await item(page, "Mark as unread").tap();
    await expect.poll(unread).toBe(2);
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    // Read-through waits 150ms after focus before advancing a visible transcript.
    await page.waitForTimeout(300);
    expect(await unread()).toBe(2);

    await hold(page, touch, row.getByText(words));
    await item(page, "Continue separately from here").tap();
    await expect(page).not.toHaveURL(app.url + "/chat/" + chat.id);
    await expect(page.getByRole("heading", { name: "Paper boat notes (branch)" })).toBeVisible();
    await expect(page.getByRole("article").getByText(words)).toBeVisible();
    await expect(page.getByText("First reply about the boats.")).toHaveCount(0);
    expect(await unread()).toBe(2);
  });
});

test("desktop keyboard reaches the message actions and can immediately reopen More after Forward", async ({
  app,
  page,
}) => {
  await clipboardAndVoice(page);
  const { row, first, get } = await setup(app, page, { picture: true, later: true });
  const opener = more(row);
  await opener.focus();
  await page.keyboard.press("Enter");
  for (const name of [
    "React",
    "Reply",
    "Copy message",
    "Select text",
    "Pin",
    "Read aloud",
    "Forward to channel",
    "Use as chat backdrop",
    "Continue separately from here",
    "Delete",
  ]) {
    await expect(item(page, name)).toBeVisible();
  }
  await page.keyboard.press("End");
  await expect(item(page, "Delete")).toBeFocused();
  await page.keyboard.press("Home");
  await expect(item(page, "React")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(item(page, "👍")).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(item(page, "React")).toBeFocused();
  await item(page, "Forward to channel").press("Enter");
  await expect(page.getByRole("dialog", { name: "Forward to channel" })).toBeVisible();
  await page.keyboard.press("Escape");
  await opener.press("Enter");
  await expect(item(page, "Use as chat backdrop")).toBeVisible();

  await page.keyboard.press("End");
  await expect(item(page, "Delete")).toBeFocused();
  await page.keyboard.press("Enter");
  const confirm = deleteDialog(page);
  await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(confirm).toHaveCount(0);
  await expect(opener).toBeFocused();
  await expect(get()).resolves.toMatchObject({ state: "complete" });

  await page.keyboard.press("Enter");
  await item(page, "Copy message").press("Enter");
  await expect.poll(async () => (await output(page)).copied).toBe(words);

  await expect(opener).toBeFocused();
  await more(message(page, first!)).press("Enter");
  await expect(item(page, "Mark as unread")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(more(message(page, first!))).toBeFocused();
});
