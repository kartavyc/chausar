import { fileURLToPath } from "node:url";
import type { Conversation, McpServer } from "../../src/contracts";
import { test, expect } from "./fixtures";

test("search and quote a connected tool’s results without replaying its instructions or sending the draft", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Opportunity desk");
  const script = fileURLToPath(new URL("../../../crates/connect/tests/fixtures/mcp_app.py", import.meta.url));
  const { id } = (await app.call(
    "mcp.add",
    { name: "Job list", transport: { kind: "stdio", command: "python3", args: [script] } },
    ws,
  )) as McpServer;
  const server = (await app.call("mcp.test", { id }, ws)) as McpServer;
  const name = server.tools.find((tool) => tool.name === "jobs")!.tool;
  await app.call("mcp.classify", { id, tool: name, effect: "read" }, ws);
  const when = "Find illustration jobs";
  app.ai.turns.push({
    when,
    steps: [() => ({ tool: { name, input: {} } }), () => ({ text: "I found three roles." })],
  });
  const chat = (await app.call("conversations.create", { title: "Design jobs" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const show = page.getByRole("button", { name: /Explore 3 rows/ });
  await show.click();
  const table = page.getByRole("table", { name: "External data from Job list" });
  await expect(table).toContainText("Pine Studio");
  await expect(table).not.toContainText("apiKey");
  await expect(table).not.toContainText("Pay now");
  await expect(page.getByText(/Some fields are omitted/)).toBeVisible();
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Compare this role");
  await page.getByPlaceholder("Filter rows").fill("Illust");
  await expect(table).not.toContainText("Canal Books");
  await table.getByRole("button", { name: "Days" }).click();
  await table.getByRole("row").filter({ hasText: "Juniper" }).getByRole("checkbox").click();
  await page.getByPlaceholder("Filter rows").fill("Canal");
  await table.getByRole("row").filter({ hasText: "Canal" }).getByRole("checkbox").focus();
  await page.keyboard.press("Space");
  await expect(page.getByRole("status").filter({ hasText: "2 selected across all results" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("tool-table.png") });
  await expect(box).toHaveValue("Compare this role");
  await page.setViewportSize({ width: 390, height: 840 });
  await page.getByRole("button", { name: "Expand interactive reply" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByPlaceholder("Filter rows")).toHaveValue("Canal");
  await page.screenshot({ path: info.outputPath("tool-mobile.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await dialog.getByRole("button", { name: "Review selected rows" }).click();
  const review = dialog.getByRole("region", { name: "Review selected rows" });
  await expect(review).toContainText("Juniper");
  await expect(review).toContainText("Canal Books");
  await expect(review).not.toContainText("Pine Studio");
  await dialog.getByRole("button", { name: "Close", exact: true }).click();
  await expect(box).toHaveValue("Compare this role");
  await page.getByRole("button", { name: "Expand interactive reply" }).click();
  await review.getByRole("button", { name: "Add reviewed rows to draft" }).click();
  await expect(box).toHaveValue(/Compare this role[\s\S]*Juniper/);
  await expect(box).toHaveValue(/Canal Books/);
  await expect(box).not.toHaveValue(/Pine Studio|apiKey|HIDDEN_FIELD|UI_ONLY_FIELD/);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  await page.reload();
  await show.click();
  await expect(table).toContainText("Canal Books");
  await expect(page.getByText("0 selected across all results")).toBeVisible();
  await expect(page.getByRole("button", { name: "Review selected rows" })).toHaveCount(0);
});
