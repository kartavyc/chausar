import { createHmac } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type {
  Agent,
  Approval,
  Conversation,
  Facts,
  Message,
  Routine,
  RoutineLog,
  Run,
  WebRoutine,
  WorkflowRunView,
} from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

// Never retain the locally generated one-time setup response.
test.use({ trace: "off" });

async function language(page: Page, hi: boolean) {
  if (!hi) return;
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
}

async function checkAnswer(app: Stage, page: Page, ws: string, chat: string, text: string) {
  const messages = (await app.call("messages.list", { conversation_id: chat }, ws)) as Message[];
  const answer = messages.find((m) => m.parts.some((p) => p.type === "text" && p.text === text));
  expect(answer?.sender.kind).toBe("agent");
  await expect(page).toHaveURL(app.url + "/chat/" + chat + "?message=" + answer!.id);
  await expect(page.locator("article#" + answer!.id)).toContainText(text);
}

for (const hi of [false, true]) {
  const open = hi ? "जवाब खोलें" : "Open reply";
  const which = hi ? "Hindi" : "English";

  test(`history follows the approved destination for each occurrence in ${which}`, async ({ app, page }) => {
    await language(page, hi);
    const ws = await app.workspace("Proofs");
    const call = <T>(op: string, input: object) => app.call(op, input, ws) as Promise<T>;
    const agent = await call<Agent>("agents.create", { name: "Kavi" });
    const meera = await call<Conversation>("conversations.create", {
      title: "Meera orders",
      agent_ids: [agent.id],
    });
    const prompt = "Check the prints.";
    const { id } = await call<Routine>("routines.save", {
      title: "Review prints",
      schedule: { every: "1d" },
      do: { prompt, conversation_id: meera.id, agent_id: agent.id },
    });
    const history = () => call<RoutineLog[]>("routines.history", { id });
    const first = "The woodcut is ready.";
    app.ai.turns.push({ when: prompt, steps: [() => ({ text: first })] });
    await call("routines.run_now", { id });
    await expect.poll(history).toMatchObject([{ outcome: "done", chat_id: meera.id, note: first }]);

    await call("permissions.save", {
      policy: { title: "Review questions", rule: "ask", scope: { tools: ["agents.ask"] } },
    });
    const second = "The linocut still needs ink.";
    app.ai.turns.push({ when: prompt, steps: [() => ({ text: second })] });
    const run = await call<WorkflowRunView>("routines.run_now", { id });
    const pending = () => call<Approval[]>("approvals.list", { state: "pending" });
    await expect.poll(pending).toMatchObject([{ tool: "agents.ask", input: { conversation_id: meera.id } }]);
    const request = (await pending())[0]!;
    const input = { ...(request.input as Record<string, unknown>) };
    delete input.conversation_id;
    const preview = await call<Facts>("approvals.preview", { id: request.id, input });
    await call("approvals.answer", { id: request.id, input, seen: preview.bound, approve: true });
    await expect.poll(history).toMatchObject([
      { outcome: "done", run_id: run.id, note: second },
      { outcome: "done", chat_id: meera.id },
    ]);
    const latest = (await history())[0]!;
    expect(latest.chat_id).toBeUndefined();
    expect(latest.thread_id).toBeTruthy();
    await app.kill();
    await app.restart();
    const path = "/routines?open=" + id;
    await app.open(page, path, ws);
    const rows = page.getByRole("list", { name: hi ? "इतिहास" : "History", exact: true });
    const separate = rows.getByRole("listitem").filter({ hasText: second });
    await expect(separate).toContainText(
      hi ? "इस नियमित काम की अलग बातचीत" : "Separate routine conversation",
    );
    await expect(separate).not.toContainText("Meera orders");
    await separate.getByRole("button", { name: open, exact: true }).click();
    await checkAnswer(app, page, ws, latest.thread_id!, second);
    await page.goto(app.url + path);
    const original = rows.getByRole("listitem").filter({ hasText: first });
    await expect(original).toContainText(hi ? "चैट · Meera orders" : "Chat · Meera orders");
    await original.getByRole("button", { name: open, exact: true }).click();
    await checkAnswer(app, page, ws, meera.id, first);
  });

  test(`a signed web request opens its own agent response in ${which}`, async ({ app, page }) => {
    await language(page, hi);
    const ws = await app.workspace("Woven samples");
    const call = <T>(op: string, input: object) => app.call(op, input, ws) as Promise<T>;
    const agent = await call<Agent>("agents.create", { name: "Kavi" });
    const prompt = "Read the sample request.";
    const answer = "Two swatches requested.";
    app.ai.turns.push({ when: prompt, steps: [() => ({ text: answer })] });
    const draft = await call<WebRoutine>("routines.webhook_draft", {
      title: "Swatches",
      agent_id: agent.id,
      prompt,
      check: "signature",
    });
    const { id, hash, version } = draft;
    const hook = await call<{ secret: string }>("workflows.hook_secret", {
      workflow_id: id,
      node_id: "incoming_event",
      revision: draft.draft.revision,
    });
    await call("workflows.publish", { id, hash, version });
    const body = JSON.stringify({ count: 2, conversation_id: "cnv_outside", run_id: "run_outside" });
    const time = Math.floor(Date.now() / 1000);
    const tag = createHmac("sha256", hook.secret)
      .update(time + "." + body)
      .digest("hex");
    const post = (value: string) =>
      fetch(app.url + draft.path, {
        method: "POST",
        headers: { "content-type": "application/json", "x-chausar-signature": `t=${time},v1=${tag}` },
        body: value,
      });
    expect((await post(body + " ")).status).toBe(401);
    const response = await post(body);
    expect(response.status).toBe(202);
    const { run_id } = (await response.json()) as { run_id: string };
    const view = () => call<WorkflowRunView>("workflows.run_get", { id: run_id });
    await expect.poll(view).toMatchObject({ state: "done", via: "webhook", started_on: "this_server" });
    await app.kill();
    await app.restart();
    const record = await view();
    expect(record.routine_log).toBeFalsy();
    expect(record.routine_id).toBeFalsy();
    const step = record.steps.find((s) => s.node_id === "respond")!;
    const ask = await call<Run>("runs.get", { id: (step.output as { run_id: string }).run_id });
    expect(ask.actor).toMatchObject({ kind: "workflow", workflow_id: id, run_id, step: "respond" });
    const chat = await call<Conversation>("conversations.get", { id: ask.conversation_id });
    await app.open(page, "/workflows/runs/" + run_id, ws);
    const main = page.getByRole("main");
    await expect(main).toContainText(
      hi ? "वेब से आए अनुरोध की पुष्टि के बाद काम शुरू हुआ" : "A verified web request started this run",
    );
    await expect(main).toContainText((hi ? "चैट · " : "Chat · ") + chat.title);
    const steps = main.locator("button[data-row]");
    if (!hi) {
      await main.getByRole("button", { name: "Show as a list" }).click();
      await expect(steps).toHaveCount(2);
      await steps.last().click();
      await expect(main).toContainText(answer);
    }
    await main.getByRole("button", { name: open, exact: true }).press("Enter");
    await checkAnswer(app, page, ws, chat.id, answer);

    // Revoke the audience without a visible event while the old result is on screen.
    await page.goto(app.url + "/workflows/runs/" + run_id);
    const reopen = main.getByRole("button", { name: open, exact: true });
    await expect(reopen).toBeVisible();
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    try {
      db.exec("PRAGMA busy_timeout=4000");
      db.prepare("UPDATE conversations SET origin='model-client:retired' WHERE id=?").run(chat.id);
    } finally {
      db.close();
    }
    if (!hi) {
      // Open the completed step first, without relying on a failed reply click to evict it.
      await expect(steps).toHaveCount(2);
      await page.evaluate((privateText) => {
        new MutationObserver(() => {
          if (document.body.textContent?.includes(privateText)) document.body.dataset.exposed = "yes";
        }).observe(document.body, { subtree: true, childList: true, characterData: true });
      }, answer);
      await steps.last().click();
      await expect(reopen).toHaveCount(0);
      await expect(page.locator("body")).not.toHaveAttribute("data-exposed", "yes");
    } else {
      await reopen.click();
      await expect(page.getByText("उस संदेश तक नहीं पहुँच सके।", { exact: true })).toBeVisible();
    }
    await expect(page).toHaveURL(app.url + "/workflows/runs/" + run_id);
    await expect(reopen).toHaveCount(0);
    await expect(main).not.toContainText(chat.title);
    await expect(main).not.toContainText(answer);
    await expect(view()).rejects.toThrow();
  });
}
