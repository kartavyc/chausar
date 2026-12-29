import { createHash, randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type {
  Agent,
  Conversation,
  Message,
  Routine,
  RoutineLog,
  RoutineRow,
  WorkflowRunView,
} from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

test("follow a schedule through a child question and back to the original occurrence on a phone", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Glaze samples");
  const workflow = (await app.call(
    "workflows.save",
    {
      title: "Glaze review",
      definition: {
        nodes: [
          { id: "start", kind: "trigger", config: { on: "manual" } },
          {
            id: "sample",
            kind: "human",
            config: { question: "Keep the blue glaze?", choices: [{ id: "keep", label: "Keep blue" }] },
          },
          { id: "end", kind: "end", config: { result: "Blue" } },
        ],
        edges: [
          { from: "start", to: "sample" },
          { from: "sample", port: "keep", to: "end" },
        ],
      },
    },
    ws,
  )) as { id: string };
  await app.call("workflows.publish", { id: workflow.id }, ws);
  const at = new Date(Date.now() + 3500).toISOString();
  const r = (await app.call(
    "routines.save",
    {
      title: "Sample review",
      schedule: { at, timezone: "Europe/Paris" },
      do: { workflow_id: workflow.id },
    },
    ws,
  )) as Routine;
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/routines?open=" + r.id, ws);
  const history = page.getByRole("list", { name: "History", exact: true });
  const answer = page.getByRole("button", { name: "Keep blue", exact: true });
  await expect(answer).toBeVisible({ timeout: 15000 });
  await expect(history).toContainText("Europe/Paris");
  await expect(page.getByRole("button", { name: "Do it now" })).toBeDisabled();
  await answer.click();
  await expect(history).toContainText("Done");
  await history.getByRole("link").click();
  await expect(page.getByRole("main")).toContainText("Europe/Paris");
  await page
    .getByRole("list", { name: "Runs it started" })
    .getByRole("link", { name: "Glaze review" })
    .click();
  await expect(page.getByRole("main")).toContainText("Europe/Paris");
  await page.getByRole("link", { name: "Open the original run" }).click();
  await page.getByRole("link", { name: "Routine history" }).click();
  await expect(history.getByRole("listitem")).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  const [log] = (await app.call("routines.history", { id: r.id }, ws)) as RoutineLog[];
  expect(log).toMatchObject({
    source: "schedule",
    outcome: "done",
    due_at: Date.parse(at),
    provenance: { schedule: { at, timezone: "Europe/Paris" } },
  });
});

test("a request that fails keeps its owner, diagnosis and identity when continued", async ({ app, page }) => {
  const ws = await app.workspace("Paper samples");
  const r = (await app.call(
    "routines.save",
    {
      title: "Find a missing proof",
      schedule: { every: "1d" },
      paused: true,
      do: { op: "workflows.get", input: { id: "missing-proof" } },
    },
    ws,
  )) as Routine;
  await app.open(page, "/routines?open=" + r.id, ws);
  await page.getByRole("button", { name: "Do it now" }).click();
  const history = page.getByRole("list", { name: "History", exact: true });
  await expect(history).toContainText("Requested by the owner");
  await page.getByRole("button", { name: "Start a separate run" }).click();
  const confirm = page.getByRole("dialog", { name: "Start from the beginning?" });
  await expect(confirm).toContainText("can repeat work");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(history.getByRole("listitem")).toHaveCount(1);
  await page.getByRole("link", { name: "Review the failed run" }).click();
  const [entry] = (await app.call("routines.history", { id: r.id }, ws)) as RoutineLog[];
  expect(entry?.outcome).toBe("failed");
  await expect(page).toHaveURL(new RegExp("/runs/" + entry?.run_id));
  await expect(page.getByRole("main")).toContainText("Requested by the owner");
  await page.getByRole("button", { name: "Go on from there" }).click();
  await expect(page.getByText("Going on from where it stopped.").first()).toBeVisible();
  await expect
    .poll(async () => {
      const view = (await app.call("workflows.run_get", { id: entry?.run_id }, ws)) as WorkflowRunView;
      return view.routine_log?.outcome;
    })
    .toBe("failed");
  expect(await app.call("routines.history", { id: r.id }, ws)).toHaveLength(1);
});

const firstReply = "The first proof is ready for review.";

async function replyHistory(app: Stage) {
  const ws = await app.workspace("Print workshop");
  const agent = (await app.call("agents.create", { name: "Proof reader" }, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Proofs", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const prompt = "Review the woodcut proofs.";
  const saved = (await app.call(
    "routines.save",
    {
      title: "Review proofs",
      schedule: { every: "1d" },
      do: { prompt, agent_id: agent.id, conversation_id: chat.id },
    },
    ws,
  )) as Routine;
  const finalReply = "The proof run is complete.";
  app.ai.turns.push({ when: prompt, steps: [() => ({ text: finalReply })] });
  await app.call("routines.run_now", { id: saved.id }, ws);
  const history = async () => (await app.call("routines.history", { id: saved.id }, ws)) as RoutineLog[];
  await expect.poll(history).toMatchObject([{ outcome: "done", note: finalReply, agent_step: true }]);
  const messages = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
  const rendered = messages.find((message) =>
    message.parts.some((part) => part.type === "text" && part.text === finalReply),
  );
  expect(rendered?.run_id).toBeTruthy();

  // Fix a multi-message result and enough later chat to force paging. The
  // workflow's retained summary still points at the later reply's words.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  let first: string;
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    db.prepare("DELETE FROM message_parts WHERE message_id=?").run(rendered!.id);
    db.prepare("UPDATE messages SET text='' WHERE id=?").run(rendered!.id);
    part.run(rendered!.id, JSON.stringify({ type: "thinking", text: "Checking the print samples." }));
    const insert = db.prepare(
      `INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,run_id,text,created_at,updated_at)
       VALUES(?,?,?,?,?,'complete',?,?,?,?)`,
    );
    function add(text: string, run: string | null, sender: "agent" | "owner" = "agent") {
      const id = `msg_${randomUUID().replaceAll("-", "")}`;
      insert.run(
        id,
        ws,
        chat.id,
        sender,
        sender === "agent" ? agent.id : null,
        run,
        text,
        Date.now(),
        Date.now(),
      );
      part.run(id, JSON.stringify({ type: "text", text }));
      return id;
    }
    add("An unrelated agent message", null);
    add("A note from the owner", rendered!.run_id!, "owner");
    first = add(firstReply, rendered!.run_id!);
    add(finalReply, rendered!.run_id!);
    for (let i = 0; i < 105; i++) add(`Later workshop note ${i + 1}`, null, "owner");
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return {
    ws,
    saved,
    first,
    chat: chat.id,
    agent: agent.id,
    routine: `/routines?open=${saved.id}`,
    source: `/chat/${chat.id}?message=${first}`,
  };
}

for (const language of ["en", "hi"] as const) {
  test(`routine history opens the first reply in the original chat in ${language}`, async ({ app, page }) => {
    const reply = await replyHistory(app);
    // An edit switches future work to another action. The old occurrence still
    // belongs to the original agent run and chat.
    const { revision } = (await app.call("routines.get", { id: reply.saved.id }, reply.ws)) as RoutineRow;
    await app.call(
      "routines.save",
      {
        id: reply.saved.id,
        expected: revision,
        title: "Review proofs",
        schedule: { every: "1d" },
        do: { op: "workflows.list", input: {} },
        paused: true,
      },
      reply.ws,
    );
    if (language === "hi") {
      await page.setViewportSize({ width: 390, height: 844 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    await app.open(page, reply.routine, reply.ws);
    // The fixture asked through the authenticated local script endpoint before the edit.
    const history = page.getByRole("list", { name: language === "hi" ? "इतिहास" : "History", exact: true });
    await expect(history).toContainText(
      language === "hi" ? "स्थानीय स्क्रिप्ट ने अनुरोध किया" : "Requested by a local script",
    );
    await expect(history).toContainText(
      language === "hi" ? "इसी Chausar सर्वर पर शुरू हुआ" : "Started on this Chausar server",
    );
    await expect(history).toContainText(language === "hi" ? "चैट · Proofs" : "Chat · Proofs");
    const open = page.getByRole("button", {
      name: language === "hi" ? "जवाब खोलें" : "Open reply",
      exact: true,
    });
    await open.focus();
    await open.press("Enter");
    await expect(page).toHaveURL(app.url + reply.source);
    const article = page.locator(`article#${reply.first}`);
    await expect(article).toContainText(firstReply);
    await expect(article).toBeInViewport();
    await page.reload();
    await expect(page).toHaveURL(app.url + reply.source);
    await expect(article).toBeInViewport();
  });
}

test("an earlier routine reply cannot be reopened after the original chat becomes private", async ({
  app,
  page,
}) => {
  const reply = await replyHistory(app);
  const member = await pairMember(app, reply.ws);
  await page.addInitScript(([host, ws]) => sessionStorage.setItem("chausar.window-workspace." + host, ws), [
    new URL(app.url).host,
    reply.ws,
  ] as const);
  await page.goto(`${app.url}/#token=${member.token}`);
  await expect(page.getByRole("main").first()).toBeVisible();
  await page.goto(app.url + reply.routine);
  await page.getByRole("button", { name: "Open reply", exact: true }).click();
  await expect(page).toHaveURL(app.url + reply.source);
  const article = page.locator(`article#${reply.first}`);
  await expect(article).toBeInViewport();
  await page.goBack();
  const open = page.getByRole("button", { name: "Open reply", exact: true });
  await expect(open).toBeVisible();

  // Change only the chat audience while the shared routine is still on screen.
  const binding = createHash("sha256").update(`${reply.ws}\0owner\0${reply.agent}`).digest("hex");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    db.prepare("UPDATE conversations SET origin=? WHERE id=?").run(`model-client:${binding}`, reply.chat);
  } finally {
    db.close();
  }
  const refused = page.getByText("Could not reach that message.", { exact: true });
  await open.click();
  await expect(refused).toBeVisible();
  await expect(open).toHaveCount(0);
  const history = page.getByRole("list", { name: "History", exact: true });
  await expect(history).not.toContainText("Chat · Proofs");
  await expect(history).not.toContainText("The proof run is complete.");
  await expect(page).toHaveURL(
    (url) => url.pathname === "/routines" && url.searchParams.get("panel") === "routine:" + reply.saved.id,
  );
  // A fresh read hides the routine itself because it targets a private chat.
  await page.reload();
  await expect(
    page.getByRole("alert").getByText("That is not in this workspace.", { exact: true }),
  ).toBeVisible();
  await expect(open).toHaveCount(0);
  await expect(article).toHaveCount(0);
  await expect(member.call("routines.get", { id: reply.saved.id }, reply.ws)).rejects.toThrow();
  await expect(page).toHaveURL(
    (url) => url.pathname === "/routines" && url.searchParams.get("panel") === "routine:" + reply.saved.id,
  );
  await page.goto(app.url + reply.source);
  await expect(page.getByText("That is not in this workspace.", { exact: true })).toBeVisible();
  await expect(article).toHaveCount(0);
  await expect(app.call("messages.get", { id: reply.first }, reply.ws)).resolves.toMatchObject({
    id: reply.first,
  });
  await expect(member.call("messages.get", { id: reply.first }, reply.ws)).rejects.toThrow();
});
