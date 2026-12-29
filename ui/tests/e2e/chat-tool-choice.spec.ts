import type { Conversation, McpServer, MessageSend, QueuedMessage, RequestedTool } from "../../src/contracts";
import { expect, test, KEYS, type Stage } from "./fixtures";
import { namedAccounts } from "./named-accounts";
import type { Page } from "@playwright/test";

async function setup(app: Stage, page: Page, url: string) {
  const ws = await app.workspace("Studio desk");
  const parent = (await app.call(
    "mcp.add",
    { name: "Notes", transport: { kind: "http", url } },
    ws,
  )) as McpServer;
  const account = async (label: string, token: string) => {
    const { id } = (await app.call("mcp.add_account", { id: parent.id, label, token }, ws)) as McpServer;
    await app.call("mcp.test", { id }, ws);
    return (await app.call("mcp.classify", { id, tool: "lookup", effect: "fetch" }, ws)) as McpServer;
  };
  const team = await account("Team", "local-first");
  const personal = await account("Personal", "local-second");
  const chat = (await app.call("conversations.create", { title: "Notes review" }, ws)) as Conversation;
  const choices = (await app.call(
    "messages.tool_choices",
    { agent_id: chat.agent_ids[0] },
    ws,
  )) as RequestedTool[];
  const request = choices.find((x) => x.server_id === team.id)!;
  expect(request).toMatchObject({ server_id: team.id, effect: "fetch" });
  const sent: MessageSend[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "messages.send") sent.push(frame.input);
    }),
  );
  await app.open(page, "/chat/" + chat.id, ws);
  return {
    ws,
    team,
    personal,
    chat,
    request,
    sent,
    box: page.locator("textarea[data-message]").last(),
    button: (name: string) => page.getByRole("button", { name, exact: true }),
  };
}

test("choose one account for this request, keep it through drafts and run the selected tool only", async ({
  page,
  fresh: app,
}, info) => {
  const { server, calls, url, seen } = await namedAccounts();
  try {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const { ws, team, chat, request, sent, box, button } = await setup(app, page, url);
    const question = "Find the most recent proposal";
    app.ai.turns.push({
      when: question,
      steps: [
        () => ({ tool: { name: request.tool, input: {} } }),
        () => ({ text: "The proposal was found." }),
      ],
    });
    const before = seen.length;
    await box.fill(question);
    await box.press("End");
    await box.pressSequentially(" @tool:look");
    const list = page.getByRole("listbox", { name: "Choose a connected tool" });
    await expect(list).toContainText("Notes · Team");
    await expect(list).toContainText("Notes · Personal");
    await expect(button("Send")).toBeDisabled();
    await box.press("Escape");
    await box.press("Enter");
    await expect(box).toHaveValue(question + " @tool:look");
    await expect(button("Send")).toBeDisabled();
    await button("Resume search").click();
    await expect(list).toContainText("Notes · Personal");
    await page.screenshot({ path: info.outputPath("tool-choices.png") });
    await list.getByRole("option", { name: /Notes · Team/ }).click();
    await expect(box).toHaveValue(question + " ");
    await expect(button("Remove requested tool")).toBeVisible();
    await box.pressSequentially("@Chaus");
    await page.getByRole("option", { name: /^Chausar\b/ }).click();
    await expect(button("Remove mention of Chausar")).toBeVisible();
    await expect(button("Remove requested tool")).toBeVisible();
    await button("Set aside").click();
    await page.reload();
    await button("Saved drafts (1)").click();
    await expect(page.getByRole("dialog")).toContainText("Notes · Team · lookup");
    await button("Open draft").click();
    await expect(button("Remove mention of Chausar")).toBeVisible();
    await expect(button("Remove requested tool")).toBeVisible();
    await expect(button("Send")).toBeEnabled();
    expect(JSON.stringify(await page.evaluate(() => localStorage))).not.toContain("local-first");
    expect(sent).toEqual([]);
    expect(calls).toEqual([]);
    expect(seen).toHaveLength(before);
    await page.screenshot({ path: info.outputPath("tool-draft.png") });
    await button("Send").click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0]?.requested_tool).toEqual(request);
    expect(sent[0]?.to).toEqual(chat.agent_ids);
    expect(sent[0]?.text).toBe(question);
    await expect.poll(() => calls).toEqual(["Bearer local-first"]);
    await expect(page.getByRole("article", { name: "Chausar said" }).last()).toContainText(
      "The proposal was found.",
    );
    await expect(button("Remove requested tool")).toHaveCount(0);
    const own = page.getByRole("article", { name: "You said" }).filter({ hasText: question });
    await own.hover();
    await own.getByRole("button", { name: "More for this message" }).click();
    await page.getByRole("menuitem", { name: "Edit", exact: true }).click();
    const editor = page.getByLabel("Edit message", { exact: true });
    await expect(editor).toHaveValue(question);
    await expect(page.getByText("Answering again uses this tool and account.")).toBeVisible();
    await expect(page.getByText("Notes · Team · lookup", { exact: true })).toBeVisible();
    const rerun = button("Save and answer again");
    await expect(rerun).toBeEnabled();
    await page.screenshot({ path: info.outputPath("tool-edit.png") });
    await app.call("mcp.set_enabled", { id: team.id, enabled: false }, ws);
    await expect(page.getByText(/You can save your edit\./)).toBeVisible();
    await expect(rerun).toBeDisabled();
    await editor.fill("Find the signed proposal");
    await editor.press("Control+Enter");
    await expect(editor).toHaveValue("Find the signed proposal");
    await button("Save").click();
    await expect(page.getByRole("article", { name: "You said" })).toContainText("Find the signed proposal");
    expect(calls).toEqual(["Bearer local-first"]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});

test("changed access blocks a saved choice, and a queued message cannot use a replacement", async ({
  fresh: app,
  page,
}, info) => {
  const { server, calls, url } = await namedAccounts();
  try {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const { ws, team, personal, chat, box, button, sent } = await setup(app, page, url);
    await page.setViewportSize({ width: 390, height: 820 });
    await box.fill("/tool");
    await box.press("Enter");
    const picker = page.getByRole("dialog", { name: "Choose a connected tool" });
    await expect(picker).toBeVisible();
    await picker.getByLabel("Find a tool or account").fill("team");
    await expect(picker.getByText(/Personal/)).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("tool-picker.png") });
    await picker.getByRole("button", { name: /Notes · Team/ }).click();
    await expect(picker).toBeHidden();
    await expect(box).toBeFocused();
    await box.fill("Compare these notes");
    await expect(button("Send")).toBeEnabled();
    await app.call("mcp.set_enabled", { id: team.id, enabled: false }, ws);
    await expect(button("Send")).toBeDisabled();
    await expect(page.getByText(/This tool, account or agent is unavailable/)).toBeVisible();
    await page.reload();
    await expect(button("Send")).toBeDisabled();
    await button("Remove requested tool").click();
    await expect(button("Send")).toBeEnabled();
    expect(sent).toEqual([]);
    await app.call("mcp.set_enabled", { id: team.id, enabled: true }, ws);
    await app.call("mcp.test", { id: team.id }, ws);
    await app.call("conversations.pause", { id: chat.id }, ws);
    await box.fill("Check the project /tool:team");
    await page.getByRole("option", { name: /Notes · Team/ }).click();
    await button("Send").click();
    const queue = page.getByRole("region", { name: "Waiting in line" });
    await expect(queue).toContainText("Notes · Team · lookup");
    const waiting = (await app.call("messages.queue", { conversation_id: chat.id }, ws)) as QueuedMessage[];
    expect(waiting[0]?.requested_tool?.server_id).toBe(team.id);
    await app.call("mcp.classify", { id: team.id, tool: "lookup", effect: "send" }, ws);
    await app.call("conversations.resume", { id: chat.id }, ws);
    await expect(queue).toContainText("The requested tool or account changed.");
    await expect(page.getByRole("article", { name: "You said" })).toHaveCount(0);
    expect(calls).toEqual([]);
    await expect(queue).toContainText("Check the project");
    await page.screenshot({ path: info.outputPath("tool-queue.png") });
    await button("Change tool").click();
    await expect(picker).toContainText("Changing the tool keeps this message on hold.");
    await picker.getByRole("button", { name: /Notes · Personal/ }).click();
    await expect(queue).toContainText("Notes · Personal · lookup");
    const held = (await app.call("messages.queue", { conversation_id: chat.id }, ws)) as QueuedMessage[];
    expect(held[0]).toMatchObject({
      state: "after_stop",
      text: "Check the project",
      requested_tool: { server_id: personal.id },
    });
    expect(calls).toEqual([]);
    app.ai.turns.push({
      when: "Check the project",
      steps: [() => ({ tool: { name: personal.tools[0]!.tool, input: {} } }), () => ({ text: "Checked." })],
    });
    await button("Send again").click();
    await expect.poll(() => calls).toEqual(["Bearer local-second"]);
    await expect(queue).toHaveCount(0);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
