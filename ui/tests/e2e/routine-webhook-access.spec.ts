import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Agent, Approval, Conversation, Facts, WebRoutine } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

const routineTitle = "Read parcel events";
const requestTitle = "Start a routine with an event";
const senderName = "Blue jay";
const receiverName = "Wagtail";

// The owner and engine issue short-lived references in the course of the test.
test.use({ trace: "off" });

async function waitingRequest(app: Stage, ws: string, agent: string, routine: string, grant: string) {
  const chat = (await app.call(
    "conversations.create",
    { title: "Parcel review", agent_ids: [agent] },
    ws,
  )) as Conversation;
  expect(chat.kind).toBe("direct");
  const run = `run_parcel_${chat.id}`;
  const id = `apr_parcel_${chat.id}`;
  const message = `msg_parcel_${chat.id}`;
  const now = Date.now();
  const input = {
    routine_id: routine,
    capability: grant,
    delivery_id: "parcel:1",
    body: { type: "parcel.arrived", data: { name: "Sample parcel" } },
  };
  // Start from a synthetic request already waiting in an owner-started direct chat.
  // The engine computes the same binding it uses to check the owner's answer.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      `INSERT INTO runs (id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,budget,choice,autonomy,actor,hands,created_at,updated_at)
       VALUES (?,?,?,?,?,0,'chat','Parcel review','waiting','{}','{}','prepare','{"kind":"owner"}',?,?,?)`,
    ).run(run, ws, chat.id, agent, run, JSON.stringify([agent]), now, now);
    db.prepare(
      `INSERT INTO approvals (id,workspace_id,tool,title,summary,effect,input,facts,because,actor,agents,digest,state,expires_at,created_at,updated_at)
       VALUES (?,?,'routines.webhook_deliver',?,?,'write',?,'{}','',?,?,?,'pending',?,?,?)`,
    ).run(
      id,
      ws,
      requestTitle,
      requestTitle,
      JSON.stringify(input),
      JSON.stringify({ kind: "agent", agent_id: agent, run_id: run }),
      JSON.stringify([agent]),
      id,
      now + 60_000,
      now,
      now,
    );
    const facts = (await app.call("approvals.preview", { id, input }, ws)) as Facts;
    expect(facts.bound).toBeTruthy();
    expect(facts.shown).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ label: "Routine", text: routineTitle }),
        expect.objectContaining({ label: "Agent", text: receiverName }),
        expect.objectContaining({ label: "Event", text: expect.stringContaining("Sample parcel") }),
      ]),
    );
    db.prepare("UPDATE approvals SET facts=? WHERE id=?").run(JSON.stringify(facts), id);
    db.prepare(
      `INSERT INTO messages (id,workspace_id,conversation_id,sender,agent_id,state,run_id,text,created_at,updated_at)
       VALUES (?,?,?,'agent',?,'complete',?,'',?,?)`,
    ).run(message, ws, chat.id, agent, run, now, now);
    db.prepare("INSERT INTO message_parts (message_id,idx,body) VALUES (?,0,?)").run(
      message,
      JSON.stringify({ type: "card", kind: "approval", id }),
    );
    return { chat: chat.id, id, bound: facts.bound };
  } finally {
    db.close();
  }
}

const variants = [
  {
    name: "English desktop",
    section: "Agent access to this routine",
    choose: "Who may start it?",
    review: "Review access",
    reviewTerms:
      "For 15 minutes, Blue jay can submit matching events to Read parcel events from a direct chat you start. Wagtail handles the event and may use your AI plan.",
    private:
      "This stays inside Chausar. The signing secret stays private and the usual approval rules apply.",
    allow: "Allow access",
    active: "Blue jay can start this routine until",
    revoke: "Revoke access",
    request: requestTitle,
    yes: "Yes, do it",
    denied: "This agent does not have current access to start this routine.",
  },
  {
    name: "Hindi at 390 pixels",
    section: "इस नियमित काम के लिए एजेंट की पहुँच",
    choose: "इसे कौन शुरू कर सकता है?",
    review: "पहुँच की समीक्षा करें",
    reviewTerms:
      "आपकी शुरू की गई सीधी चैट से Blue jay अगले 15 मिनट तक Read parcel events को मेल खाने वाली घटनाएँ भेज सकता है। Wagtail घटना पर काम करेगा और आपके AI प्लान का इस्तेमाल कर सकता है।",
    private:
      "यह काम Chausar के अंदर ही होता है। हस्ताक्षर की गुप्त कुंजी निजी रहती है और मंज़ूरी के सामान्य नियम लागू रहते हैं।",
    allow: "पहुँच दें",
    active: "Blue jay इस समय तक यह नियमित काम शुरू कर सकता है",
    revoke: "पहुँच वापस लें",
    request: "घटना से नियमित काम शुरू करें",
    yes: "हाँ, करें",
    denied: "इस एजेंट के पास अभी यह नियमित काम शुरू करने की पहुँच नहीं है।",
    viewport: { width: 390, height: 844 },
  },
];

for (const words of variants) {
  test(`revoking routine access blocks a reviewed direct-chat request in ${words.name}`, async ({
    fresh: app,
    context,
    page,
  }) => {
    if (words.viewport) {
      await page.setViewportSize(words.viewport);
      await context.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Parcel desk");
    const createAgent = (name: string) =>
      app.call("agents.create", { name, autonomy: "prepare" }, ws) as Promise<Agent>;
    const sender = await createAgent(senderName);
    const receiver = await createAgent(receiverName);
    const routine = (await app.call(
      "routines.webhook_draft",
      {
        title: routineTitle,
        agent_id: receiver.id,
        prompt: "Summarise the parcel event.",
        check: "signature",
        only: [{ path: "type", equals: "parcel.arrived" }],
      },
      ws,
    )) as WebRoutine;
    const { id, hash, version } = routine;
    await app.call("workflows.hook_secret", { workflow_id: id, node_id: "incoming_event" }, ws);
    await app.call("workflows.publish", { id, hash, version }, ws);
    const access = () =>
      app.call("routines.webhook_access", { id }, ws) as Promise<{
        grant: { id: string; active: boolean; agent_id: string; expires_at: number } | null;
      }>;

    await app.open(page, `/routines?show=apps&event=${id}`, ws);
    const section = page.getByRole("region", { name: words.section });
    const button = (name: string) => section.getByRole("button", { name, exact: true });
    await expect(button(words.review)).toBeDisabled();
    await section.getByRole("combobox", { name: words.choose }).click();
    await page.getByRole("option", { name: senderName, exact: true }).click();
    await button(words.review).click();
    await expect(section).toContainText(words.reviewTerms);
    await expect(section).toContainText(words.private);
    if (words.viewport) {
      expect(await section.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    }
    expect(await access()).toMatchObject({ grant: null });

    await button(words.allow).click();
    await expect(section).toContainText(words.active);
    const { grant } = await access();
    expect(grant).toMatchObject({ active: true, agent_id: sender.id });
    if (!grant) throw new Error("The engine did not return the grant");
    await expect(section.locator("time")).toHaveAttribute(
      "datetime",
      new Date(grant.expires_at).toISOString(),
    );

    const request = await waitingRequest(app, ws, sender.id, id, grant.id);
    const chatPage = await context.newPage();
    if (words.viewport) await chatPage.setViewportSize(words.viewport);
    await app.open(chatPage, `/chat/${request.chat}`, ws);
    const card = chatPage.getByRole("article", { name: words.request, exact: true });
    const answer = card.getByRole("button", { name: words.yes, exact: true });
    await expect(card).toContainText("Sample parcel");
    await expect(answer).toBeEnabled();

    await button(words.revoke).click();
    await expect(button(words.revoke)).toHaveCount(0);
    await expect(button(words.review)).toBeVisible();
    expect(await access()).toMatchObject({ grant: null });

    await answer.click();
    await expect(card.getByRole("alert")).toContainText(words.denied);
    const saved = (await app.call("approvals.get", { id: request.id }, ws)) as Approval;
    expect(saved.state).toBe("pending");
    expect(saved.facts.bound).toBe(request.bound);
    expect(await app.call("workflows.runs", { workflow_id: id }, ws)).toMatchObject({ runs: [] });
  });
}
