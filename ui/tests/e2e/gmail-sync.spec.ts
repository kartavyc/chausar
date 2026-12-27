import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { expect, test } from "./fixtures";

test("a verified Gmail chat link offers direct inbox setup without creating a second connection", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Orchard Studio");
  const server = (await app.call(
    "mcp.add",
    { name: "Composio Connect", transport: { kind: "http", url: "https://connect.composio.dev/mcp" } },
    ws,
  )) as { id: string };
  const calls: string[] = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: msg.id, ok }));
      if (msg.op === "mcp.list") return reply([{ ...server, state: "ready", signed_in: true }]);
      if (msg.op === "mcp.app_linked") {
        calls.push(msg.op);
        return reply(msg.input.app === "gmail" && msg.input.id === server.id);
      }
      if (
        [
          "connections.start",
          "connections.finish",
          "mcp.sign_in",
          "inbox.send",
          "mcp.test",
          "mcp.app_sign_in",
        ].includes(msg.op)
      ) {
        calls.push(msg.op);
        return reply(null);
      }
      host.send(raw);
    });
    host.onMessage((raw) => socket.send(raw));
  });
  await app.open(page, "/connections?panel=connector:gmail", ws);
  const card = page.getByRole("region", { name: "Gmail inbox sync" });
  await expect(card).toContainText("A chat connection alone");
  expect(calls).toEqual([]);
  await page.getByRole("button", { name: "Check Gmail access" }).click();
  await expect(card).toContainText("Gmail is linked for chat");
  await expect(card).toContainText("Orchard Studio");
  await page.screenshot({ path: info.outputPath("gmail-chat.png") });
  await page.keyboard.press("Escape");
  await page.getByText("Inbox", { exact: true }).first().click();
  await expect(page.getByRole("heading", { name: "Inbox", exact: true })).toBeVisible();
  await expect(card).toContainText("Gmail is linked for chat");
  await page.screenshot({ path: info.outputPath("gmail-inbox.png") });
  await card.getByRole("button", { name: "Set up Gmail sync" }).click();
  const setup = page.getByRole("dialog", { name: "Connect Gmail" });
  await expect(setup.getByText("Choose Google setup file (.json)")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(setup).toHaveCount(0);
  expect(calls).toEqual(["mcp.app_linked"]);
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
  expect(await app.call("mcp.list", {}, ws)).toHaveLength(1);
});

test("an incomplete setup is continued from inbox settings instead of starting over", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Pending mail");
  await app.call("connections.start", { connector: "gmail" }, ws);
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/inbox", ws);
  await page.getByRole("button", { name: "Inbox settings" }).click();
  const settings = page.getByRole("dialog", { name: "Inbox settings" });
  await expect(settings.getByText("Finish Google sign-in to start sync.")).toBeVisible();
  await expect(settings.getByRole("button", { name: "Set up Gmail sync" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("pending.png") });
  await settings.getByRole("button", { name: "Manage Gmail" }).click();
  await page.getByRole("button", { name: "Continue setup" }).click();
  await expect(page.getByRole("dialog", { name: "Connect Gmail" })).toBeVisible();
  expect(await app.call("connections.list", {}, ws)).toHaveLength(1);
});

test("only a completed Gmail poll sets the inbox timestamp and older gaps remain visible", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio direct"),
    other = await app.workspace("Other studio");
  const id = "con_direct_" + ws;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    const now = Date.now();
    // A local row with no credential or poll job. A direct tool already worked.
    db.prepare(
      `INSERT INTO connections(id, workspace_id, connector,label,method,state,scopes,config,account,created_at,updated_at,last_ok_at,cursor)
                  VALUES (?,?, 'gmail', 'Studio','oauth','ready','[]','{}',?,?,?,?,?)`,
    ).run(
      id,
      ws,
      JSON.stringify({ name: "Studio", id: "fixture", email: "studio@example.test" }),
      now,
      now,
      now,
      JSON.stringify({ history_id: "123" }),
    );
    await app.open(page, "/inbox", ws);
    const card = page.getByRole("region", { name: "Gmail inbox sync" });
    await expect(card).toContainText("Waiting for the first inbox check");
    await expect(card).not.toContainText("Inbox checked");
    db.prepare("UPDATE connections SET cursor=? WHERE id=?").run(
      JSON.stringify({ history_id: "456", gap_at: now - 86400000, checked_at: now - 750000 }),
      id,
    );
    await page.reload();
    await expect(card).toContainText("Sync delayed");
    await expect(card).toContainText("Some older messages may be missing.");
    await expect(card).toContainText("studio@example.test");
    await page.screenshot({ path: info.outputPath("gmail-gap.png") });
    db.prepare("UPDATE connections SET cursor=? WHERE id=?").run(
      JSON.stringify({ history_id: "789", gap_at: now - 86400000, checked_at: now }),
      id,
    );
    await page.reload();
    await expect(card).toContainText("Inbox checked");
    await expect(card).toContainText("Some older messages may be missing.");
    expect(await app.call("connections.gmail_status", {}, other)).toEqual([]);
    expect(JSON.stringify(await app.call("connections.gmail_status", {}, ws))).not.toMatch(
      /history_id|studio@example/,
    );
  } finally {
    db.close();
  }
});

test("an empty inbox never asks for an impossible selection and only offers clearing an active search", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Empty workspace");
  await app.open(page, "/inbox", ws);
  const choose = page.getByText("Choose a conversation", { exact: true });
  const setup = page.getByRole("button", { name: "Set up Gmail sync" });
  const clear = page.getByRole("button", { name: "Clear search" });
  await expect(setup).toBeVisible();
  await expect(choose).toHaveCount(0);
  await expect(clear).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Clear filters" })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search conversations" }).fill("No matches");
  await expect(clear).toBeVisible();
  await expect(setup).toHaveCount(0);
  await clear.click();
  await expect(setup).toBeVisible();
  await page.getByRole("radio", { name: "Reminders" }).click();
  await expect(page.getByText("No reminders yet")).toBeVisible();
  await expect(choose).toHaveCount(0);
  await expect(setup).toHaveCount(0);
});
