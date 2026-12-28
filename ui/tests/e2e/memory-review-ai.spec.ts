import type { Agent, Pairing, ReviewStatus } from "../../src/contracts";
import { expect, reviewModel, reviewProvider, test } from "./fixtures";
import { caller } from "./seed";

const memoryModel = "gpt-4.1-mini";
const path = "/settings/servers?show=experiments";
type MemoryStatus = ReviewStatus & {
  memory_ai: {
    choice: { provider_id: string; model: string } | null;
    needs_consent: boolean;
    selection: { seen: string; provider: string; model: string } | null;
  };
};

test("an owner reviews and saves a separate memory model, then turns reviews off", async ({
  reviewApp: app,
  page,
}) => {
  const ws = await app.workspace("Fictional memory workshop");
  app.ai.models = [reviewModel, memoryModel];
  await app.call("providers.detect", { id: reviewProvider }, ws);
  const lead = ((await app.call("agents.list", {}, ws)) as Agent[]).find((agent) => agent.lead)!;
  await app.call("agents.update", { id: lead.id, provider_id: reviewProvider, model: reviewModel }, ws);

  const { code } = (await app.call("devices.pair_start", {
    name: "Fictional teammate",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string } };
  const member = caller(app.url, ok.token);
  await expect(member("agents.background_reviews", { agent_id: lead.id }, ws)).rejects.toThrow();
  await expect(member("agents.set_background_reviews", { previous: "" }, ws)).rejects.toThrow();

  await app.open(page, path, ws);
  const group = page.getByRole("group", { name: "Background reviews" });
  await group.getByRole("combobox", { name: "Primary agent for background reviews" }).click();
  await page.getByRole("option", { name: lead.name, exact: true }).click();
  await expect(group.getByText(`Account and model · Review fixture · ${reviewModel}`)).toBeVisible();
  const memory = group.getByRole("group", { name: "AI for memory reviews" });
  await memory.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "Review fixture", exact: true }).click();
  await memory.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: memoryModel, exact: true }).click();
  await expect(memory.getByText(`Memory reviews use Review fixture · ${memoryModel}`)).toBeVisible();
  await expect(memory.getByText(/Your messages, this agent’s finished replies/)).toBeVisible();

  const consent = group.getByRole("checkbox", {
    name: "I allow background reviews with the accounts and models shown and this budget.",
  });
  const allow = group.getByRole("button", { name: "Allow background reviews" });
  await group.getByLabel("Daily spending cap in US dollars").fill("0.50");
  await expect(allow).toBeDisabled();
  await consent.check();
  await expect(allow).toBeEnabled();
  // A changed budget invalidates the agreement and requires a fresh affirmative choice.
  await group.getByLabel("Daily spending cap in US dollars").fill("0.75");
  await expect(consent).not.toBeChecked();
  await expect(allow).toBeDisabled();
  await consent.check();
  await allow.click();
  await expect(group.getByText("Background reviews are on.")).toBeVisible();
  const saved = (await app.call("agents.background_reviews", {}, ws)) as MemoryStatus;
  expect(saved.memory_ai.choice).toMatchObject({ provider_id: reviewProvider, model: memoryModel });
  expect(saved.memory_ai.needs_consent).toBe(false);
  expect(saved.memory_ai.selection).toMatchObject({ provider: "Review fixture", model: memoryModel });
  expect(saved.daily_limit).toEqual({ minor: 75, currency: "USD" });

  await app.kill();
  await app.restart();
  await app.open(page, path, ws);
  await expect(group.getByText("Background reviews are on.")).toBeVisible();
  await expect(group.getByText(`Memory reviews use Review fixture · ${memoryModel}`)).toBeVisible();
  expect(
    ((await app.call("agents.background_reviews", {}, ws)) as MemoryStatus).memory_ai.choice,
  ).toMatchObject({
    provider_id: reviewProvider,
    model: memoryModel,
  });
  await group.getByRole("button", { name: "Turn off background reviews" }).click();
  await expect(group.getByText("Background reviews are off.")).toBeVisible();
  const off = (await app.call("agents.background_reviews", {}, ws)) as MemoryStatus;
  expect(off.agent_id).toBeNull();
  expect(off.memory_ai.choice).toBeNull();
  await app.kill();
  await app.restart();
  await app.open(page, path, ws);
  await expect(group.getByText("Background reviews are off.")).toBeVisible();
  expect(((await app.call("agents.background_reviews", {}, ws)) as MemoryStatus).memory_ai.choice).toBeNull();
});
