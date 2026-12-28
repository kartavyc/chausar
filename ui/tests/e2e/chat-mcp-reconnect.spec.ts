import type { Conversation, McpServer } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { namedAccounts } from "./named-accounts";

test("a revoked tool account has one exact reconnect card and a second outage has a fresh card", async ({
  fresh: app,
  page,
}) => {
  const { server, calls, url, revoked } = await namedAccounts();
  try {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Notes desk");
    const parent = (await app.call(
      "mcp.add",
      { name: "Notes", transport: { kind: "http", url } },
      ws,
    )) as McpServer;
    async function account(label: string, token: string) {
      const { id } = (await app.call("mcp.add_account", { id: parent.id, label, token }, ws)) as McpServer;
      await app.call("mcp.test", { id }, ws);
      return (await app.call("mcp.classify", { id, tool: "lookup", effect: "read" }, ws)) as McpServer;
    }
    const team = await account("Team", "local-first");
    const personal = await account("Personal", "local-second");
    const name = team.tools[0]!.tool;
    const chat = (await app.call("conversations.create", { title: "Look up notes" }, ws)) as Conversation;
    const thread = { conversation_id: chat.id };
    const check = (when: string, reply: string) => {
      const lookup = () => ({ tool: { name, input: {} } });
      app.ai.turns.push({ when, steps: [lookup, lookup, () => ({ text: reply })] });
      return app.call("messages.send", { ...thread, text: when }, ws);
    };
    async function revoke() {
      revoked.add("Bearer local-first");
      // The next use must open a fresh connection and see the remote 401.
      await app.call("mcp.set_enabled", { id: team.id, enabled: false }, ws);
      await app.call("mcp.set_enabled", { id: team.id, enabled: true }, ws);
    }

    await revoke();
    await check("Find the first note", "First lookup finished.");
    await app.open(page, "/chat/" + chat.id, ws);
    const repair = page.getByRole("button", { name: "Review connection for Notes · Team", exact: true });
    await expect(page.getByText("First lookup finished.", { exact: true })).toBeVisible();
    await expect(repair).toHaveCount(1);
    const cardMessage = () => repair.evaluate((button) => button.closest("article")?.id);
    const firstCard = await cardMessage();
    expect(firstCard).toBeTruthy();
    await repair.click();
    await expect.poll(() => new URL(page.url()).searchParams.get("panel")).toBe(`mcp:${team.id}:reconnect`);
    const panel = page.getByRole("complementary", { name: "Details" });
    await expect(panel.getByText("Notes · Team", { exact: true })).toBeVisible();
    await expect(panel.getByText("Notes · Personal", { exact: true })).toHaveCount(0);
    await expect(panel.getByRole("button", { name: "Add another account" })).toHaveCount(0);

    revoked.delete("Bearer local-first");
    await panel.getByRole("button", { name: "Check", exact: true }).click();
    const list = async () => (await app.call("mcp.list", {}, ws)) as McpServer[];
    await expect.poll(async () => (await list()).find((row) => row.id === team.id)?.state).toBe("ready");
    await expect(repair).toHaveCount(0);
    expect((await list()).find((row) => row.id === personal.id)?.state).toBe("ready");
    await page.getByRole("button", { name: "Close panel", exact: true }).click();
    await revoke();
    await expect(repair).toHaveCount(0);
    await check("Find the second note", "Second lookup finished.");
    await expect(page.getByText("Second lookup finished.", { exact: true })).toBeVisible();
    await expect(repair).toHaveCount(1);
    expect(await cardMessage()).not.toBe(firstCard);
    expect(calls).toEqual([]);

    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.reload();
    await expect(page.getByRole("button", { name: "Notes · Team का कनेक्शन जाँचें", exact: true })).toHaveCount(1);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
