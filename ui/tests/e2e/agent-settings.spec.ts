import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "./fixtures";

type Agent = {
  id: string;
  folder?: string | null;
  pinned: boolean;
  notify?: string;
  extra_dirs?: string[];
  avatar?: { color?: string | null };
};

test("what an owner sets once and rarely again: colour, group, notices and folders", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Nilgiri Tea Stall");
  const asha = (await app.call("agents.create", { name: "Asha Rao", role: "Bookkeeper" }, ws)) as Agent;
  const get = async () => (await app.call("agents.get", { id: asha.id }, ws)) as Agent;
  await app.open(page, `/agents/${asha.id}?tab=details`, ws);

  const violet = page
    .getByRole("group", { name: "Colour", exact: true })
    .getByRole("button", { name: "Violet" });
  await violet.click();
  await expect(violet).toHaveAttribute("aria-pressed", "true");
  await expect.poll(async () => (await get()).avatar?.color).toBe("#7c3aed");

  const group = page.getByLabel("Group");
  await group.fill("Accounts");
  await group.blur();
  await expect.poll(async () => (await get()).folder).toBe("Accounts");

  await page.getByRole("switch", { name: "Keep it at the top" }).click();
  await expect.poll(async () => (await get()).pinned).toBe(true);

  await page.getByRole("radio", { name: /^Never/ }).click();
  await page.getByRole("button", { name: "Save notification level" }).click();
  await expect.poll(async () => (await get()).notify).toBe("nothing");

  // Too wide a folder is refused in the engine's words, and nothing is kept.
  const box = page.getByLabel("Add a folder on this computer");
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await box.fill("/");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect(page.getByText(/too broad|not a full folder|private/).first()).toBeVisible();
  expect((await get()).extra_dirs ?? []).toEqual([]);

  // A real folder is said in full, then kept; it can be taken away.
  const dir = mkdtempSync(join(tmpdir(), "chausar-extra-"));
  await box.fill(dir);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(ask.getByText(/may read and change everything/)).toBeVisible();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(async () => (await get()).extra_dirs?.length).toBe(1);
  await page.getByRole("button", { name: /^Take away / }).click();
  await expect.poll(async () => (await get()).extra_dirs?.length).toBe(0);
});

test("the team list: groups, order, and stopping everything says what it stops", async ({ page, fresh }) => {
  test.setTimeout(90_000);
  await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
  const ws = await fresh.workspace("Nilgiri Tea Stall");
  const one = (await fresh.call("agents.create", { name: "Asha Rao", folder: "Accounts" }, ws)) as Agent;
  const two = (await fresh.call("agents.create", { name: "Ravi Menon", folder: "Accounts" }, ws)) as Agent;
  await fresh.open(page, "/agents", ws);
  await expect(page.getByRole("heading", { name: "Accounts" })).toBeVisible();
  const names = () => page.getByRole("listitem").filter({ hasText: /Asha Rao|Ravi Menon/ });
  await expect(names().first()).toContainText("Asha Rao");
  await page.getByRole("link", { name: "Asha Rao" }).hover();
  await page.getByRole("button", { name: "Arrange Asha Rao" }).click();
  await page.getByRole("menuitem", { name: "Move down" }).click();
  await expect(names().first()).toContainText("Ravi Menon");
  void one;
  void two;

  // Nothing to stop: no button.
  await expect(page.getByRole("button", { name: "Stop everything" })).toBeHidden();

  // Work the AI cannot finish keeps running; stop it, whatever the AI is doing.
  const conv = (await fresh.call("conversations.create", { agent_ids: [one.id] }, ws)) as { id: string };
  await fresh.call("messages.send", { conversation_id: conv.id, text: "Make me a long list of ideas" }, ws);
  await fresh.ai.stop();
  const stop = page.getByRole("button", { name: "Stop everything" });
  await expect(stop).toBeVisible();
  await stop.click();
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(ask.getByText(/This stops 1 piece of work by Asha Rao/)).toBeVisible();
  await ask.getByRole("button", { name: "Stop everything" }).click();
  await expect
    .poll(async () => ((await fresh.call("runs.list", { open: true }, ws)) as unknown[]).length)
    .toBe(0);
  await expect(stop).toBeHidden();
});

test("an agent that must show its plan waits for the owner's yes before it changes anything", async ({
  page,
  fresh,
}) => {
  test.setTimeout(90_000);
  await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
  const ws = await fresh.workspace("Nilgiri Tea Stall");
  const asha = (await fresh.call("agents.create", { name: "Asha Rao", plan_first: true }, ws)) as Agent;
  await fresh.open(page, `/agents/${asha.id}`, ws);
  await expect(
    page.getByRole("switch", { name: "Show its plan and wait for your yes before it changes anything" }),
  ).toBeChecked();

  const conv = (await fresh.call("conversations.create", { agent_ids: [asha.id] }, ws)) as { id: string };
  await fresh.open(page, `/chat/${conv.id}`, ws);
  await page.getByRole("textbox", { name: "Message Asha Rao" }).fill("Please plan the shelf move");
  await page.keyboard.press("Enter");

  // The plan comes to the owner as a question; nothing starts before the yes.
  await expect(page.getByText("Start with this plan?")).toBeVisible();
  await expect(page.getByText("1. Count what is on the shelf")).toBeVisible();
  const runs = async () =>
    (await fresh.call("runs.list", { agent_id: asha.id }, ws)) as { plan_gate?: string }[];
  await expect.poll(async () => (await runs())[0]?.plan_gate).toBe("asked");
  await page.getByRole("button", { name: "Yes, start" }).click();
  await expect.poll(async () => (await runs())[0]?.plan_gate).toBe("approved");
});
