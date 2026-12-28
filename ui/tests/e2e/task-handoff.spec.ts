import { DatabaseSync } from "node:sqlite";
import { caller } from "./seed";
import type { Agent, Conversation, Task, Pairing, HandoffOptions } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

async function finished(app: Stage, hi = false) {
  const ws = await app.workspace(hi ? "साझा काम" : "Bright studio");
  const author = (await app.call("agents.create", { name: hi ? "आशा" : "Asha" }, ws)) as Agent;
  const target = (await app.call("agents.create", { name: hi ? "रवि" : "Ravi" }, ws)) as Agent;
  const group = (await app.call(
    "conversations.create",
    { title: "Design", kind: "group", agent_ids: [author.id, target.id] },
    ws,
  )) as Conversation;
  const title = hi ? "गर्मी के लिए दो रंग चुनें" : "Pick colours for the summer catalogue";
  const result = hi
    ? "हल्के पीले रंग के साथ गहरा नीला रखें।"
    : "Use navy for headings and soft yellow for the cover.";
  app.ai.turns = [{ when: title, steps: [() => ({ text: result })] }];
  const first = (await app.call(
    "tasks.create",
    {
      title,
      brief: "Original instructions from the owner",
      agent_id: author.id,
      about: { type: "conversation", id: group.id },
    },
    ws,
  )) as Task;
  const get = async () => (await app.call("tasks.get", { id: first.id }, ws)) as Task;
  await expect.poll(async () => (await get()).state).toBe("done");
  const task = await get();
  expect(task.result).toBe(result);
  const children = async () => (await app.call("tasks.list", { parent_id: task.id }, ws)) as Task[];
  return { ws, task, target, author, get, children, result };
}

for (const hi of [false, true]) {
  test(
    "preview one exact result in a linked follow-up, keep original complete " +
      (hi ? "Hindi phone" : "desktop"),
    async ({ app, page }, info) => {
      const { ws, task, target, get, children, result } = await finished(app, hi);
      if (hi) {
        await page.setViewportSize({ width: 360, height: 740 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
        );
      }
      await app.open(page, "/work?focus=finished&who=" + task.agent_id + "&panel=task:" + task.id, ws);
      const action = hi ? "अगला काम सौंपें" : "Start a follow-up";
      await page.getByRole("combobox", { name: action }).click();
      await page.getByRole("option", { name: target.name }).click();
      const dialog = page.getByRole("dialog", { name: action });
      const check = dialog.getByRole("checkbox");
      await expect(check).not.toBeChecked();
      await expect(dialog).toContainText(result);
      const title = hi ? "कैटलॉग के लिए शीर्षक लिखें" : "Write three cover headlines";
      const instructions = hi ? "हर शीर्षक पाँच शब्दों का हो।" : "Keep each headline under five words.";
      await dialog.getByLabel(hi ? "नया काम" : "New task").fill(title);
      await dialog.getByLabel(hi ? /इस कोशिश/ : /Directions/).fill(instructions);
      await check.click();
      await page.screenshot({
        path: info.outputPath(hi ? "hindi.png" : "follow-up.png"),
        animations: "disabled",
      });
      const preview = dialog.getByRole("button", { name: hi ? /पहले देखें|झलक देखें/ : "Preview" });
      await preview.click();
      await expect(dialog).toContainText(instructions);
      await expect(dialog).toContainText(result);
      expect(await children()).toHaveLength(0);
      await expect
        .poll(() => page.evaluate(() => document.documentElement.scrollWidth))
        .toBe(page.viewportSize()!.width);
      await page.screenshot({
        path: info.outputPath(hi ? "hindi-review.png" : "review.png"),
        animations: "disabled",
      });
      await dialog.getByRole("button", { name: hi ? "अगला काम शुरू करें" : "Start follow-up" }).click();
      await expect(dialog).toHaveCount(0);
      await expect.poll(async () => (await children())[0]?.state).toBe("done");
      const child = (await children())[0]!;
      expect(child).toMatchObject({ agent_id: target.id, parent_id: task.id, title, brief: "", attempts: 1 });
      expect(await get()).toEqual(task);
      await expect(page).toHaveURL(new RegExp(child.id));
      await page.getByRole("button", { name: hi ? "मूल काम खोलें" : "Open original task" }).click();
      await expect(page).toHaveURL(new RegExp(task.id));
      const related = page.getByRole("region", { name: hi ? "अगले काम" : "Follow-up tasks" });
      const row = related.getByRole("button", { name: new RegExp(title) });
      await expect(row).toContainText(target.name);
      await expect(row).toContainText(hi ? "नतीजा जाँचें" : "Review result");
      await page.screenshot({
        path: info.outputPath(hi ? "hindi-links.png" : "links.png"),
        animations: "disabled",
      });
      await row.click();
      await expect(page).toHaveURL(new RegExp(child.id));
      await page.getByRole("button", { name: hi ? "मूल काम खोलें" : "Open original task" }).click();
      await expect(page).toHaveURL(new RegExp(task.id));
      const query = new URL(page.url()).searchParams;
      expect(query.get("focus")).toBe("finished");
      expect(query.get("who")).toBe(task.agent_id);
      if (!hi) {
        const room = "/chat/" + task.about!.id;
        await page.goto(app.url + room);
        const draft = page.getByRole("textbox", { name: /Message Asha/ }).first();
        await draft.fill("Keep this private edit in the draft");
        const jobs = page.getByRole("region", { name: "Background tasks" });
        await jobs.getByRole("button", { name: /Pick colours/ }).click();
        await jobs.getByRole("button", { name: "View task" }).click();
        await row.click();
        await expect(page).toHaveURL(new RegExp(child.id));
        await page.getByRole("button", { name: "Open original task" }).click();
        await expect(row).toBeVisible();
        await page.getByRole("button", { name: "Close panel" }).click();
        await expect(draft).toHaveValue("Keep this private edit in the draft");
        expect(new URL(page.url()).pathname).toBe(room);
        expect(await app.call("messages.list", { conversation_id: task.about!.id }, ws)).toEqual([]);
      }
    },
  );
}

test("two windows cannot create the same follow-up twice", async ({ app, page, context }) => {
  const { ws, task, target, children } = await finished(app);
  const other = await context.newPage();
  for (const tab of [page, other]) {
    await app.open(tab, "/work?panel=task:" + task.id, ws);
    await tab.getByRole("combobox", { name: "Start a follow-up" }).click();
    await tab.getByRole("option", { name: target.name }).click();
    const dialog = tab.getByRole("dialog", { name: "Start a follow-up" });
    await dialog.getByLabel("New task").fill("Review cover colours");
    await dialog.getByRole("checkbox").click();
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.getByText(/Quote from/)).toBeVisible();
  }
  await page.getByRole("button", { name: "Start follow-up" }).click();
  await expect.poll(async () => (await children()).length).toBe(1);
  await other.getByRole("button", { name: "Start follow-up" }).click();
  const stale = other.getByRole("dialog", { name: "Start a follow-up" });
  // Either the subscription or the transactional save can report the change first.
  await expect(stale).toContainText("The task or team changed.");
  await expect(stale.getByRole("button", { name: "Start follow-up" })).toBeDisabled();
  expect(await children()).toHaveLength(1);
  await other.close();
});

test("a shared task cannot attach a personal result or be handed off as the owner by a paired member", async ({
  app,
  browser,
}) => {
  const { ws, task, target, children } = await finished(app);
  const personal = (await app.call("workspaces.create", { kind: "personal", name: "Personal desk" })) as {
    id: string;
  };
  const privateAgent = (await app.call("agents.lead", {}, personal.id)) as Agent;
  const local = (await app.call(
    "tasks.create",
    { agent_id: privateAgent.id, title: "Private list" },
    personal.id,
  )) as Task;
  await expect
    .poll(async () => ((await app.call("tasks.get", { id: local.id }, personal.id)) as Task).state)
    .toBe("done");
  const req = { id: task.id, agent_id: target.id };
  const options = (await app.call("tasks.handoff_options", req, ws)) as HandoffOptions;
  expect(options.results.map((x) => x.run_id)).toEqual([task.run_id]);
  const input = {
    ...req,
    expected_update: task.updated_at,
    expected_state: task.state,
    expected_attempts: task.attempts,
    expected_run: task.run_id,
    expected_agent: task.agent_id,
    expected_agent_update: target.updated_at,
    details: {
      revision: options.revision,
      instructions: "Compare dates",
      follow_up_title: "Second look",
      result_run: local.run_id,
    },
  };
  await expect(app.call("tasks.handoff", input, ws)).rejects.toThrow();
  await expect(app.call("tasks.handoff_options", { ...req, id: local.id }, ws)).rejects.toThrow();
  const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Second desk" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const member = caller(app.url, ok.token);
  await expect(member("tasks.handoff_options", req, ws)).rejects.toThrow();
  await expect(
    member("tasks.handoff", { ...input, details: { ...input.details, result_run: task.run_id } }, ws),
  ).rejects.toThrow();
  const tab = await browser.newPage();
  await tab.goto(app.url + "/#token=" + ok.token);
  await expect(tab.locator("main").first()).toBeVisible();
  await tab.goto(app.url + "/work?panel=task:" + task.id);
  await expect(tab.getByRole("complementary", { name: "Details" })).toContainText(task.title);
  await expect(tab.getByRole("combobox", { name: "Start a follow-up" })).toHaveCount(0);
  await tab.close();
  expect(await children()).toHaveLength(0);
});

test("reassignment preserves the brief and sends reviewed directions and files", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Delivery team");
  const agent = (await app.call("agents.create", { name: "Ravi" }, ws)) as Agent;
  const writer = (await app.call("agents.create", { name: "Asha" }, ws)) as Agent;
  const file = (await app.call("files.write", { path: "Friday.txt", text: "Two deliveries." }, ws)) as {
    id: string;
    version: number;
    sha256: string;
  };
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  db.exec("PRAGMA busy_timeout = 5000");
  db.prepare("INSERT INTO holds(workspace_id, why, since) VALUES(?, ?, ?)").run(ws, "put_back", Date.now());
  const t = (await app.call(
    "tasks.create",
    { title: "Check the order dates", brief: "Use the confirmed delivery schedule.", agent_id: writer.id },
    ws,
  )) as Task;
  const get = async () => (await app.call("tasks.get", { id: t.id }, ws)) as Task;
  try {
    await app.open(page, "/work?panel=task:" + t.id, ws);
    await page.getByRole("combobox", { name: "Who", exact: true }).click();
    await page.getByRole("option", { name: agent.name }).click();
    const dialog = page.getByRole("dialog", { name: "Change who does this task" });
    await dialog.getByLabel(/Directions/).fill("password=fictional_example");
    await expect(dialog.getByRole("button", { name: "Preview" })).toBeDisabled();
    await dialog.getByLabel(/Directions/).fill("Check every date.");
    await dialog.getByRole("button", { name: "Preview" }).click();
    await dialog.getByRole("button", { name: "Edit", exact: true }).click();
    const instructions = "Check Friday’s orders first.";
    await dialog.getByLabel(/Directions/).fill(instructions);
    await dialog.getByRole("button", { name: "Attach files", exact: true }).click();
    await dialog.getByRole("button", { name: /Friday\.txt/ }).click();
    await dialog.getByRole("button", { name: "Attach this version" }).click();
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog).toContainText(t.brief);
    await expect(dialog).toContainText(instructions);
    await expect(dialog.getByRole("list", { name: "Attached files" })).toContainText("Friday.txt");
    await page.screenshot({ path: info.outputPath("reassign.png"), animations: "disabled" });
    await dialog.getByRole("button", { name: "Stop and reassign" }).click();
    await expect.poll(async () => (await get()).agent_id).toBe(agent.id);
    const after = await get();
    expect(after.brief).toBe(t.brief);
    expect(after.run_id).not.toBe(t.run_id);
    expect(after.attempts).toBe(2);
    const text = JSON.stringify(db.prepare("SELECT text FROM run_inputs WHERE run_id=?").all(after.run_id!));
    expect(text).toContain(instructions);
    expect(text).not.toContain("Check every date.");
    const attached = db
      .prepare("SELECT text FROM run_inputs WHERE run_id=? AND kind='task_handoff_files'")
      .get(after.run_id!);
    expect(JSON.parse(String(attached?.text))).toEqual([
      { id: file.id, version: file.version, sha256: file.sha256 },
    ]);
  } finally {
    db.close();
  }
});
