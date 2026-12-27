import { mailbox } from "./mock-gmail";
import { createServer } from "node:http";
import { once } from "node:events";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Approval, Conversation, McpServer } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const target = "team@example.invalid";
const cc = "copy@example.invalid";
const bcc = "private@example.invalid";
const subject = "Packing slip";
const text = "Please verify [the size](https://example.invalid).";

async function request(app: Stage, ws: string, name: string, input: Record<string, unknown>) {
  const when = "Prepare the packing note for review.";
  app.ai.turns.push({
    when,
    steps: [() => ({ tool: { name, input } }), () => ({ text: "Review the email." })],
  });
  const { id } = (await app.call("conversations.create", { title: "Shipping" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: id, text: when }, ws);
  return "/chat/" + id;
}

async function pending(app: Stage, ws: string) {
  const [review] = (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
  if (!review) throw new Error("Missing the email review");
  return review;
}

test("Gmail review separates recipients from copies and a changed address needs a fresh decision", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Direct review");
  const connection_id = "con_work_" + ws;
  mailbox(app, ws, connection_id);
  const input = { to: target, cc, bcc, text, subject, connection_id };
  const path = await request(app, ws, "gmail.send", input);
  await app.open(page, path, ws);
  const review = page.getByRole("region", { name: "Gmail draft" });
  await expect(review).toBeVisible();
  await expect(review.getByText("To", { exact: true }).locator("..")).toHaveText("To" + target);
  await expect(review.getByText("Cc", { exact: true }).locator("..")).toHaveText("Cc" + cc);
  await expect(review.getByText("Bcc", { exact: true }).locator("..")).toHaveText("Bcc" + bcc);
  await expect(review).toContainText("office@example.invalid");
  await expect(review).toContainText(subject);
  await expect(review).toContainText(text);
  await expect(review.getByRole("link")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("direct.png") });
  const before = await pending(app, ws);
  expect(before.facts.recipient).toBe(target);
  expect(before.facts.recipients).toEqual([cc, bcc]);
  await page.getByRole("button", { name: "Edit first" }).click();
  const blind = "second@example.invalid";
  await page.getByRole("textbox", { name: "Bcc", exact: true }).fill(blind);
  await expect(review).toContainText(blind);
  await expect(review).not.toContainText(bcc);
  await expect(
    app.call(
      "approvals.answer",
      { id: before.id, approve: true, seen: before.facts.bound, input: { ...input, bcc: blind } },
      ws,
    ),
  ).rejects.toThrow("This has changed since you opened it");
  const to = "warehouse@example.invalid";
  await page.getByRole("textbox", { name: "To", exact: true }).fill(to);
  await expect(review).toContainText(to);
  await expect(review).not.toContainText(target);
  await expect(review).toContainText(cc);
  await expect(page.getByRole("button", { name: "Send it", exact: true })).toBeDisabled();
  // The original decision cannot approve a different recipient.
  await expect(
    app.call(
      "approvals.answer",
      { id: before.id, approve: true, seen: before.facts.bound, input: { ...input, to } },
      ws,
    ),
  ).rejects.toThrow("This has changed since you opened it");
  expect((await pending(app, ws)).id).toEqual(before.id);
  await page.getByRole("button", { name: "No", exact: true }).click();
  await expect(review).toHaveCount(0);
  expect(await app.call("approvals.get", { id: before.id }, ws)).toMatchObject({ state: "declined" });
});

test("a connected Gmail tool shows every copy in Hindi without assuming a sender or changing the call", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Connected review");
  const calls: unknown[] = [];
  const name = "COMPOSIO_MULTI_EXECUTE_TOOL";
  const server = createServer(async (req, res) => {
    if (req.method !== "POST") {
      res.writeHead(405).end();
      return;
    }
    let body = "";
    for await (const chunk of req) body += chunk;
    const message = JSON.parse(body);
    if (message.id === undefined) {
      res.writeHead(202).end();
      return;
    }
    if (message.method === "tools/call") calls.push(message.params.arguments);
    const result =
      message.method === "initialize"
        ? {
            protocolVersion: message.params.protocolVersion,
            capabilities: { tools: {} },
            serverInfo: { name: "local", version: "1" },
          }
        : message.method === "tools/list"
          ? {
              tools: [
                {
                  name,
                  description: "Request one action",
                  inputSchema: {
                    type: "object",
                    properties: { tools: { type: "array", items: { type: "object" } } },
                  },
                },
              ],
            }
          : { content: [{ type: "text", text: "Local fixture accepted the call" }] };
    res
      .writeHead(200, { "content-type": "application/json" })
      .end(JSON.stringify({ jsonrpc: "2.0", id: message.id, result }));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  try {
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("Missing local server");
    const { id } = (await app.call(
      "mcp.add",
      { name: "Studio", transport: { kind: "http", url: "http://127.0.0.1:" + address.port + "/mcp" } },
      ws,
    )) as McpServer;
    const checked = (await app.call("mcp.test", { id }, ws)) as McpServer;
    const tool = checked.tools.find((t) => t.name === name);
    if (!tool) throw new Error("Missing connected action");
    const input = {
      tools: [
        {
          tool_slug: "GMAIL_SEND_EMAIL",
          arguments: { recipient_email: target, cc: [cc], bcc: [bcc], body: text },
        },
      ],
    };
    const path = await request(app, ws, tool.tool, input);
    await page.setViewportSize({ width: 390, height: 840 });
    await page.addInitScript(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await app.open(page, path, ws);
    const review = page.getByRole("region", { name: "जुड़े हुए टूल से ईमेल भेजने का अनुरोध" });
    await expect(review).toBeVisible();
    for (const value of [
      target,
      cc,
      bcc,
      text,
      "विषय नहीं है",
      "सर्वर",
      "Studio",
      "गुप्त प्रतिलिपि (Bcc)",
      "पुष्टि नहीं कर सकता",
    ])
      await expect(review).toContainText(value);
    await expect(review.getByRole("link")).toHaveCount(0);
    await review.scrollIntoViewIfNeeded();
    expect(await review.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("connected.png") });
    expect(calls).toEqual([]);
    const before = await pending(app, ws);
    expect(before.facts.recipient).toBeFalsy();
    expect(before.facts.account).toBeFalsy();
    await page.getByRole("button", { name: "भेजें", exact: true }).first().click();
    await expect.poll(() => calls).toEqual([input]);
    await expect
      .poll(async () => await app.call("approvals.get", { id: before.id }, ws))
      .toMatchObject({ state: "done" });
    expect(calls).toEqual([input]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});

test("an inbox email cannot leave after the selected mailbox changed", async ({ app, page }) => {
  const ws = await app.workspace("Inbox review");
  const connection_id = "con_inbox_" + ws;
  mailbox(app, ws, connection_id);
  const input = {
    from: { connection_id },
    channel: "gmail",
    to: target,
    subject,
    text,
    key: "first-request",
  };
  const path = await request(app, ws, "inbox.send", input);
  await app.open(page, path, ws);
  const review = page.getByRole("region", { name: "Gmail draft" });
  await expect(review).toContainText("office@example.invalid");
  await expect(review).toContainText(target);
  const before = await pending(app, ws);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    db.prepare("UPDATE connections SET account=?,updated_at=? WHERE workspace_id=? AND id=?").run(
      JSON.stringify({ name: "New office", id: "other", email: "other@example.invalid" }),
      Date.now(),
      ws,
      connection_id,
    );
  } finally {
    db.close();
  }
  const approve = page.getByRole("button", { name: "Send it", exact: true });
  await approve.click();
  await expect(
    page.getByText("This has changed since you opened it. Read it again before you answer."),
  ).toBeVisible();
  await expect(review).toContainText("other@example.invalid");
  await expect(approve).toBeDisabled();
  const still = await pending(app, ws);
  expect(still.id).toEqual(before.id);
  expect(still.facts.bound).not.toEqual(before.facts.bound);
  await page.getByRole("button", { name: "No", exact: true }).click();
  await expect(review).toHaveCount(0);
  expect(await app.call("approvals.get", { id: before.id }, ws)).toMatchObject({ state: "declined" });
});
