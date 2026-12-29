import { expect, test } from "./fixtures";
import type { Approval, ChatAlertPause, ChatJobs, Conversation, Run, Task } from "../../src/contracts";

test("keep a finished background task across turns, review its thread and quote without sending", async ({
  page,
  app,
}, info) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const ws = await app.workspace("Studio jobs");
  const c = (await app.call("conversations.create", { title: "Campaign review" }, ws)) as Conversation;
  const path = "/chat/" + c.id;
  await app.call("messages.send", { conversation_id: c.id, text: "Check the campaign draft" }, ws);
  await app.open(page, path, ws);
  const main = page.getByRole("textbox", { name: "Message Chausar", exact: true }).first();
  await main.fill("Keep the first draft");
  const jobs = page.getByRole("region", { name: "Background tasks" });
  await expect(jobs).toHaveCount(0);
  await page.getByRole("button", { name: "More for this conversation" }).focus();
  await page.keyboard.press("Enter");
  const entry = page.getByRole("menuitem", { name: /^New task/ });
  await expect(entry).toBeVisible();
  await page.keyboard.press("n");
  await expect(entry).toBeFocused();
  await page.screenshot({ path: info.outputPath("quick-start.png") });
  await page.keyboard.press("Enter");
  const create = page.getByRole("dialog", { name: "New task" });
  await create.getByLabel("What needs doing").fill("Proofread the headline");
  await create.getByRole("button", { name: "Add and start · Chausar", exact: true }).click();
  await page.getByRole("button", { name: "Close panel" }).click();
  const first = jobs.getByRole("button", { name: /Proofread the headline/ });
  await expect(first).toHaveAccessibleName(/New result/);
  const about = { type: "conversation", id: c.id };
  const tasks = async () => (await app.call("tasks.chat_jobs", { id: c.id }, ws)) as ChatJobs;
  const initial = await tasks();
  const work = initial.jobs[0]!;
  expect(work.conversation_id).toBeTruthy();
  const wait = (await app.call("tasks.create", { title: "Collect photos" }, ws)) as Task;
  const next = (await app.call(
    "tasks.create",
    { title: "Choose the cover", agent_id: c.agent_ids[0], about, depends_on: [wait.id] },
    ws,
  )) as Task;
  await app.call("messages.send", { conversation_id: c.id, text: "Start another turn" }, ws);
  await expect(main).toHaveValue("Keep the first draft");
  const second = jobs.getByRole("button", { name: /Choose the cover/ });
  await expect(second).toHaveAccessibleName(/Waiting/);
  await second.focus();
  await page.keyboard.press("ArrowRight");
  await expect(first).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(jobs.getByText("Here is a short answer.")).toBeVisible();
  await expect(first).not.toHaveAccessibleName(/New result/);
  await page.screenshot({ path: info.outputPath("tasks.png") });
  await page.keyboard.press("Escape");
  await expect(first).toBeFocused();
  await first.click();
  await jobs.getByRole("button", { name: "Open work chat" }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  const other = panel.getByRole("textbox", { name: /Message Chausar/ });
  await other.fill("Keep the second draft");
  const switcher = page.getByRole("button", { name: "New conversation", exact: true });
  const count = jobs.getByRole("button", { name: "Tasks in this chat" });
  await expect(switcher).toBeVisible();
  const control = (await switcher.boundingBox())!;
  const countBox = (await count.boundingBox())!;
  expect(control.y + control.height <= countBox.y || control.x + control.width <= countBox.x).toBe(true);
  await page.screenshot({ path: info.outputPath("threads.png") });
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(main).toHaveValue("Keep the first draft");
  await page.reload();
  await expect(first).not.toHaveAccessibleName(/New result/);
  await first.click();
  await jobs.getByRole("button", { name: "Open work chat" }).click();
  await expect(other).toHaveValue("Keep the second draft");
  await page.getByRole("button", { name: "Close panel" }).click();
  await first.click();
  const messages = () => app.call("messages.list", { conversation_id: c.id }, ws);
  const before = await messages();
  await jobs.getByRole("button", { name: "Quote in draft" }).click();
  await expect(main).toHaveValue("Keep the first draft\n\n> Here is a short answer.\n\n");
  expect(await messages()).toEqual(before);
  await app.call("tasks.update", { id: wait.id, event: "cancel" }, ws);
  await expect(second).toHaveAccessibleName(/Needs your help/);
  await second.click();
  await expect(jobs.getByText(/Collect photos/)).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("attention-390.png") });
  await jobs.getByRole("button", { name: "Tasks in this chat" }).click();
  const all = page.getByRole("dialog", { name: "Tasks in this chat" });
  await all.getByRole("button", { name: /Finished 1/ }).click();
  await expect(all.getByRole("button", { name: /Choose the cover/ })).toHaveCount(0);
  await all.getByRole("button", { name: /Proofread the headline/ }).click();
  await all.getByRole("button", { name: "View task" }).click();
  await expect(all).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(work.id));
  expect((await tasks()).jobs.map((j) => j.id)).toEqual([next.id, work.id]);
});

test("background jobs stay in their own chat, in Hindi on a narrow screen", async ({ app, page }, info) => {
  const ws = await app.workspace("Local tasks");
  const c = (await app.call("conversations.create", { title: "Summer launch" }, ws)) as Conversation;
  const blank = (await app.call("conversations.create", { title: "Other shop" }, ws)) as Conversation;
  const job = (await app.call(
    "tasks.create",
    {
      title: "Identify promising leads",
      about: { type: "conversation", id: c.id },
      agent_id: c.agent_ids[0],
    },
    ws,
  )) as Task;
  await expect
    .poll(async () => ((await app.call("tasks.get", { id: job.id }, ws)) as Task).state)
    .toBe("done");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
  });
  await app.open(page, "/chat", ws);
  const link = page.getByRole("link", { name: /Summer launch के काम/ });
  await expect(link).toHaveText("नया नतीजा");
  await page.screenshot({ path: info.outputPath("narrow-jobs.png") });
  await link.click();
  const all = page.getByRole("dialog", { name: "इस चैट के काम" });
  await expect(all.getByRole("button", { name: /Identify promising leads/ })).toBeVisible();
  await page.keyboard.press("Escape");
  const jobs = page.getByRole("region", { name: "साथ चल रहे काम" });
  await jobs.getByRole("button", { name: /Identify promising leads/ }).click();
  await expect(jobs.getByRole("button", { name: "काम की चैट खोलें" })).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
  await page.screenshot({ path: info.outputPath("hindi.png") });
  await app.open(page, "/chat/" + blank.id, ws);
  await expect(jobs).toHaveCount(0);
});

test("the same job on a second agent drops the first preview, preserves receipts and shows the running attempt", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Cross-check");
  const lead = (await app.call("agents.lead", {}, ws)) as { id: string };
  const agent = (await app.call("agents.create", { name: "Ira" }, ws)) as { id: string };
  const c = (await app.call(
    "conversations.create",
    { title: "Stock review", kind: "group", agent_ids: [lead.id, agent.id] },
    ws,
  )) as Conversation;
  const title =
    "Prepare the summer catalogue and verify every order number against the quantity and delivery location before Friday";
  const first = (await app.call(
    "tasks.create",
    { title, about: { type: "conversation", id: c.id }, agent_id: lead.id },
    ws,
  )) as Task;
  await app.open(page, "/chat/" + c.id, ws);
  const jobs = page.getByRole("region", { name: "Background tasks" });
  const chip = jobs.getByRole("button", { name: /Prepare the summer catalogue/ });
  await expect(chip).toHaveAccessibleName(/New result/);
  await chip.click();
  await expect(jobs.getByText("Here is a short answer.")).toBeVisible();
  const second = (await app.call(
    "tasks.delegate",
    { id: first.id, agent: agent.id, brief: "Make a long list of supplies" },
    ws,
  )) as Task;
  expect(second.run_id).not.toEqual(first.run_id);
  await expect(chip).toHaveAttribute("aria-expanded", "false");
  const history = page.getByRole("button", { name: "Conversations", exact: true });
  await history.click();
  const row = page.getByRole("link", { name: /Tasks in Stock review/ });
  await expect(row).toHaveAccessibleName(/open task/);
  await expect(jobs.getByText("Here is a short answer.")).toHaveCount(0);
  await chip.click();
  await expect(jobs.getByText("Ira", { exact: true })).toBeVisible();
  await expect(jobs.getByText("Attempt 2")).toBeVisible();
  await expect(jobs.getByRole("button", { name: "Quote in draft" })).toHaveCount(0);
  await jobs.getByRole("button", { name: "Attempt history" }).click();
  const before = jobs.getByRole("button", { name: /Chausar.*Done/ });
  await expect(before).toBeVisible();
  await page.screenshot({ path: info.outputPath("attempts.png") });
  await before.click();
  await expect(page).toHaveURL(new RegExp(first.run_id!));
  await expect(history).toHaveAttribute("aria-expanded", "false");
  await page.getByRole("button", { name: "Close panel" }).click();
  await history.click();
  await expect(chip).toHaveAccessibleName(/New result/, { timeout: 15000 });
  await expect(row).toHaveAccessibleName(/New result/);
  await chip.click();
  await expect(jobs.getByText(/Line 1 of the list/)).toBeVisible();
  await expect(jobs.getByText("Here is a short answer.")).toHaveCount(0);
});

test("a missing prerequisite has a reason in the agent dock and cancellation removes it", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Dock shop");
  const agent = (await app.call("agents.create", { name: "Aditya" }, ws)) as { id: string };
  await page.setViewportSize({ width: 390, height: 610 });
  await app.open(page, "/index.html?compact=1", ws);
  await page.getByRole("button", { name: /^Aditya/ }).click();
  await page.getByRole("textbox").first().fill("Check the studio opening.");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByRole("article").nth(1)).toBeVisible();
  const c = ((await app.call("conversations.list", {}, ws)) as Conversation[]).find((c) =>
    c.agent_ids.includes(agent.id),
  )!;
  const dep = (await app.call("tasks.create", { title: "Find the venue" }, ws)) as Task;
  const job = (await app.call(
    "tasks.create",
    {
      title: "Choose dates",
      agent_id: agent.id,
      depends_on: [dep.id],
      about: { type: "conversation", id: c.id },
    },
    ws,
  )) as Task;
  const jobs = page.getByRole("region", { name: "Background tasks" });
  const chip = jobs.getByRole("button", { name: /Choose dates/ });
  await chip.click();
  await app.call("tasks.update", { id: dep.id, event: "cancel" }, ws);
  await expect(jobs).toHaveCount(1);
  await expect(jobs.getByText(/Find the venue/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("dock.png") });
  await app.call("tasks.update", { id: job.id, event: "cancel" }, ws);
  await expect(jobs).toHaveCount(0);
});

test("chat list reads one status batch with no result bodies and opens waiting work from its row", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Article room");
  const c = (await app.call("conversations.create", { title: "Press review" }, ws)) as Conversation;
  for (let i = 0; i < 24; i++) await app.call("conversations.create", { title: "Review " + i }, ws);
  const before = (await app.call("tasks.create", { title: "First draft" }, ws)) as Task;
  await app.call(
    "tasks.create",
    {
      agent_id: c.agent_ids[0],
      title: "Publish checklist",
      about: { type: "conversation", id: c.id },
      depends_on: [before.id],
    },
    ws,
  );
  const batches: string[][] = [];
  const jobs: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "tasks.chat_activity") batches.push(frame.input.ids);
      if (frame.op === "tasks.chat_jobs") jobs.push(frame.input.id);
    }),
  );
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const row = page.getByRole("link", { name: /Tasks in Press review/ });
  await expect(row).toHaveAccessibleName(/open task/);
  await page.getByRole("button", { name: "Filter conversations" }).click();
  await page.getByText("Unfinished work", { exact: true }).click();
  await expect(row).toBeVisible();
  await expect(page.getByRole("link", { name: "Review 2", exact: true })).toHaveCount(0);
  expect(batches).toHaveLength(1);
  expect(batches[0]).toHaveLength(25);
  expect(jobs).toEqual([]);
  await app.call("tasks.update", { id: before.id, event: "cancel" }, ws);
  await expect(row).toHaveAccessibleName(/Needs your help/);
  await row.click();
  const all = page.getByRole("dialog", { name: "Tasks in this chat" });
  await expect(all.getByRole("button", { name: /Needs your help 1/ })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await all.getByRole("button", { name: /Publish checklist/ }).click();
  await expect(all.getByText(/First draft/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("waiting.png") });
});

test("desktop quick switch orders approvals, waiting work, replies and background tasks by their changes", async ({
  app,
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const ws = await app.workspace("Print activity");
  const other = await app.workspace("Separate shop");
  const create = (title: string, workspace = ws) =>
    app.call("conversations.create", { title }, workspace) as Promise<Conversation>;
  const draftChat = await create("Fold guide");
  const reply = await create("Delivery notes");
  const waiting = await create("Paper choices");
  const consent = await create("Copy review");
  const secret = await create("Other shop notebook", other);
  await app.call("tasks.create", { title: "Other shop job", agent_id: secret.agent_ids[0] }, other);

  const prerequisite = (await app.call("tasks.create", { title: "Confirm stock" }, ws)) as Task;
  const background = (await app.call(
    "tasks.create",
    {
      title: "Reserve sample stock",
      agent_id: draftChat.agent_ids[0],
      about: { type: "conversation", id: draftChat.id },
      depends_on: [prerequisite.id],
    },
    ws,
  )) as Task;
  const pause = (await app.call("conversations.alert_pause", { id: reply.id }, ws)) as ChatAlertPause;
  await app.call(
    "conversations.set_alert_pause",
    { id: reply.id, mode: "mute", revision: pause.revision },
    ws,
  );

  const send = async (chat: Conversation, text: string) => {
    const { run_id } = (await app.call("messages.send", { conversation_id: chat.id, text }, ws)) as {
      run_id: string;
    };
    return () => app.call("runs.get", { id: run_id }, ws) as Promise<Run>;
  };
  app.ai.turns.push({
    when: "Find a paper size",
    steps: [
      () => ({ tool: { name: "messages.ask", input: { question: "Which size?", person_only: true } } }),
    ],
  });
  const question = await send(waiting, "Find a paper size");
  await expect.poll(async () => (await question()).state).toBe("waiting");
  await app.call("agents.update", { id: consent.agent_ids[0], autonomy: "suggest" }, ws);
  app.ai.turns.push({
    when: "Prepare a sample note",
    steps: [
      () => ({ tool: { name: "files.write", input: { path: "sample.txt", text: "Synthetic sample" } } }),
    ],
  });
  await send(consent, "Prepare a sample note");
  const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
  await expect.poll(async () => (await pending())[0]?.tool).toBe("files.write");
  const approval = (await pending())[0]!;

  await app.open(page, "/chat/" + draftChat.id, ws);
  const draft = page.getByRole("textbox", { name: "Message Chausar", exact: true }).first();
  await draft.fill("Keep these layout notes as a draft");
  const quick = page.getByRole("button", { name: /Quick switch/ });
  await quick.click();
  const dialog = page.getByRole("dialog", { name: "Agents and chats" });
  const feed = dialog.getByRole("region", { name: "Recent activity" });
  await feed.getByRole("button", { name: "Show more" }).click();
  const activity = feed.getByRole("list").getByRole("link");
  const approvalRow = activity.filter({ hasText: "Approval needed" });
  const waitRow = activity.filter({ hasText: waiting.title });
  const taskRow = activity.filter({ hasText: background.title });
  const replyRow = activity.filter({ hasText: reply.title });
  await expect(approvalRow).toHaveAttribute("href", "/approvals?panel=approval:" + approval.id);
  await expect(waitRow).toContainText("Waiting");
  await expect(taskRow).toContainText("Waiting for another task");
  await expect(dialog).not.toContainText(/Other shop|Keep these layout notes/);

  // A reply arrives while the list is open. Muting suppresses the alert, but the unread marker remains.
  const delivery = await send(reply, "Check the packing slip");
  await expect.poll(async () => (await delivery()).state).toBe("done");
  await expect(activity.first()).toContainText(reply.title);
  await expect(replyRow.getByLabel("Chat alerts muted")).toBeVisible();
  await expect(replyRow.getByLabel("1 unread")).toBeVisible();
  await expect(replyRow).not.toContainText("Check the packing slip");

  // A task that was created before the other work moves ahead when its prerequisite is dropped.
  await app.call("tasks.update", { id: prerequisite.id, event: "cancel" }, ws);
  const changed = (await app.call("tasks.get", { id: background.id }, ws)) as Task;
  await expect(activity.first()).toContainText(background.title);
  await expect(taskRow).toContainText("Needs your help");
  await expect(taskRow.locator("time")).toHaveAttribute(
    "datetime",
    new Date(changed.updated_at).toISOString(),
  );
  await expect(taskRow).toHaveAttribute("href", "/work?panel=task:" + background.id);

  await replyRow.click();
  await expect(page).toHaveURL(new RegExp("/chat/" + reply.id));
  await quick.click();
  await feed.getByRole("button", { name: "Show more" }).click();
  await dialog.getByRole("link", { name: /Fold guide.*Draft/ }).click();
  await expect(draft).toHaveValue("Keep these layout notes as a draft");
  expect(await pending()).toHaveLength(1);
});
