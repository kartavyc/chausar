import { test, expect, KEYS } from "./fixtures";
import { fileURLToPath } from "node:url";
import type { Agent, Conversation, Policy, McpServer } from "../../src/contracts";
import { namedAccounts } from "./named-accounts";

test("an owner can allow one reviewed tool, block it, then return it to normal", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Team");
  const script = fileURLToPath(
    new URL("../../../crates/connect/tests/fixtures/mcp_server.py", import.meta.url),
  );
  const { id } = (await app.call(
    "mcp.add",
    { name: "Team list", transport: { kind: "stdio", command: "python3", args: [script] } },
    ws,
  )) as McpServer;
  const result = (await app.call("mcp.test", { id }, ws)) as McpServer;
  const lookup = result.tools.find((t) => t.name === "lookup")!;
  await app.call("mcp.classify", { id, tool: lookup.tool, effect: "fetch" }, ws);
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const button = page.getByRole("button", { name: "Access for lookup", exact: true });
  const dialog = page.getByRole("dialog", { name: "Tool access" });
  const change = async (choice: string) => {
    await button.click();
    await dialog.getByRole("combobox", { name: "Review rule" }).click();
    await page.getByRole("option", { name: choice, exact: true }).click();
    if (choice === "Allow without asking") await page.screenshot({ path: info.outputPath("access.png") });
    await dialog.getByRole("button", { name: "Save rule" }).click();
    await expect(dialog).toHaveCount(0);
    return (await app.call("permissions.list", {}, ws)) as Policy[];
  };
  const [grant] = await change("Allow without asking");
  expect(grant?.scope.tools).toEqual([lookup.tool]);
  expect(grant?.scope.effects).toEqual(["fetch"]);
  expect(grant?.scope.object_ids).toEqual([lookup.access_id]);
  const blocked = await change("Block this tool");
  expect(blocked).toHaveLength(1);
  expect(blocked[0]?.rule).toBe("deny");
  expect(await change("Use the usual rules")).toHaveLength(0);
});

test("connect a custom service from the chat with private credentials separate from the URL", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Workbench");
  const { id } = (await app.call("conversations.create", { title: "Connect" }, ws)) as { id: string };
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: "Message Chausar" }).first();
  const text = "Connect T3 Code http://127.0.0.1:3768/mcp";
  await box.fill(text);
  await page.getByRole("button", { name: "Connect an app", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Add a tool server" });
  await expect(editor.getByLabel("Name", { exact: true })).toHaveValue("T3 Code");
  await expect(editor.getByLabel("Address", { exact: true })).toHaveValue("http://127.0.0.1:3768/mcp");
  const secret = editor.locator("input[type=password]");
  await secret.fill("invented");
  await editor.getByLabel("Address", { exact: true }).fill("https://example.org/mcp");
  await expect(secret).toHaveValue("");
  await editor.getByRole("button", { name: "Not now" }).click();
  await expect(box).toHaveValue(text);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});

test("catalogs and public documentation are searchable in chat", async ({ app, page }) => {
  const ws = await app.workspace("Workbench");
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Connect an app", exact: true }).click();
  const search = page.getByLabel("Find an app");
  for (const name of [
    "Zapier",
    "Executor",
    "Composio Connect",
    "Cloudflare Docs",
    "OpenAI Docs",
    "LangChain Docs",
  ]) {
    await search.fill(name);
    await expect(page.getByText(name, { exact: true })).toBeVisible();
  }
});

for (const hindi of [false, true]) {
  test(`review a chat connection for one agent ${hindi ? "in Hindi" : "in English"}`, async ({
    fresh: app,
    page,
  }) => {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const setupCalls = [...app.ai.seen];
    const ws = await app.workspace("Review desk");
    const other = await app.workspace("Another desk");
    const agent = (await app.call("agents.create", { name: "Sample analyst" }, ws)) as Agent;
    const peer = (await app.call("agents.create", { name: "Sample researcher" }, ws)) as Agent;
    const chat = (await app.call("conversations.create", { agent_ids: [agent.id] }, ws)) as Conversation;
    if (hindi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    const standIn = await namedAccounts();
    try {
      await app.open(page, "/chat/" + chat.id, ws);
      const box = page
        .getByRole("textbox", { name: hindi ? "Sample analyst को संदेश लिखें" : "Message Sample analyst" })
        .first();
      const draft = "Connect T3 Code " + standIn.url;
      await box.fill(draft);
      await page.getByRole("button", { name: hindi ? "ऐप जोड़ें" : "Connect an app", exact: true }).click();
      const add = page.getByRole("dialog", { name: hindi ? "टूल सर्वर जोड़ें" : "Add a tool server" });
      await add.locator("input[type=password]").fill("local-first");
      await add.getByRole("button", { name: hindi ? "जोड़ें" : "Add", exact: true }).click();
      const setup = page.getByRole("dialog", {
        name: hindi ? "जुड़े हुए टूल की समीक्षा करें" : "Review connected tools",
      });
      await expect(setup).toContainText(agent.name);
      const [server] = (await app.call("mcp.list", {}, ws)) as McpServer[];
      const classify = setup.getByRole("combobox", {
        name: hindi ? "lookup क्या कर सकता है" : "What lookup may do",
      });
      await expect(classify).toBeVisible();
      const permissions = async () => (await app.call("permissions.list", {}, ws)) as Policy[];
      const openReview = setup.getByRole("button", {
        name: hindi ? "lookup की अनुमति की समीक्षा करें" : "Review access for lookup",
      });
      await expect(openReview).toHaveCount(0);
      expect(await permissions()).toEqual([]);
      // Classifying a tool is its own decision. It does not save a standing allowance.
      await app.call("mcp.classify", { id: server!.id, tool: "lookup", effect: "fetch" }, ws);
      const dialog = page.getByRole("dialog", { name: hindi ? "टूल की अनुमति" : "Tool access" });
      const allow = dialog.getByRole("button", {
        name: hindi ? "सिर्फ़ इस एजेंट को अनुमति दें" : "Allow for this agent only",
      });
      await openReview.click();
      await expect(dialog).toContainText(agent.name);
      await expect(dialog).toContainText(server!.title);
      await expect(dialog).not.toContainText(peer.name);
      await expect(dialog).not.toContainText("local-first");
      await dialog.getByRole("button", { name: hindi ? "अभी नहीं" : "Not now", exact: true }).click();
      expect(await permissions()).toEqual([]);

      if (!hindi) {
        await openReview.click();
        await app.call("mcp.classify", { id: server!.id, tool: "lookup", effect: "send" }, ws);
        await expect(dialog.getByRole("alert")).toHaveText(
          "The chat, tool or access rule changed. Close this review and check again.",
        );
        await expect(allow).toBeDisabled();
        expect(await permissions()).toEqual([]);
        await dialog.getByRole("button", { name: "Not now", exact: true }).click();
        await app.call("mcp.classify", { id: server!.id, tool: "lookup", effect: "fetch" }, ws);
        await expect(classify).toHaveText("Gets information from another service");
      }

      await openReview.click();
      const [ready] = (await app.call("mcp.list", {}, ws)) as McpServer[];
      const [lookup] = ready!.tools;
      expect(lookup?.access_id).toBeTruthy();
      const grant = {
        requested: {
          agent_id: agent.id,
          server_id: ready!.id,
          tool: lookup!.tool,
          access_id: lookup!.access_id,
          effect: lookup!.effect,
        },
        agent_updated_at: agent.updated_at,
        agent_name: agent.name,
        chat: { id: chat.id, updated_at: chat.updated_at },
        server_updated_at: ready!.updated_at,
        definition: lookup!.definition,
      };
      // The engine compares every revision in the same transaction that creates the rule.
      const save = (change: object, desk = ws) =>
        app.call("permissions.allow_chat_tool", { ...grant, ...change }, desk);
      for (const change of [
        { chat: { id: chat.id, updated_at: chat.updated_at + 1 } },
        { agent_updated_at: agent.updated_at + 1 },
        { server_updated_at: ready!.updated_at + 1 },
        { definition: lookup!.definition + "changed" },
        { requested: { ...grant.requested, access_id: "different-installation" } },
      ])
        await expect(save(change)).rejects.toThrow(/changed/);
      await expect(save({}, other)).rejects.toThrow();
      expect(await permissions()).toEqual([]);
      await allow.click();
      await expect(dialog).toHaveCount(0);
      await expect(save({})).rejects.toThrow(/changed/);
      expect(await permissions()).toMatchObject([
        {
          workspace_id: ws,
          rule: "allow",
          scope: {
            agent_ids: [agent.id],
            tools: [lookup!.tool],
            effects: ["fetch"],
            object_ids: [lookup!.access_id],
          },
        },
      ]);
      expect(await app.call("permissions.list", {}, other)).toEqual([]);

      // The same choice cannot append an overlapping allowance.
      await openReview.click();
      await expect(allow).toBeDisabled();
      expect(await permissions()).toHaveLength(1);
      expect(standIn.calls).toEqual([]);
      await dialog.getByRole("button", { name: hindi ? "अभी नहीं" : "Not now", exact: true }).click();
      await setup.getByRole("button", { name: hindi ? "हो गया" : "Done", exact: true }).click();
      await expect(box).toHaveValue(draft);
      expect(app.ai.seen).toEqual(setupCalls);
    } finally {
      standIn.server.close();
    }
  });
}
