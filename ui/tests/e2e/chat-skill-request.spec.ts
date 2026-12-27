import type { Agent, Conversation, MarketDetail, MarketInstalled, Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("accept an exact suggestion into this chat, keep the pending question and request the installed skill", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Small studio");
  const when = "Find a repeatable reminder procedure";
  const task = "Draft the final reminder for my review.";
  const input = { kind: "skill", id: "payment-reminder" };
  const chat = (await app.call("conversations.create", { title: "Late payments" }, ws)) as Conversation;
  app.ai.turns.push({
    when,
    steps: [
      () => ({ tool: { name: "market.suggest", input } }),
      () => ({ text: "You can review it first." }),
    ],
  });
  app.ai.turns.push({
    when: task,
    steps: [
      () => ({ tool: { name: "skills.read", input: { name: input.id } } }),
      () => ({ text: "Draft for the studio is ready." }),
    ],
  });
  const sent: string[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", ({ payload }) => {
      if (String(payload).includes("messages.send")) sent.push(String(payload));
    }),
  );
  await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const card = page.getByRole("region", { name: "Marketplace suggestion" });
  const act = card.getByRole("button", { name: "Use in this chat" });
  await expect(card.getByRole("button", { name: "Review package" })).toBeVisible();
  await expect(act).toHaveCount(0);
  const d = (await app.call("market.get", { ...input, source: "chausar" }, ws)) as MarketDetail;
  const x = (await app.call("market.install", { ...input, content: d.content }, ws)) as MarketInstalled;
  const installed = async () => (await app.call("skills.get", { id: x.items[0]!.id }, ws)) as Skill;
  const skill = await installed();
  const entry = page.getByRole("textbox", { name: "Message Chausar" }).first();
  await entry.fill(task);
  await act.press("Enter");
  await expect(entry).toBeFocused();
  await expect(entry).toHaveValue(task);
  await expect(card.getByText("In this draft")).toBeVisible();
  await page.reload();
  await expect(entry).toHaveValue(task);
  await page.setViewportSize({ width: 390, height: 820 });
  const remove = page.getByRole("button", { name: "Remove requested skill" });
  await expect(remove).toBeVisible();
  await expect(card.getByText("In this draft")).toBeVisible();
  expect(await card.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("requested.png") });
  expect(sent).toHaveLength(0);
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(
    page.getByRole("log", { name: "Conversation" }).getByText("Draft for the studio is ready."),
  ).toBeVisible();
  expect(sent).toHaveLength(1);
  expect(sent[0]).toContain(chat.id);
  expect(sent[0]).toContain(skill.id);
  expect(sent[0]).toContain(skill.current!.id);
  await expect.poll(async () => (await installed()).uses).toBe(1);
  await expect(remove).toHaveCount(0);
  await app.call(
    "skills.save",
    { name: skill.name, description: "Revised instructions", body: "Check request and revise." },
    ws,
  );
  await expect(card.getByText(/installed skill has been edited/)).toBeVisible();
  await expect(act).toHaveCount(0);
});

test("the slash picker excludes unavailable skills and never swaps a revision or recipient under a draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Editorial");
  const save = async (name: string, body: string) =>
    (await app.call("skills.save", { name, body, description: "Edit first" }, ws)) as Skill;
  const a = await save("review-copy", "Review spelling");
  const b = await save("review-web", "Review links");
  const off = await save("review-old", "Review older posts");
  await app.call("skills.switch", { id: off.id, on: false }, ws);
  const lead = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
  await app.call("agents.update", { id: lead.id, skills: [a.id, off.id] }, ws);
  await app.open(page, "/chat/new", ws);
  const area = page.locator("textarea").first();
  await area.pressSequentially("/review");
  await expect(page.getByRole("option", { name: /review-copy/ })).toBeVisible();
  await expect(page.getByRole("option", { name: /review-web|review-old/ })).toHaveCount(0);
  await area.press("Enter");
  await expect(area).toHaveValue("");
  await area.fill("Check the heading");
  const send = page.getByRole("button", { name: "Send", exact: true });
  const remove = page.getByRole("button", { name: "Remove requested skill" });
  await expect(remove).toBeVisible();
  await expect(send).toBeEnabled();
  await save(a.name, "New instructions");
  await expect(send).toBeDisabled();
  await area.press("Enter");
  await expect(area).toHaveValue("Check the heading");
  await remove.click();
  await area.press("End");
  await area.pressSequentially(" @skill:review");
  await expect(page.getByRole("option", { name: /review-copy/ })).toBeVisible();
  await area.press("Tab");
  await expect(remove).toBeVisible();
  await expect(area).toHaveValue("Check the heading ");
  await remove.click();
  await area.fill("Check the heading");
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Use a skill", exact: true }).click();
  await page.getByRole("menuitem", { name: /review-copy/ }).click();
  await expect(area).toHaveValue("Check the heading");
  await app.call("agents.update", { id: lead.id, skills: [b.id] }, ws);
  await expect(send).toBeDisabled();
  await remove.click();
  await expect(send).toBeEnabled();
});
