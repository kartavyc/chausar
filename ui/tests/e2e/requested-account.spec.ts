import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Conversation } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function request(app: Stage, ws: string, account?: string) {
  const when = account ? "Find the invoice in the work mailbox." : "Check my inbox for a receipt.";
  app.ai.turns.push({
    when,
    steps: [
      () => ({ tool: { name: "gmail.search", input: { query: "invoice", connection_id: account } } }),
      () => ({ text: "I need the mailbox to continue." }),
    ],
  });
  const chat = (await app.call("conversations.create", { title: "Invoice search" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  return "/chat/" + chat.id;
}
test("an account request stays in the original chat and offers direct sign-in from Home", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Repair a missing connection");
  const path = await request(app, ws);
  await app.open(page, path, ws);
  const connect = page.getByRole("button", { name: "Connect Gmail", exact: true });
  await expect(connect).toBeVisible();
  const draft = page.getByRole("textbox", { name: "Message Chausar" }).first();
  await draft.fill("I will finish the draft separately.");
  await connect.press("Enter");
  await expect(page).toHaveURL(/chat.*panel=connector.*gmail/);
  await expect(page.getByText(/Signing in for chat alone/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("request.png") });
  await page.getByRole("button", { name: "Set up a direct account" }).click();
  await expect(page.getByText("Choose Google setup file (.json)")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Back to task" }).click();
  await expect(draft).toHaveValue("I will finish the draft separately.");
  await expect(page).toHaveURL(app.url + path);
  await page.goto(app.url + "/");
  await connect.click();
  await expect(page.getByText(/Signing in for chat alone/)).toBeVisible();
  await page.getByRole("button", { name: "Back to task" }).click();
  await page.getByRole("link", { name: "See the conversation" }).click();
  await expect(page).toHaveURL(app.url + path);
  await expect(draft).toHaveValue("I will finish the draft separately.");
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
});
test("an expired named account never offers another mailbox or a new account as a repair", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Two mailboxes");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  const named = "con_work_" + ws;
  try {
    db.exec("PRAGMA busy_timeout=4000");
    for (const [id, state, name] of [
      [named, "expired", "work"],
      ["con_home_" + ws, "ready", "other"],
    ] as const) {
      const now = Date.now();
      db.prepare(
        "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,created_at,updated_at,account,last_ok_at) VALUES (?,?,'gmail',?,'oauth',?,'[]','{}',?,?,?,?)",
      ).run(
        id,
        ws,
        name,
        state,
        now,
        now,
        JSON.stringify({ name, id: name, email: name + "@example.invalid" }),
        now,
      );
    }
  } finally {
    db.close();
  }
  const path = await request(app, ws, named);
  await page.setViewportSize({ width: 390, height: 810 });
  await app.open(page, path, ws);
  const review = page.getByRole("button", { name: "Review sign-in" });
  await review.click();
  await expect(page.getByText("work@example.invalid", { exact: true })).toBeVisible();
  await expect(page.getByText("other@example.invalid", { exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Sign in again" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Connect another account" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Set up a direct account" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("repair.png") });
  await page.getByRole("button", { name: "Back to task" }).click();
  await app.call("connections.remove", { id: named }, ws);
  await expect(page.getByText(/This account is unavailable/)).toBeVisible();
  await expect(review).toHaveCount(0);
});

test("an agent can request private setup before a metered search, without doing a search or asking for a key in chat", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Supplier research");
  const when = "Use Exa to find independent stationery suppliers near Pune.";
  app.ai.turns.push({
    when,
    steps: [
      () => ({ tool: { name: "connections.request", input: { connector: "exa" } } }),
      () => ({ text: "I need Exa to look for suppliers. No search has run." }),
    ],
  });
  const chat = (await app.call("conversations.create", { title: "Supplier list" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(page.getByText(/Enter private details only in the connection window/)).toBeVisible();
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
  await expect(page.locator('input[type="password"]')).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("proactive.png"), animations: "disabled" });
  await page.getByRole("button", { name: "Connect Exa", exact: true }).click();
  await page.getByRole("button", { name: "Set up a direct account" }).click();
  const password = page.getByRole("dialog").locator('input[type="password"]');
  await expect(password).toBeVisible();
  await expect(page.getByRole("dialog").getByRole("button", { name: "Open Exa" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("private-form.png"), animations: "disabled" });
  await password.fill("example-only-unused");
  await page.keyboard.press("Escape");
  await expect(password).toHaveCount(0);
  await page.getByRole("button", { name: "Back to task" }).click();
  await expect(page.getByRole("textbox", { name: "Message Chausar" }).first()).toHaveValue("");
  const history = await app.call("messages.list", { conversation_id: chat.id }, ws);
  expect(JSON.stringify(history)).not.toContain("example-only-unused");
  expect(JSON.stringify(history)).not.toContain('"name":"exa.search"');
});
