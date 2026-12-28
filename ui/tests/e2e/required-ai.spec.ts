import { expect, test, KEYS } from "./fixtures";
import type { Agent, Conversation } from "../../src/contracts";

const model = "gpt-5-fixture";
const title = "One AI for every agent";

test.beforeEach(async ({ fresh }) => {
  fresh.ai.models = ["small-test-1", model];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
});

test("the owner holds every agent to one model, sees it in a chat, and can let go again", async ({
  fresh,
  page,
}, info) => {
  const ws = await fresh.workspace("Same model");
  const other = await fresh.workspace("Own models");
  const agent = (await fresh.call("agents.create", { name: "Planner" }, ws)) as Agent;
  const chat = (await fresh.call("conversations.create", { agent_ids: [agent.id] }, ws)) as Conversation;
  const local = { provider_id: "openai", model: "small-test-1", effort: null };
  await fresh.call("conversations.choose_ai", { id: chat.id, choice: local, previous: null }, ws);
  await fresh.open(page, "/agents", ws);
  const launch = page.getByRole("button", { name: new RegExp(title) });
  await expect(launch).toContainText("Off");
  await launch.click();
  const dialog = page.getByRole("dialog", { name: title });
  const use = dialog.getByRole("button", { name: "Use for every agent" });
  await expect(use).toBeDisabled();
  await dialog.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await dialog.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: model }).click();
  await page.screenshot({ path: info.outputPath("required-ai.png") });
  await use.click();
  await expect(dialog).toHaveCount(0);
  await page.reload();
  await expect(launch).toContainText(model);
  expect(await fresh.call("agents.required_ai", {}, ws)).toMatchObject({
    choice: { provider_id: "openai", model },
  });
  expect((await fresh.call("agents.required_ai", {}, other)) as object).not.toMatchObject({
    choice: { provider_id: "openai" },
  });

  await page.goto(fresh.url + "/chat/" + chat.id);
  const pick = page.getByRole("button", { name: /AI for this chat$/ });
  await expect(pick).toContainText(model);
  await pick.click();
  const chatAi = page.getByRole("dialog", { name: "AI for this chat" });
  await expect(chatAi).toContainText("Same AI for every agent");
  await expect(chatAi.getByRole("combobox")).toHaveCount(0);
  await page.keyboard.press("Escape");
  const box = page.getByRole("textbox", { name: /Message Planner/ });
  await box.fill("Which model is this?");
  await box.press("Enter");
  await expect(page.getByRole("article", { name: "Planner said" })).toContainText(model);

  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(fresh.url + "/agents");
  await launch.click();
  await page.screenshot({ path: info.outputPath("required-ai-phone.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await dialog.getByRole("button", { name: "Let each agent use its own AI" }).click();
  await expect(launch).toContainText("Off");
  const after = (await fresh.call("conversations.get", { id: chat.id }, ws)) as Conversation;
  expect(after.choice).toMatchObject({ provider_id: "openai", model: "small-test-1" });
});
