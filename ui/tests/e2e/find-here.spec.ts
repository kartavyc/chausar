import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

import type { Conversation } from "../../src/contracts";

test("desktop find highlights the open chat and steps back through virtual history", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Gulmohar Florist");
  const c = (await app.call("conversations.create", { title: "Wedding orders" }, ws)) as Conversation;
  const other = (await app.call("conversations.create", { title: "Other orders" }, ws)) as Conversation;
  const send = async (chat: Conversation, text: string) =>
    (await app.call("messages.send", { conversation_id: chat.id, text }, ws)) as { message_id: string };
  const old = await send(
    c,
    "Packing details. ".repeat(240) + "\n\nOrder forty **Marigold** garlands for Sunday.",
  );
  for (let i = 0; i < 45; i++) await send(c, "Packing note " + i);
  const recent = await send(c, "The last marigold arrives at nine.");
  await send(other, "Marigold prices elsewhere");
  await app.call("messages.pin", { id: old.message_id, pinned: true }, ws);
  await page.addInitScript(
    ({ url, token }) => {
      Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      window.__CHAUSAR__ = { url, token, platform: "desktop" };
    },
    { url: app.url, token: app.token },
  );
  await app.open(page, `/chat/${c.id}`, ws);
  const log = page.getByRole("log");
  await expect(log.locator("#" + recent.message_id)).toBeAttached();
  await expect(log.locator("#" + old.message_id)).toHaveCount(0);
  const composer = page.locator("textarea[data-message]");
  await composer.fill("Unsent note");
  await composer.press("Meta+f");
  const find = page.getByRole("search", { name: "Find in this conversation" });
  const field = find.getByRole("searchbox", { name: "Words to find" });
  await expect(field).toBeFocused();
  await field.fill("MARIGOL");
  await expect(find.getByRole("status")).toHaveText("1 of 2 matches");
  const active = log.locator('[data-find-match="active"]');
  await expect(active).toHaveAttribute("id", recent.message_id);
  await expect(active).toBeInViewport();
  const highlights = () =>
    page.evaluate(() => Array.from(CSS.highlights.get("chat-find-active") ?? [], (range) => String(range)));
  await expect.poll(highlights).toEqual(["marigold"]);

  await field.press("Enter");
  await expect(find.getByRole("status")).toHaveText("2 of 2 matches");
  await expect(active).toHaveAttribute("id", old.message_id);
  await expect(active.getByText("Marigold", { exact: true })).toBeInViewport();
  await expect.poll(highlights).toEqual(["Marigold"]);
  await field.press("Shift+Enter");
  await expect(active).toHaveAttribute("id", recent.message_id);
  await field.press("ArrowUp");
  await expect(active).toHaveAttribute("id", old.message_id);
  await field.press("ArrowDown");
  await expect(active).toHaveAttribute("id", recent.message_id);
  await field.press("Escape");
  await expect(find).toBeHidden();
  await expect.poll(highlights).toEqual([]);
  await expect(composer).toHaveValue("Unsent note");
  await expect(page.getByRole("button", { name: "Find in this conversation" })).toBeFocused();

  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Chat tools", exact: true }).click();
  const pinned = page.getByRole("button", { name: "Pinned messages" });
  await pinned.click();
  const pins = page.getByRole("dialog", { name: "Pinned messages" });
  await expect(pins.getByRole("listitem")).toHaveCount(1);
  await expect(pins.getByText(/garlands for Sunday/)).toBeVisible();
  await pins.getByRole("link").click();
  await expect(page.getByRole("dialog", { name: "Chat tools" })).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp("message=" + old.message_id + "$"));
  await expect(log.locator("#" + old.message_id)).toBeInViewport();
});

test("find keeps the selected match in view when a long message arrives", async ({ app, page }) => {
  const ws = await app.workspace("Flower shop");
  const chat = (await app.call("conversations.create", { title: "Orders" }, ws)) as Conversation;
  const send = (text: string) => app.call("messages.send", { conversation_id: chat.id, text }, ws);
  await send("Peonies are ready.");
  await app.open(page, "/chat/" + chat.id, ws);
  const log = page.getByRole("log");
  await expect(log.getByText("Here is a short answer.")).toBeAttached();
  await page.getByRole("button", { name: "Find in this conversation" }).click();
  await page.getByRole("searchbox", { name: "Words to find" }).fill("Peonies");
  const active = log.locator('[data-find-match="active"]');
  await expect(active).toHaveText(/Peonies are ready/);
  await expect(active).toBeInViewport();

  const { message_id } = (await send("Late delivery update.\n\n" + "Packing details.\n\n".repeat(45))) as {
    message_id: string;
  };
  await expect(log.locator("#" + message_id)).toBeAttached();
  await expect(active).toBeInViewport();
});

test("Hindi find discards late answers and resets when another chat opens", async ({ app, page }) => {
  const ws = await app.workspace("फ़ूलों की दुकान");
  const make = async (title: string) =>
    (await app.call("conversations.create", { title }, ws)) as Conversation;
  const here = await make("दुकान की बातें");
  const other = await make("दूसरी बातचीत");
  await app.call("messages.send", { conversation_id: here.id, text: "रविवार को गेंदे की माला।" }, ws);
  await app.call("messages.send", { conversation_id: here.id, text: "गुलाब की पंखुड़ियाँ।" }, ws);
  await app.call("messages.send", { conversation_id: other.id, text: "दूसरे गुलाब।" }, ws);
  await page.addInitScript(
    ({ url, token }) => {
      Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
      window.__CHAUSAR__ = { url, token, platform: "desktop" };
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" }));
    },
    { url: app.url, token: app.token },
  );

  let release: (() => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let slow: string | undefined;
    socket.onMessage((raw) => {
      const { id, op, input } = JSON.parse(raw.toString());
      if (op === "messages.search" && input.query === "गेंदे") slow = id;
      server.send(raw);
    });
    server.onMessage((raw) => {
      if (slow !== undefined && JSON.parse(raw.toString()).id === slow) release = () => socket.send(raw);
      else socket.send(raw);
    });
  });
  await app.open(page, "/chat/" + here.id, ws);
  const opener = page.getByRole("button", { name: "इस बातचीत में खोजें" });
  await opener.press("Control+f");
  const find = page.getByRole("search", { name: "इस बातचीत में खोजें" });
  const field = find.getByRole("searchbox", { name: "खोजने के शब्द" });
  await field.fill("गेंदे");
  await expect.poll(() => !!release).toBe(true);
  await field.fill("गुलाब");
  await expect(find.getByRole("status")).toHaveText("1 में से 1 नतीजा");
  release?.();
  await expect(page.locator('[data-find-match="active"]')).toContainText("गुलाब की पंखुड़ियाँ");
  await expect
    .poll(() => page.evaluate(() => Array.from(CSS.highlights.get("chat-find-active") ?? [], String)))
    .toEqual(["गुलाब"]);
  await expect(find.getByRole("button", { name: "अगला नतीजा" })).toBeDisabled();
  await page.getByRole("button", { name: "बातचीत", exact: true }).click();
  await page.getByRole("link", { name: "दूसरी बातचीत", exact: true }).click();
  await expect(find).toBeHidden();
  await opener.press("Control+f");
  await expect(field).toHaveValue("");
});

test("older pins stay reachable and unpinning the oldest does not pull in another chat", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Archive");
  const make = (title: string) => app.call("conversations.create", { title }, ws) as Promise<{ id: string }>;
  const here = await make("Offers");
  const other = await make("Personal");
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  const id = (n: number) => "msg_" + here.id + "_" + n;
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    const add = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at,pinned) VALUES(?,?,?,'owner','complete',?,?,?,1)",
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    const now = Date.now();
    for (let n = 0; n <= 101; n++) {
      const text = n ? "Offer " + n : "Private quote";
      add.run(id(n), ws, n ? here.id : other.id, text, now + n, now + n);
      part.run(id(n), JSON.stringify({ type: "text", text }));
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await app.open(page, "/chat/" + here.id, ws);
  const show = page.getByRole("button", { name: "Pinned messages" });
  await show.click();
  const pins = page.getByRole("dialog", { name: "Pinned messages" });
  const entries = pins.getByRole("listitem");
  await expect(entries).toHaveCount(100);
  const older = pins.getByRole("button", { name: "Show older pins" });
  await older.press("Enter");
  await expect(entries).toHaveCount(101);
  await expect(older).toHaveCount(0);
  await expect(entries.last()).toContainText("Offer 1");
  await expect(pins.getByText("Private quote")).toHaveCount(0);
  await entries.last().getByRole("link").focus();
  await page.screenshot({ path: info.outputPath("oldest-pin.png") });
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(new RegExp("message=" + id(1) + "$"));
  await expect(page.getByRole("log").getByText("Offer 1", { exact: true })).toBeVisible();
  await app.call("messages.pin", { id: id(1), pinned: false }, ws);
  await page.reload();
  await show.click();
  await expect(entries).toHaveCount(100);
  await expect(entries.last()).toContainText("Offer 2");
  await expect(older).toHaveCount(0);
});

test("a full pin list recovers and a pin reaches beyond five thousand messages", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Order dispatch");
  const c = (await app.call("conversations.create", { title: "Dispatch records" }, ws)) as Conversation;
  const id = (n: number) => "msg_" + c.id + "_" + n;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  const last = 5050;
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    const add = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at,pinned) VALUES(?,?,?,'owner','complete',?,?,?,?)",
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    const start = Date.now() - last;
    for (let n = 1; n <= last; n++) {
      const text = "Parcel record " + n;
      const pinned = n === 1 || (n >= last - 19 && n < last);
      add.run(id(n), ws, c.id, text, start + n, start + n, Number(pinned));
      part.run(id(n), JSON.stringify({ type: "text", text }));
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await app.open(page, "/chat/" + c.id, ws);
  const row = (n: number) => page.locator("article#" + id(n));
  const choose = async (n: number, name: string) => {
    await row(n).hover();
    await row(n).getByRole("button", { name: "More for this message" }).click();
    await page.getByRole("menuitem", { name, exact: true }).click();
  };
  await choose(last, "Pin");
  await expect(page.getByText("Unpin a message before adding another.", { exact: true })).toBeVisible();
  await choose(last - 1, "Unpin");
  await expect(page.getByText("Message unpinned.", { exact: true })).toBeVisible();
  await choose(last, "Pin");
  await expect(page.getByText("Message pinned.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Pinned messages" }).click();
  const pins = page.getByRole("dialog", { name: "Pinned messages" });
  const entries = pins.getByRole("listitem");
  await expect(entries).toHaveCount(20);
  await expect(entries.first()).toContainText("Parcel record " + last);
  await expect(pins.getByText("Parcel record " + (last - 1), { exact: true })).toHaveCount(0);
  await entries.last().getByRole("link").click();
  await expect(row(1)).toBeInViewport({ timeout: 15_000 });
  await expect(row(1)).toContainText("Parcel record 1");
  await page.screenshot({ path: info.outputPath("recovered-pin.png") });
});
