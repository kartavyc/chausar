import type { Agent, RoutineRow } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("a check-in uses its chosen model and can return to the agent’s settings", async ({ fresh, page }) => {
  const model = "gpt-5-fixture";
  fresh.ai.models = ["small-test-1", model];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Mira’s studio");
  const a = (await fresh.call(
    "agents.create",
    {
      name: "Mira",
      provider_id: "openai",
      model: "small-test-1",
    },
    ws,
  )) as Agent;
  const read = async () => ((await fresh.call("routines.list", {}, ws)) as RoutineRow[])[0]!;
  fresh.ai.asked = [];
  await fresh.open(page, "/agents/" + a.id, ws);
  const card = page.getByRole("region", { name: "Check-ins" });
  await card.getByRole("button", { name: "Add check-in" }).click();
  const box = page.getByRole("dialog", { name: "Schedule a check-in with Mira" });
  const account = box.getByRole("combobox", { name: "AI for this check-in" });
  await expect(account).toContainText("Follow the agent");
  await account.click();
  await page.getByRole("option", { name: /OpenAI/ }).click();
  await box.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: model }).click();
  await box.getByRole("combobox", { name: "How much it thinks" }).click();
  await page.getByRole("option", { name: "A lot", exact: true }).click();
  await box.getByRole("button", { name: "Schedule check-in" }).click();
  await expect(box).toBeHidden();
  await expect(card).toContainText(model);
  await expect(card).toContainText("A lot");
  expect((await read()).do).toMatchObject({ choice: { provider_id: "openai", model, effort: "high" } });
  expect(fresh.ai.asked).toHaveLength(0);
  await page.reload();
  await card.getByRole("button", { name: "Details and history" }).click();
  await page.getByRole("button", { name: "Do it now", exact: true }).click();
  await expect(card).toContainText("Here is a short answer.", { timeout: 12000 });
  expect(fresh.ai.asked).toMatchObject([{ model, reasoning: { effort: "high" } }]);
  await page.getByRole("button", { name: "Change", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Change the routine" });
  await edit.getByRole("combobox", { name: "AI for this check-in" }).click();
  await page.getByRole("option", { name: "Follow the agent’s AI settings" }).click();
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toBeHidden();
  await expect(card).toContainText("Follow the agent");
  expect((await read()).do).not.toHaveProperty("choice");
  expect(await fresh.call("agents.get", { id: a.id }, ws)).toMatchObject({ model: "small-test-1" });
});

test("a Hindi phone shows a retired model and lets the owner repair only that check-in", async ({
  fresh,
  page,
}) => {
  const old = "gpt-5-fixture";
  fresh.ai.models = ["small-test-1", old];
  const connect = () => fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  await connect();
  const ws = await fresh.workspace("बगीचा");
  const agent = (await fresh.call(
    "agents.create",
    { name: "मीरा", provider_id: "openai", model: "small-test-1" },
    ws,
  )) as Agent;
  const r = (await fresh.call(
    "routines.save",
    {
      title: "सुबह की जाँच",
      schedule: { cron: "0 9 * * 1-5" },
      paused: true,
      do: {
        agent_id: agent.id,
        prompt: "आज के काम दिखाएँ",
        choice: { provider_id: "openai", model: old, effort: "high" },
      },
    },
    ws,
  )) as RoutineRow;
  fresh.ai.models = ["small-test-1"];
  await connect();
  fresh.ai.asked = [];
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await fresh.open(page, "/agents/" + agent.id, ws);
  const card = page.getByRole("region", { name: "नियमित जाँच" });
  await expect(card).toContainText(old);
  await expect(card).toContainText("उपलब्ध नहीं");
  await card.getByRole("button", { name: "जानकारी और पुरानी जाँच" }).click();
  await page.getByRole("button", { name: "बदलें", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "नियमित काम बदलें" });
  await expect(edit.getByText(/यह विकल्प उपलब्ध नहीं है/).first()).toBeVisible();
  await expect(edit.getByRole("combobox", { name: "इस नियमित जाँच के लिए AI" })).toBeVisible();
  const save = edit.getByRole("button", { name: "सहेजें", exact: true });
  await expect(save).toBeDisabled();
  await edit.getByRole("combobox", { name: "मॉडल", exact: true }).click();
  await page.getByRole("option", { name: "small-test-1" }).click();
  await expect(edit.getByRole("combobox", { name: "कितना सोचे" })).toHaveCount(0);
  await save.click();
  await expect(edit).toBeHidden();
  await expect(page.getByRole("dialog", { name: "विवरण" })).toContainText("small-test-1");
  await page.getByRole("button", { name: "पैनल बंद करें" }).click();
  await expect(card).toContainText("small-test-1");
  const updated = (await fresh.call("routines.get", { id: r.id }, ws)) as RoutineRow;
  expect(updated.state).toBe("paused");
  expect(updated.do).toMatchObject({ choice: { provider_id: "openai", model: "small-test-1" } });
  expect(updated.do).not.toHaveProperty("choice.effort");
  expect(fresh.ai.asked).toHaveLength(0);
});

test("a different connected account can run a check when the agent’s account is offline", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Hill studio");
  const agent = (await fresh.call("agents.create", { name: "Jaya", provider_id: "anthropic" }, ws)) as Agent;
  fresh.ai.asked = [];
  await fresh.open(page, "/agents/" + agent.id, ws);
  const card = page.getByRole("region", { name: "Check-ins" });
  await card.getByRole("button", { name: "Use another AI" }).click();
  const dialog = page.getByRole("dialog", { name: "Schedule a check-in with Jaya" });
  const save = dialog.getByRole("button", { name: "Schedule check-in" });
  await expect(save).toBeDisabled();
  await dialog.getByRole("combobox", { name: "AI for this check-in" }).click();
  await page.getByRole("option", { name: /OpenAI/ }).click();
  await save.click();
  await expect(dialog).toBeHidden();
  await expect(card).toContainText("OpenAI");
  expect(fresh.ai.asked).toHaveLength(0);
  await card.getByRole("button", { name: "Details and history" }).click();
  await page.getByRole("button", { name: "Do it now", exact: true }).click();
  await expect(card).toContainText("Here is a short answer.", { timeout: 12000 });
  expect(fresh.ai.asked).toMatchObject([{ model: "small-test-1" }]);
  expect(await fresh.call("agents.get", { id: agent.id }, ws)).toMatchObject({ provider_id: "anthropic" });
});
