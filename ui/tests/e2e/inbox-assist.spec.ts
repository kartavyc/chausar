// A real inbox and engine with invented local Telegram and AI servers.
import { test, expect, type Stage } from "./fixtures";
import { standIn } from "../look/connect-seed";

async function mailbox(app: Stage, ws: string, url: string) {
  const step = (await app.call(
    "connections.start",
    {
      connector: "telegram",
      config: { base_url: url, long_poll_seconds: 0, poll_seconds: 2, timeout_seconds: 2 },
    },
    ws,
  )) as { connection_id: string };
  await app.call(
    "connections.finish",
    { connection_id: step.connection_id, values: { token: "123:test" } },
    ws,
  );
  await expect.poll(async () => ((await app.call("inbox.threads", {}, ws)) as unknown[]).length).toBe(3);
}

test("filter across the inbox, clarify a reply, edit or undo it without sending", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Reply desk");
  const stand = await standIn();
  try {
    await mailbox(app, ws, stand.url);
    await app.open(page, "/inbox", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button("Filters").click();
    const filters = page.getByRole("dialog", { name: "Filter conversations" });
    await filters.getByRole("combobox", { name: "Channel" }).click();
    await page.getByRole("option", { name: "Telegram" }).click();
    await filters.getByRole("checkbox", { name: "Unread only" }).check();
    await filters.getByLabel("Sender or domain").fill("5001");
    await button("Apply filters").click();
    await expect(button("Filters (3)")).toBeVisible();
    await expect(button("Meera Iyer")).toBeVisible();
    await expect(button("रोहन शर्मा")).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("threads.png") });
    await button("Meera Iyer").click();
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await reply.fill("My original note");
    let calls = 0;
    const answer = (question: string, reply: string) => () => {
      calls++;
      return { text: JSON.stringify({ summary: "Meera needs another time.", question, reply }) };
    };
    app.ai.turns.push({
      when: "Prepare a short, editable reply",
      steps: [answer("Is Friday morning free?", "Could you suggest a time?")],
    });
    const ask = button("Ask for a draft");
    await ask.press("Enter");
    await expect(page.getByText(/Files and unsent drafts stay out/)).toBeVisible();
    expect(calls).toBe(0);
    await button("Suggest a reply").click();
    await expect(page.getByText(/Is Friday morning free/)).toBeVisible({ timeout: 15000 });
    await expect(reply).toHaveValue("My original note");
    app.ai.turns.push({ when: "Only 11 am works", steps: [answer("", "Does 11 am Friday suit you?")] });
    await page.getByLabel("Clarify or change the reply").fill("Only 11 am works");
    await button("Ask again").click();
    await expect(page.getByText("Does 11 am Friday suit you?")).toBeVisible({ timeout: 15000 });
    await page.screenshot({ path: info.outputPath("preview.png") });
    await page.setViewportSize({ width: 390, height: 844 });
    await button("Replace my draft").scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath("preview-phone.png") });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await button("Replace my draft").click();
    await expect(reply).toHaveValue("Does 11 am Friday suit you?");
    await button("Undo suggestion").click();
    await expect(reply).toHaveValue("My original note");
    await ask.click();
    await button("Suggest a reply").click();
    await expect(page.getByText(/Is Friday morning free/)).toBeVisible({ timeout: 15000 });
    await reply.fill("My newer, private draft");
    await expect(button("Replace my draft")).toHaveCount(0);
    await button("Discard suggestion").click();
    await expect(reply).toHaveValue("My newer, private draft");
    await button("All conversations").click();
    await button("Clear filters").click();
    await expect(button("रोहन शर्मा")).toBeVisible();
    expect(calls).toBe(3);
    expect(stand.sent).toEqual([]);
  } finally {
    stand.server.close();
  }
});

test("a new agent taking responsibility blocks a saved suggestion until review", async ({ app, page }) => {
  const ws = await app.workspace("Shared inbox");
  const stand = await standIn();
  try {
    await mailbox(app, ws, stand.url);
    const agent = (await app.call("agents.create", { name: "Sita" }, ws)) as { id: string };
    const [row] = (await app.call("inbox.threads", { sender: "5001" }, ws)) as { id: string }[];
    await app.open(page, "/inbox?t=" + row!.id, ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    app.ai.turns.push({
      when: "Prepare a short, editable reply",
      steps: [
        () => ({
          text: JSON.stringify({ summary: "A booking", question: "", reply: "Let me check availability." }),
        }),
      ],
    });
    await button("Ask for a draft").click();
    await button("Suggest a reply").click();
    await button("Use and edit").click();
    await button("Save as draft").click();
    await expect(page.getByText("Your draft", { exact: true })).toBeVisible();
    await app.call("inbox.assign", { thread_id: row!.id, agent_id: agent.id }, ws);
    await button("Use text in new reply").click();
    await expect(button("Send")).toBeDisabled();
    await button("I reviewed the changes").click();
    await expect(button("Send")).toBeEnabled();
    await button("Ask for a draft").click();
    await expect(page.getByText("Draft with Sita")).toBeVisible();
    await button("Discard suggestion").click();
    expect(stand.sent).toEqual([]);
  } finally {
    stand.server.close();
  }
});

test("save facts once for an account, review before use and remove them", async ({ app, page }, info) => {
  const ws = await app.workspace("Reply facts");
  const stand = await standIn();
  try {
    await mailbox(app, ws, stand.url);
    const [row] = (await app.call("inbox.threads", { sender: "5001" }, ws)) as { id: string }[];
    await app.open(page, "/inbox?t=" + row!.id, ws);
    app.ai.asked = [];
    app.ai.turns.push({
      when: "Prepare a short, editable reply",
      steps: [
        () => ({ text: JSON.stringify({ summary: "Scheduling", question: "", reply: "Which day works?" }) }),
      ],
    });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const detail = "Weekday classes start at 5 pm.";
    const include = page.getByRole("checkbox", { name: "Include these facts in this draft" });
    await button("Ask for a draft").click();
    await button("Add reply facts").click();
    await page.getByLabel("One fact per line").fill(detail + "\nClosed on Fridays.");
    await button("Save reply facts").click();
    await expect(include).not.toBeChecked();
    await expect(page.getByText(detail, { exact: true })).toBeVisible();
    await button("Suggest a reply").click();
    await expect(page.getByText("Which day works?", { exact: true })).toBeVisible({ timeout: 15000 });
    expect(JSON.stringify(app.ai.asked)).not.toContain(detail);
    await include.check();
    await expect(button("Use and edit")).toHaveCount(0);
    await button("Suggest a reply").click();
    await expect(page.getByText("Which day works?", { exact: true })).toBeVisible({ timeout: 15000 });
    expect(JSON.stringify(app.ai.asked)).toContain(detail);
    await button("Discard suggestion").click();
    await page.reload();
    await page.setViewportSize({ width: 390, height: 844 });
    await button("Ask for a draft").click();
    await expect(page.getByText(detail, { exact: true })).toBeVisible();
    await expect(include).not.toBeChecked();
    await include.scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath("account-facts.png") });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await button("Edit reply facts").click();
    await page.getByLabel("One fact per line").fill("");
    await button("Remove all reply facts").click();
    await expect(button("Add reply facts")).toBeVisible();
    await expect(include).toHaveCount(0);
    expect(stand.sent).toEqual([]);
  } finally {
    stand.server.close();
  }
});

test("saved replies and a shared signature stay with the account, allow undo and never send on insert", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Team replies");
  const stand = await standIn();
  try {
    await mailbox(app, ws, stand.url);
    const [row] = (await app.call("inbox.threads", { sender: "5001" }, ws)) as { id: string }[];
    const id = row!.id;
    const state = async () =>
      (await app.call("inbox.thread", { id }, ws)) as { messages: unknown[]; route: string };
    const first = await state();
    await app.open(page, "/inbox?t=" + id, ws);
    app.ai.asked = [];
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const signature = "Workshop team\nSaturday studio";
    const body = "Which day would you like to try a class?";
    await reply.fill("Thanks for asking.");
    await button("Saved replies").click();
    await button("New saved reply").click();
    await expect(page.getByText(/to Meera Iyer \(5001\)/)).toBeVisible();
    await page.getByLabel("Reply name").fill("Trial class");
    await page.getByLabel("Reply text").fill(body);
    await button("Save for team").click();
    await button("Business signature").click();
    await page.getByLabel("Signature text").fill(signature);
    await button("Save for team").click();
    await expect(page.getByRole("checkbox", { name: "Include business signature" })).toBeChecked();
    await page.screenshot({ path: info.outputPath("saved-replies.png") });
    await button("Add to reply").click();
    await expect(reply).toHaveValue(["Thanks for asking.", body, signature].join("\n\n"));
    await button("Undo saved reply").click();
    await expect(reply).toHaveValue("Thanks for asking.");
    await button("Saved replies").click();
    await page.getByRole("checkbox", { name: "Include business signature" }).check();
    await button("Add to reply").click();
    await button("Saved replies").click();
    await expect(page.getByRole("checkbox", { name: "Signature already included" })).toBeDisabled();
    const dialog = page.getByRole("dialog", { name: "Saved replies" });
    await dialog.getByPlaceholder("Search saved replies").fill("trial");
    await dialog.getByRole("button", { name: /Trial class/ }).click();
    await button("Add to reply").click();
    await expect(reply).toHaveValue(["Thanks for asking.", body, signature].join("\n\n"));
    await page.reload();
    await page.setViewportSize({ width: 390, height: 844 });
    await button("Saved replies").click();
    await dialog.getByRole("button", { name: /Trial class/ }).click();
    await page.screenshot({ path: info.outputPath("saved-narrow.png") });
    expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    const conversation = { thread_id: id, route: first.route };
    const library = (await app.call("inbox.reply_library", conversation, ws)) as { revision: string };
    await app.call(
      "inbox.save_reply_library",
      { conversation, expected: library.revision, signature: "", replies: [] },
      ws,
    );
    await button("Add to reply").click();
    await button("Load latest replies").click();
    await expect(page.getByText("No saved replies for this account yet.")).toBeVisible();
    await dialog.getByRole("button", { name: "Close", exact: true }).last().click();
    await expect(reply).toHaveValue("");
    expect((await state()).messages).toHaveLength(first.messages.length);
    expect(JSON.stringify(app.ai.asked)).not.toContain("Workshop team");
  } finally {
    stand.server.close();
  }
});

test("review a waiting reply from the conversation and edit a copy without sending", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Fictional appointment desk");
  const stand = await standIn();
  try {
    await mailbox(app, ws, stand.url);
    await page.setViewportSize({ width: 1280, height: 800 });
    await app.open(page, "/inbox", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button("Meera Iyer").click();
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await reply.fill("I have a place at eleven.");
    await button("Save as draft").click();
    const action = button("Review draft");
    await expect(action).toBeInViewport();
    await action.press("Enter");
    const dialog = page.getByRole("dialog", { name: "Review draft" });
    await expect(dialog).toContainText("5001");
    await expect(dialog).toContainText("I have a place at eleven.");
    await expect(dialog.getByRole("button", { name: "Send this reply" })).toBeEnabled();
    await page.setViewportSize({ width: 390, height: 780 });
    expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    await button("Edit a copy").click();
    await expect(reply).toBeFocused();
    await expect(reply).toHaveValue("I have a place at eleven.");
    await reply.fill("Would noon work?");
    await button("All conversations").click();
    await button("Meera Iyer").click();
    await expect(reply).toHaveValue("Would noon work?");
    await action.click();
    await expect(dialog).toContainText("I have a place at eleven.");
    await expect(button("Edit a copy")).toBeDisabled();
    await page.keyboard.press("Escape");
    await expect(action).toBeFocused();
    expect(stand.sent).toEqual([]);
  } finally {
    stand.server.close();
  }
});
