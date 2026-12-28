import type { Approval, Conversation, McpServer, Message, RequestedTool } from "../../src/contracts";
import { expect, test, KEYS } from "./fixtures";
import { namedAccounts } from "./named-accounts";

test("declining a message sends nothing and approving an edit preserves the original thread and account", async ({
  fresh: app,
  page,
}) => {
  const name = "slack_send_message";
  const text = { type: "string" };
  const { server, calls, received, url } = await namedAccounts({
    name,
    description: "Send a message in a channel",
    inputSchema: {
      type: "object",
      properties: { channelId: text, message: text, thread_ts: text },
      required: ["channelId", "message"],
    },
  });
  try {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Review drafts");
    const parent = (await app.call(
      "mcp.add",
      { name: "Desk", transport: { kind: "http", url } },
      ws,
    )) as McpServer;
    const { id } = (await app.call(
      "mcp.add_account",
      { id: parent.id, label: "Team", token: "local-first" },
      ws,
    )) as McpServer;
    await app.call("mcp.test", { id }, ws);
    await app.call("mcp.classify", { id, tool: name, effect: "send" }, ws);
    const chat = (await app.call("conversations.create", { title: "Announcements" }, ws)) as Conversation;
    const agent_id = chat.agent_ids[0];
    await app.call("agents.update", { id: agent_id, autonomy: "suggest" }, ws);
    const choices = (await app.call("messages.tool_choices", { agent_id }, ws)) as RequestedTool[];
    const request = choices.find((t) => t.server_id === id)!;
    expect(request).toMatchObject({ effect: "send" });
    const draft = { channelId: "C-one", message: "Draft for team", thread_ts: "122.345" };
    const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
    const ask = async (when: string) => {
      const done = "Reviewed request: " + when;
      let proposed = false;
      app.ai.turns.push({
        when,
        steps: [
          () => {
            // A follow-up about the decision must not propose the same action.
            if (proposed) return { text: done };
            proposed = true;
            return { tool: { name: request.tool, input: draft } };
          },
          () => ({ text: done }),
        ],
      });
      await app.call("messages.send", { conversation_id: chat.id, text: when, requested_tool: request }, ws);
      await expect
        .poll(async () => (await pending()).map((a) => a.tool), { timeout: 15000 })
        .toEqual([request.tool]);
      await expect
        .poll(async () => {
          const rows = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
          return rows.some(
            (row) =>
              row.state === "complete" &&
              row.parts.some((part) => part.type === "text" && part.text === done),
          );
        })
        .toBe(true);
      await app.open(page, "/approvals", ws);
      await expect(page.getByText(draft.message, { exact: true }).first()).toBeVisible();
    };
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await ask("Draft the team announcement");
    await button("No").click();
    await expect.poll(pending).toHaveLength(0);
    expect(received).toEqual([]);
    await ask("Draft the update again");
    await button("Edit first").click();
    await page.getByRole("textbox", { name: "Chat channel", exact: true }).fill("C-two");
    await page.getByRole("textbox", { name: "Message", exact: true }).fill("Reviewed announcement");
    await expect(page.getByText("Reviewed announcement", { exact: true }).first()).toBeVisible();
    expect(calls).toEqual([]);
    await button("Send it").click();
    await expect.poll(() => received).toHaveLength(1);
    expect(received).toMatchObject([
      { name, arguments: { ...draft, channelId: "C-two", message: "Reviewed announcement" } },
    ]);
    await page.reload();
    await expect.poll(pending).toHaveLength(0);
    expect(calls).toEqual(["Bearer local-first"]);
  } finally {
    server.close();
  }
});

test("removing one nested Composio action approves only the remaining batch", async ({
  fresh: app,
  page,
}) => {
  const name = "COMPOSIO_MULTI_EXECUTE_TOOL";
  const { server, calls, received, url } = await namedAccounts({
    name,
    description: "Run the selected actions",
    inputSchema: {
      type: "object",
      properties: {
        session_id: { type: "string" },
        sync_response_to_workbench: { type: "boolean" },
        tools: { type: "array", items: { type: "object" } },
      },
      required: ["tools"],
    },
  });
  try {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Review batch actions");
    const parent = (await app.call(
      "mcp.add",
      { name: "Batch Desk", transport: { kind: "http", url } },
      ws,
    )) as McpServer;
    const account = (await app.call(
      "mcp.add_account",
      { id: parent.id, label: "Team", token: "local-first" },
      ws,
    )) as McpServer;
    const checked = (await app.call("mcp.test", { id: account.id }, ws)) as McpServer;
    const tool = checked.tools.find((candidate) => candidate.name === name);
    if (!tool) throw new Error("Missing the local batch tool");

    const email = {
      tool_slug: "GMAIL_SEND_EMAIL",
      arguments: {
        recipient_email: "dispatch@example.invalid",
        cc: ["copy@example.invalid"],
        subject: "Dispatch schedule",
        body: "The cartons are ready for pickup.",
        thread_id: "dispatch-thread",
      },
    };
    const removed = {
      tool_slug: email.tool_slug,
      arguments: {
        recipient_email: "archive@example.invalid",
        subject: "Archive copy",
        body: "The draft schedule is attached.",
      },
    };
    const slack = {
      tool_slug: "SLACK_SEND_MESSAGE",
      arguments: { channel: "C-DISPATCH", text: "Pickup is at noon.", thread_ts: "122.345" },
    };
    const input = {
      session_id: "synthetic-session",
      sync_response_to_workbench: false,
      tools: [email, removed, slack],
    };
    const retained = { ...input, tools: [email, slack] };
    const chat = (await app.call("conversations.create", { title: "Dispatch" }, ws)) as Conversation;
    await app.call("agents.update", { id: chat.agent_ids[0], autonomy: "suggest" }, ws);
    const when = "Prepare the dispatch batch for review";
    const done = "The dispatch batch is ready for review.";
    let proposed = false;
    app.ai.turns.push({
      when,
      steps: [
        () => {
          if (proposed) return { text: done };
          proposed = true;
          return { tool: { name: tool.tool, input } };
        },
        () => ({ text: done }),
      ],
    });
    await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
    const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
    await expect.poll(pending, { timeout: 15000 }).toMatchObject([{ tool: tool.tool, effect: "admin" }]);
    const [approval] = await pending();
    if (!approval) throw new Error("Missing the batch approval");

    await app.open(page, "/approvals", ws);
    const review = page.getByRole("region", { name: "Connected tool actions", exact: true });
    const actions = review.getByRole("listitem");
    await expect(actions).toHaveCount(3);
    await expect(actions.nth(1)).toContainText(removed.arguments.body);
    await page.getByRole("button", { name: "Choose actions", exact: true }).click();
    const choices = page.getByRole("group", { name: "Actions to include", exact: true });
    const remove = choices.getByRole("checkbox", { name: removed.arguments.recipient_email });
    await expect(remove).toBeChecked();
    await remove.uncheck();
    await expect(choices.getByRole("status")).toContainText("Removed 1 of 3");

    await expect(actions).toHaveCount(2);
    for (const value of [
      email.arguments.recipient_email,
      ...email.arguments.cc,
      email.arguments.subject,
      email.arguments.body,
    ]) {
      await expect(actions.nth(0)).toContainText(value);
    }
    await expect(actions.nth(1)).toContainText(slack.arguments.channel);
    await expect(actions.nth(1)).toContainText(slack.arguments.text);
    await expect(review).not.toContainText(removed.arguments.recipient_email);
    await expect(review).not.toContainText(removed.arguments.body);
    expect(received).toEqual([]);

    await page.getByRole("button", { name: "Approve all 2 once", exact: true }).click();
    await expect
      .poll(() => app.call("approvals.get", { id: approval.id }, ws))
      .toMatchObject({ state: "done" });
    expect(received).toEqual([{ name, arguments: retained, _meta: { progressToken: expect.any(Number) } }]);
    expect(calls).toEqual(["Bearer local-first"]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
