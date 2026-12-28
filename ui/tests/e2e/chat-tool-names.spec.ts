import { fileURLToPath } from "node:url";
import type { Conversation, McpServer } from "../../src/contracts";
import { test, expect } from "./fixtures";

test("follow recent tools live and inspect repeated calls after the reply without exposing arguments", async ({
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
  const when = "Find and recheck illustration jobs";
  const jobs = () => ({ tool: { name, input: { phrase: "PRIVATE_ARGUMENT" } } });
  const files = () => ({ tool: { name: "files.list", input: {} } });
  const finish = Promise.withResolvers<void>();
  app.ai.turns.push({
    when,
    steps: [
      jobs,
      ...Array.from({ length: 6 }, () => files),
      jobs,
      async () => {
        await finish.promise;
        return { text: "I checked twice." };
      },
    ],
  });
  const chat = (await app.call("conversations.create", { title: "Job searches" }, ws)) as Conversation;
  const activity = page.getByRole("button", { name: /8 tool calls/ });
  const steps = page.getByRole("list", { name: "Tool activity" });
  const privateFields = /PRIVATE_ARGUMENT|HIDDEN_FIELD|UI_ONLY_FIELD/;
  try {
    await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
    await app.open(page, "/chat/" + chat.id, ws);
    await expect(activity).toContainText("Working · 8 tool calls");
    await expect(activity).toHaveAttribute("aria-expanded", "true");
    await expect(page.getByText("2 earlier steps", { exact: true })).toBeVisible();
    await expect(steps).toHaveAttribute("start", "3");
    await expect(steps.getByRole("listitem")).toHaveCount(6);
    await expect(steps.getByText("Use jobs on job list", { exact: true })).toHaveCount(1);
    await expect(page.locator("body")).not.toContainText(privateFields);
  } finally {
    finish.resolve();
  }
  await expect(page.getByText("I checked twice.").last()).toBeVisible();
  await expect(page.locator("body")).not.toContainText(name);
  await expect(activity).toHaveAttribute("aria-expanded", "false");
  await expect(activity).toContainText(/8 tool calls · \d+ (ms|s)/);
  await expect(steps).toHaveCount(0);
  await page.getByRole("button", { name: /^Last reply · / }).click();
  const list = page.getByRole("list", { name: "Recorded calls" });
  await expect(list.getByRole("listitem")).toHaveCount(8);
  await expect(list).not.toContainText(name);
  const toggle = page.getByRole("switch", { name: /Show exact tool names/ });
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await expect(list.getByText(name, { exact: true })).toHaveCount(2);
  await expect(list.getByText("files.list", { exact: true })).toHaveCount(6);
  await page.setViewportSize({ width: 390, height: 844 });
  const filter = page.getByRole("combobox", { name: "Filter by exact tool name" });
  await filter.click();
  await page.getByRole("option", { name: name + " (2)", exact: true }).click();
  await expect(list.getByRole("listitem")).toHaveCount(2);
  await expect(list.getByText("files.list", { exact: true })).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText(privateFields);
  await page.screenshot({ path: info.outputPath("trace.png"), animations: "disabled" });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.getByRole("button", { name: "Close panel" }).click();
  const badge = activity.locator("code").filter({ hasText: name });
  await expect(badge).toBeVisible();
  await activity.press("Enter");
  await expect(activity).toHaveAttribute("aria-expanded", "true");
  await expect(activity).toBeFocused();
  await expect(steps.getByRole("listitem")).toHaveCount(8);
  await expect(steps.getByText("files.list", { exact: true })).toHaveCount(6);
  await expect(steps.getByText(name, { exact: true })).toHaveCount(2);
  await expect(page.locator("body")).not.toContainText(privateFields);
  await page.screenshot({ path: info.outputPath("steps.png"), animations: "disabled" });
  await page.goto(app.url + "/settings/this-device?show=tool-names");
  await expect(toggle).toBeChecked();
  await toggle.click();
  await page.goto(app.url + "/chat/" + chat.id);
  await expect(page.getByText("I checked twice.").last()).toBeVisible();
  await expect(badge).toHaveCount(0);
});
