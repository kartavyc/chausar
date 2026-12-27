import { createServer } from "node:http";
import { createServer as imap, type Server } from "node:net";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";
import { lostEmail } from "./uncertain-email";

async function listen(server: Server) {
  return new Promise<number>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const endpoint = server.address();
      if (endpoint && typeof endpoint !== "string") resolve(endpoint.port);
    });
  });
}

test("Outlook checks one original message, keeps a rewritten ID open, and accepts exact proof in Hindi", async ({
  app,
  page,
  browser,
}, info) => {
  const ws = await app.workspace("Hiring desk");
  const calls: string[] = [];
  let match = false,
    mid = "";
  const server = createServer((req, res) => {
    res.setHeader("content-type", "application/json");
    if (req.method === "GET" && req.url === "/v1/models") return res.end('{"data":[]}');
    const url = new URL(req.url!, "http://127.0.0.1");
    // The engine may prime the incoming mailbox independently of any Sent check.
    if (req.method === "GET" && url.pathname === "/me/mailFolders/inbox/messages/delta")
      return res.end(JSON.stringify({ value: [] }));
    calls.push(req.method + " " + url.pathname);
    if (url.pathname === "/me")
      return res.end(JSON.stringify({ id: "office", mail: "office@example.invalid" }));
    if (
      url.pathname === "/me/mailFolders/sentitems/messages" &&
      url.searchParams.get("$filter") === "internetMessageId eq '" + mid + "'"
    ) {
      const message = match ? mid : "<rewritten@example.invalid>";
      return res.end(
        JSON.stringify({
          value: [
            {
              id: "found",
              conversationId: "thread",
              isDraft: false,
              internetMessageId: message,
              internetMessageHeaders: [{ name: "Message-ID", value: message }],
            },
          ],
        }),
      );
    }
    res.statusCode = 404;
    res.end("{}");
  });
  const port = await listen(server);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    // Put a made-up bearer in the throwaway vault. Both adapters use this same loopback server.
    const { connection_id: account } = (await app.call(
      "connections.start",
      {
        connector: "openai",
        config: { base_url: "http://127.0.0.1:" + port },
        values: { token: "fake-local" },
      },
      ws,
    )) as { connection_id: string };
    db.prepare("UPDATE connections SET connector='outlook',label='Office',account=? WHERE id=?").run(
      JSON.stringify({ name: "Desk", id: "office", email: "office@example.invalid" }),
      account,
    );
    const m = await lostEmail(app, ws, "outlook", account);
    mid = "<" + m.id + "@example.invalid>";
    const path = "/inbox?t=" + m.thread_id;
    await app.open(page, path, ws);
    const button = page.getByRole("button", { name: "Check Sent", exact: true });
    await expect(button).toBeVisible();
    const pairing = (await app.call("devices.pair_start", {
      name: "Guest",
      role: "viewer",
      workspaces: [ws],
    })) as { code: string };
    const paired = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: pairing.code, name: "Guest" }),
    });
    const { ok } = (await paired.json()) as { ok: { token: string } };
    const viewer = await browser.newPage();
    try {
      await viewer.goto(app.url + "/#token=" + ok.token);
      await expect(viewer.locator("main").first()).toBeVisible();
      await viewer.goto(app.url + path);
      await expect(viewer.getByText(/Ask the owner to check Sent/)).toBeVisible();
      await expect(viewer.getByRole("button", { name: "Check Sent" })).toHaveCount(0);
      await expect(viewer.getByRole("textbox", { name: "Reply", exact: true })).toHaveCount(0);
    } finally {
      await viewer.close();
    }
    expect(calls).toEqual([]);
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await reply.fill(m.text);
    const send = page.getByRole("button", { name: "Send new reply", exact: true });
    await expect(send).toBeDisabled();
    await expect(page.getByText(/This matches the email above/)).toBeVisible();
    await button.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByText(/Outlook can take time or change the message ID/)).toBeVisible();
    await expect(page.getByText(/receipt in Activity/)).toBeVisible();
    await expect(send).toBeDisabled();
    await expect(reply).toHaveValue(m.text);
    await page.screenshot({ path: info.outputPath("outlook-unknown.png") });
    await reply.fill("Is the meeting room accessible?");
    await expect(send).toBeEnabled();
    await page.setViewportSize({ width: 390, height: 844 });
    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi", scheme: "dark" }));
    });
    await page.reload();
    const again = page.getByRole("button", { name: "भेजे गए ईमेल जाँचें", exact: true });
    await again.click();
    await expect(page.getByText(/Outlook को समय/)).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.getByText(/अगर नतीजा पक्का/).evaluate((el) => el.scrollIntoView({ block: "center" }));
    await page.screenshot({ path: info.outputPath("outlook-unknown-hi.png") });
    match = true;
    await again.click();
    await expect(again).toHaveCount(0);
    expect(
      db
        .prepare(
          "SELECT o.state,m.external_id,r.state AS receipt FROM inbox_outbox o JOIN inbox_messages m ON o.id=m.id JOIN receipts r ON o.receipt_id=r.id WHERE o.id=?",
        )
        .get(m.id),
    ).toMatchObject({ state: "sent", external_id: "found", receipt: "confirmed" });
    expect(calls).toEqual(Array(3).fill(["GET /me", "GET /me/mailFolders/sentitems/messages"]).flat());
    await page.screenshot({ path: info.outputPath("outlook-confirmed-hi.png") });
  } finally {
    db.close();
    server.closeAllConnections();
    server.close();
  }
});

test("IMAP uses a read-only header check and accepts only a decision made by the owner in Activity", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Team interviews");
  const seen: string[] = [];
  let mid = "";
  const server = imap((socket) => {
    socket.write("* OK Local\r\n");
    let data = "";
    socket.on("data", (part) => {
      data += part.toString();
      while (data.includes("\r\n")) {
        const end = data.indexOf("\r\n");
        const line = data.slice(0, end);
        data = data.slice(end + 2);
        const space = line.indexOf(" ");
        const tag = line.slice(0, space),
          cmd = line.slice(space + 1);
        let response = "";
        if (cmd.startsWith("LIST ")) response = '* LIST (\\Sent) "/" "Sent Items"\r\n';
        else if (cmd === "EXAMINE INBOX") response = "* OK [UIDVALIDITY 6] ok\r\n* OK [UIDNEXT 1] ok\r\n";
        else if (cmd.startsWith("UID SEARCH ")) {
          seen.push(cmd);
          response = "* SEARCH 16\r\n";
        } else if (cmd.startsWith("UID FETCH ")) {
          seen.push(cmd);
          const h = "Message-ID: <another-" + mid.slice(1) + "\r\n\r\n";
          response =
            "* 2 FETCH (UID 16 FLAGS () BODY[HEADER.FIELDS (MESSAGE-ID)] {" +
            h.length +
            "}\r\n" +
            h +
            ")\r\n";
        } else if (!cmd.startsWith("LOGIN ") && cmd !== "LOGOUT" && cmd !== 'EXAMINE "Sent Items"')
          seen.push(cmd);
        socket.write(response + tag + " OK done\r\n");
        if (cmd === "LOGOUT") socket.end();
      }
    });
  });
  const port = await listen(server);
  try {
    const step = (await app.call(
      "connections.start",
      { connector: "mail", config: { plain: true, poll_seconds: 999 } },
      ws,
    )) as { connection_id: string };
    const account = step.connection_id;
    await app.call(
      "connections.finish",
      {
        connection_id: account,
        values: {
          address: "office@example.invalid",
          imap_host: "127.0.0.1",
          imap_port: String(port),
          smtp_host: "127.0.0.1",
          smtp_port: "1",
          password: "fictional",
        },
      },
      ws,
    );
    const m = await lostEmail(app, ws, "mail", account);
    mid = "<" + m.id + "@example.invalid>";
    await app.open(page, "/inbox?t=" + m.thread_id, ws);
    const button = page.getByRole("button", { name: "Check Sent", exact: true });
    await expect(button).toBeVisible();
    expect(seen).toEqual([]);
    await button.click();
    await expect(page.getByText(/Some mailboxes save copies late/)).toBeVisible();
    await expect(page.getByText("Sent · office@example.invalid")).toBeVisible();
    await page.screenshot({ path: info.outputPath("imap-review.png") });
    await page.getByRole("button", { name: "View receipt" }).click();
    await page.getByRole("button", { name: "Yes, it happened" }).click();
    await expect(button).toHaveCount(0);
    await expect
      .poll(() => app.call("inbox.thread", { id: m.thread_id }, ws))
      .toMatchObject({ sent_checks: [], messages: [{ delivery: "sent" }] });
    expect(seen).toEqual([
      'UID SEARCH HEADER Message-ID "' + mid + '"',
      "UID FETCH 16 (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
    ]);
  } finally {
    server.close();
  }
});
