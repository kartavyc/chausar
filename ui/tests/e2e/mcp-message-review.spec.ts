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
