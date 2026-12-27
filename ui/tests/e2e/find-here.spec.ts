import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

type Message = { id: string; sender: { kind: string } };

test("words said in one conversation can be found there, and its pinned messages listed", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Gulmohar Florist");
  const c = (await app.call("conversations.create", {}, ws)) as { id: string };
  const other = (await app.call("conversations.create", {}, ws)) as { id: string };
  await app.call(
    "messages.send",
    { conversation_id: c.id, text: "Order forty marigold garlands for Sunday. The van comes at nine" },
    ws,
  );
  await app.call("messages.send", { conversation_id: other.id, text: "Marigold prices elsewhere" }, ws);
  const said = (await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[];
  const van = said.find((m) => m.sender.kind === "owner");
  await app.call("messages.pin", { id: van?.id, pinned: true }, ws);
  await app.open(page, `/chat/${c.id}`, ws);

  await page.getByRole("button", { name: "Find in this conversation" }).click();
  const find = page.getByRole("dialog", { name: "Find in this conversation" });
  await page.keyboard.type("marigold");
  await expect(find.getByRole("listitem")).toHaveCount(1);
  await expect(find.getByText("elsewhere")).toHaveCount(0);
  await find.getByRole("link").first().click();
  await expect(find).toBeHidden();
  await expect(page).toHaveURL(/\?message=/);

  await page.getByRole("button", { name: "Pinned messages" }).click();
  const pins = page.getByRole("dialog", { name: "Pinned messages" });
  await expect(pins.getByRole("listitem")).toHaveCount(1);
  await expect(pins.getByText(/The van comes at nine/)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(pins).toBeHidden();
  await expect(page.getByRole("button", { name: "Pinned messages" })).toBeFocused();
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
