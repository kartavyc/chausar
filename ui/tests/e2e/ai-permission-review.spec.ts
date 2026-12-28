import type { Agent, Conversation, RoutineRow } from "../../src/contracts";
import { expect, reviewModel, reviewProvider, test } from "./fixtures";

test("independent AI reviews preserve other choices and do not start work", async ({
  reviewApp: app,
  page,
}) => {
  const memoryModel = "gpt-4.1-mini";
  const routineModel = "gpt-4.1";
  app.ai.models = [reviewModel, memoryModel, routineModel];
  const ws = await app.workspace("Fictional recipient review");
  await app.call("providers.detect", { id: reviewProvider }, ws);
  const create = async (name: string) =>
    (await app.call("agents.create", { name, provider_id: reviewProvider, model: reviewModel }, ws)) as Agent;
  const agent = await create("Mira");
  const other = await create("Jaya");
  const chat = (await app.call("conversations.create", { agent_ids: [agent.id] }, ws)) as Conversation;
  const routine = (await app.call(
    "routines.save",
    {
      title: "Fictional morning check",
      schedule: { cron: "0 9 * * 1-5" },
      paused: true,
      do: { agent_id: agent.id, prompt: "Check the sample inventory" },
    },
    ws,
  )) as RoutineRow;
  const choices = await app.call("providers.choices", {}, ws);
  app.ai.asked = [];

  await app.open(page, "/settings/servers?show=experiments", ws);
  const reviews = page.getByRole("group", { name: "Background reviews" });
  await reviews.getByRole("combobox", { name: "Primary agent for background reviews" }).click();
  await page.getByRole("option", { name: "Mira", exact: true }).click();
  await expect(reviews.getByText(`Account and model · Review fixture · ${reviewModel}`)).toBeVisible();
  const memory = reviews.getByRole("group", { name: "AI for memory reviews" });
  await memory.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "Review fixture", exact: true }).click();
  const pickMemory = async (name: string) => {
    await memory.getByRole("combobox", { name: "Model", exact: true }).click();
    await page.getByRole("option", { name, exact: true }).click();
  };
  await pickMemory(memoryModel);
  await expect(memory.getByText(`Memory reviews use Review fixture · ${memoryModel}`)).toBeVisible();
  await expect(memory.getByText(/Your messages, this agent’s finished replies/)).toBeVisible();
  await reviews.getByLabel("Daily spending cap in US dollars").fill("0.50");
  const consent = reviews.getByRole("checkbox", {
    name: "I allow background reviews with the accounts and models shown and this budget.",
  });
  const allow = reviews.getByRole("button", { name: "Allow background reviews" });
  await expect(allow).toBeDisabled();
  await consent.check();
  await pickMemory(routineModel);
  await expect(consent).not.toBeChecked();
  await expect(allow).toBeDisabled();
  await pickMemory(memoryModel);
  await consent.check();
  await allow.click();
  await expect(reviews.getByText("Background reviews are on.")).toBeVisible();
  expect(await app.call("agents.background_reviews", {}, ws)).toMatchObject({
    agent_id: agent.id,
    memory_ai: { choice: { provider_id: reviewProvider, model: memoryModel } },
  });

  await page.goto(`${app.url}/agents/${agent.id}`);
  const card = page.getByRole("region", { name: "Check-ins" });
  await card.getByRole("button", { name: "Details and history" }).click();
  await page.getByRole("button", { name: "Change", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Change the routine" });
  await edit.getByRole("combobox", { name: "AI for this check-in" }).click();
  await page.getByRole("option", { name: /Review fixture/ }).click();
  await edit.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: routineModel, exact: true }).click();
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toBeHidden();
  const savedRoutine = (await app.call("routines.get", { id: routine.id }, ws)) as RoutineRow;
  expect(savedRoutine.state).toBe("paused");
  expect(savedRoutine.do).toMatchObject({ choice: { provider_id: reviewProvider, model: routineModel } });

  await page.goto(`${app.url}/chat/${chat.id}`);
  await page.getByRole("button", { name: /Agent model/ }).click();
  const model = page.getByRole("dialog", { name: "Agent model" });
  await model.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: memoryModel, exact: true }).click();
  await model.getByRole("button", { name: "Save agent model" }).click();
  await expect(model).toHaveCount(0);
  expect(await app.call("agents.get", { id: agent.id }, ws)).toMatchObject({
    provider_id: reviewProvider,
    model: memoryModel,
  });
  expect(await app.call("agents.get", { id: other.id }, ws)).toMatchObject({
    provider_id: reviewProvider,
    model: reviewModel,
  });
  expect(
    ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).choice ?? null,
  ).toBeNull();
  expect(((await app.call("routines.get", { id: routine.id }, ws)) as RoutineRow).do).toEqual(
    savedRoutine.do,
  );
  expect(await app.call("providers.choices", {}, ws)).toEqual(choices);
  expect(await app.call("agents.background_reviews", {}, ws)).toMatchObject({
    memory_ai: { choice: { provider_id: reviewProvider, model: memoryModel } },
  });
  await page.goto(`${app.url}/settings/ai-recipients`);
  const checkIns = page.getByRole("region", { name: "Check-ins with their own AI" });
  await expect(checkIns.getByRole("link", { name: "Fictional morning check" })).toBeVisible();
  await expect(checkIns.getByText("Paused", { exact: true })).toBeVisible();
  await expect(checkIns).toContainText(`Review fixture · ${routineModel}`);
  await expect(checkIns).not.toContainText(memoryModel);
  const background = page.getByRole("region", { name: "Background reviews" });
  await expect(background).toContainText("Review agent: Mira");
  await expect(background.getByText("Memory reviews", { exact: true })).toBeVisible();
  await expect(background).toContainText(`Review fixture · ${memoryModel}`);
  expect(app.ai.asked).toHaveLength(0);
});
