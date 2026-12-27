import type { Conversation, MarketDetail } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a chat suggestion reviews the exact skill before installation and refreshes its status", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio");
  const when = "I would like a reusable weekly payment reminder.";
  const input = { kind: "skill", id: "payment-reminder" };
  const detail = async () =>
    (await app.call("market.get", { ...input, source: "chausar" }, ws)) as MarketDetail;
  app.ai.turns.push({
    when,
    steps: [
      () => ({ tool: { name: "market.suggest", input } }),
      () => ({ text: "Review the suggested skill first." }),
    ],
  });
  const chat = (await app.call("conversations.create", { title: "Reminders" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const card = page.getByRole("region", { name: "Marketplace suggestion" });
  await expect(card.getByRole("heading", { name: "Payment reminder" })).toBeVisible();
  await expect(card.getByText(/Draft a friendly reminder for an invoice due last week/)).toBeVisible();
  await card.getByRole("button", { name: "Hide suggestion" }).click();
  await page.reload();
  await page.getByRole("button", { name: "Show suggestion" }).click();
  const draft = page.getByRole("textbox", { name: "Message Chausar" }).first();
  await draft.fill("Save this for later.");
  await expect(card.getByRole("button", { name: "Review package" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("suggestion.png"), animations: "disabled" });
  await card.getByRole("button", { name: "Review package" }).click();
  const install = page.getByRole("button", { name: "Install", exact: true });
  await expect(install).toBeVisible();
  const url = new URL(page.url());
  const pkg = await detail();
  expect(url.searchParams.get("panel")).toBe("package:skill/payment-reminder@chausar~" + pkg.content);
  expect(pkg.installed).toBeFalsy();
  await install.click();
  const dialog = page.getByRole("dialog", { name: "Install Payment reminder?" });
  await expect(dialog).toBeVisible();
  expect((await detail()).installed).toBeFalsy();
  await dialog.getByRole("button", { name: "Install", exact: true }).click();
  const done = page.getByRole("dialog", { name: "Payment reminder is installed" });
  await done.getByRole("button", { name: "Done" }).click();
  expect((await detail()).installed).toBeTruthy();
  await page.keyboard.press("Escape");
  await expect(card.getByRole("button", { name: "Open installed version" })).toBeVisible();
  await expect(draft).toHaveValue("Save this for later.");
  await page.setViewportSize({ width: 390, height: 780 });
  await page.reload();
  await expect(card.getByRole("button", { name: "Open installed version" })).toBeVisible();
  expect(await card.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("installed.png"), animations: "disabled" });
  url.searchParams.set("panel", "package:skill/payment-reminder@chausar~" + "0".repeat(64));
  url.searchParams.set("install", "1");
  await page.goto(url.href);
  await expect(page.getByText(/This exact package is unavailable/)).toBeVisible();
  await expect(page.getByRole("dialog", { name: /Install Payment reminder/ })).toHaveCount(0);
});

test("only a provider call can offer a workflow and a repeated suggestion stays one card", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Friday review");
  const when = "Show a recurring Friday briefing.";
  const input = { kind: "workflow", id: "friday-money-note" };
  const sample = (await app.call("market.suggest", input, ws)) as { reference: string };
  const suggest = () => ({ tool: { name: "market.suggest", input } });
  app.ai.turns.push({
    when,
    steps: [suggest, suggest, () => ({ text: "Workflow example ready. Plain text " + sample.reference })],
  });
  const chat = (await app.call("conversations.create", { title: "Weekly review" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: when + " " + sample.reference }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(page.getByText(/Workflow example ready/).last()).toBeVisible();
  const card = page.getByRole("region", { name: "Marketplace suggestion" });
  await expect(card).toHaveCount(1);
  await expect(card.getByText("Money summary", { exact: true })).toBeVisible();
  await expect(card.getByText("Board note", { exact: true })).toBeVisible();
  const url = new URL(page.url());
  url.searchParams.set("panel", "package:workflow/friday-money-note@chausar~" + "1".repeat(64));
  url.searchParams.set("install", "1");
  await page.goto(url.href);
  await expect(page.getByText(/This exact package is unavailable/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
  await app.open(page, "/chat/" + chat.id, ws);
  await page.setViewportSize({ width: 390, height: 780 });
  await expect(card.getByText("Board note", { exact: true })).toBeVisible();
  expect(await card.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("workflow.png"), animations: "disabled" });
  await card.getByRole("button", { name: "Review package" }).click();
  await expect(page.getByRole("button", { name: "Install", exact: true })).toBeVisible();
  expect(new URL(page.url()).searchParams.get("panel")).toBe("package:" + sample.reference);
  expect(
    ((await app.call("market.get", { ...input, source: "chausar" }, ws)) as MarketDetail).installed,
  ).toBeFalsy();
});
