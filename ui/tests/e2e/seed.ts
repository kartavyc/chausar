/**
 * Puts invented people and work into a throwaway engine so screens have something real to show.
 * Whatever an operation can create is created by that operation. Requests and receipts can only come
 * from agents at work, so those rows are written straight into the throwaway database, in exactly
 * the shape the kernel writes them; answering them runs the kernel's real code.
 */
import { createHash, randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";

type Call = (op: string, input?: unknown, workspace?: string) => Promise<unknown>;
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

export function caller(url: string, token: string): Call {
  return async (op, input = {}, workspace) => {
    const r = await fetch(`${url}/api/op/${op}`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${token}`,
        "content-type": "application/json",
        ...(workspace ? { "x-chausar-workspace": workspace } : {}),
      },
      body: JSON.stringify(input),
    });
    const body = (await r.json()) as { ok?: unknown; error?: { message: string } };
    if (body.error) throw new Error(`${op}: ${body.error.message}`);
    return body.ok;
  };
}

export async function seedKernel(home: string, call: Call) {
  const ws = (await call("workspaces.create", { name: "Kaveri Dental Studio", kind: "business" })) as {
    id: string;
  };
  const permission = (title: string, policy: object) =>
    call("permissions.save", { policy: { title, ...policy } }, ws.id) as Promise<{ id: string }>;
  const reminders = await permission("Send appointment reminders on WhatsApp", {
    rule: "allow",
    scope: { tools: ["whatsapp.send"], recipients: [], agent_ids: ["agt_asha"] },
    limits: { count_per_day: 60, hours: [9, 20] },
  });
  await permission("Buy stock photos up to a limit", {
    rule: "allow",
    scope: { tools: ["content.generate"], effects: ["spend"] },
    limits: {
      max_each: { minor: 25_000, currency: "INR" },
      max_per_day: { minor: 100_000, currency: "INR" },
    },
  });
  await permission("Never delete customer records", {
    rule: "deny",
    scope: { tools: ["objects.archive", "objects.merge"], effects: ["delete"] },
  });

  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  const now = Date.now();
  const id = (p: string) => `${p}_${randomUUID().replaceAll("-", "").slice(0, 20)}`;
  const agent = JSON.stringify({ kind: "agent", agent_id: "agt_asha", run_id: "run_seed" });
  const approval = (a: {
    tool: string;
    title: string;
    summary: string;
    effect: string;
    input: object;
    facts: object;
    ago: number;
  }) => {
    const key = id("apr");
    db.prepare(
      "INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,digest,state,expires_at,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,'pending',?,?,?)",
    ).run(
      key,
      ws.id,
      a.tool,
      a.title,
      a.summary,
      a.effect,
      JSON.stringify(a.input),
      JSON.stringify({ summary: a.summary, ...a.facts }),
      "No standing permission covers this yet.",
      agent,
      createHash("sha256").update(key).digest("hex"),
      now + 7 * DAY,
      now - a.ago,
      now - a.ago,
    );
    return key;
  };
  const approvals = [
    approval({
      tool: "workspaces.create",
      title: "Create a workspace",
      summary: "Create a separate workspace called Kaveri Academy",
      effect: "write",
      input: { name: "Kaveri Academy", kind: "business" },
      facts: {},
      ago: 3 * HOUR,
    }),
    approval({
      tool: "whatsapp.send",
      title: "Send a WhatsApp message",
      summary: "Send a WhatsApp message to Ritu Malhotra about her crown fitting",
      effect: "send",
      input: {
        to: "+91 98000 00142",
        text: "Hello Ritu, your crown is ready. Dr. Iyer has Thursday 18 December free at 11:00 or 4:30. Which one suits you?",
      },
      facts: { recipient: "+91 98000 00142", connector: "whatsapp" },
      ago: 24 * MIN,
    }),
    approval({
      tool: "content.generate",
      title: "Make an image",
      summary: "Spend ₹1,180.00 on 12 clinic photos for the new website",
      effect: "spend",
      input: { kind: "image", count: 12, prompt: "Bright dental clinic reception, natural light" },
      facts: { amount: { minor: 118_000, currency: "INR" } },
      ago: 6 * MIN,
    }),
  ];
  const receipt = (
    tool: string,
    summary: string,
    state: string,
    ago: number,
    extra: { response?: object; error?: string; request: object },
  ) =>
    db
      .prepare(
        "INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,response,error,attempts,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,1,?,?)",
      )
      .run(
        id("rcp"),
        ws.id,
        tool,
        randomUUID(),
        summary,
        JSON.stringify(extra.request),
        state,
        extra.response ? JSON.stringify(extra.response) : null,
        extra.error ?? null,
        now - ago - 4000,
        now - ago,
      );
  receipt("whatsapp.send", "Reminder to Arjun Nair, cleaning at 10:30 tomorrow", "confirmed", 50 * MIN, {
    request: { to: "+91 98000 00117", text: "Hello Arjun, a reminder of your cleaning tomorrow at 10:30." },
    response: { message_id: "wamid.seed-117", status: "delivered" },
  });
  receipt("gmail.send", "Invoice INV-0142 to Meridian Textiles", "uncertain", 2 * HOUR, {
    request: { to: "accounts@meridian.example", subject: "Invoice INV-0142" },
    error: "The connection closed before Gmail answered.",
  });
  receipt("gmail.send", "Quotation to Om Logistics LLP for 40 check-ups", "confirmed", 5 * HOUR, {
    request: { to: "hr@omlogistics.example", subject: "Dental check-ups for 40 people" },
    response: { id: "seed-18c2" },
  });
  receipt("whatsapp.send", "Reminder to Sana Sheikh, root canal at 5:00", "failed", 26 * HOUR, {
    request: { to: "+91 98000 00163" },
    error: "This number is not on WhatsApp.",
  });
  const decision = (
    tool: string,
    effect: string,
    rule: string,
    because: string,
    summary: string,
    ago: number,
    policy?: string,
  ) =>
    db
      .prepare(
        "INSERT INTO decisions(workspace_id,actor,tool,effect,rule,policy_id,because,summary,at) VALUES(?,?,?,?,?,?,?,?,?)",
      )
      .run(ws.id, "agent:agt_asha", tool, effect, rule, policy ?? null, because, summary, now - ago);
  const covered = 'Covered by "Send appointment reminders on WhatsApp".';
  decision(
    "whatsapp.send",
    "send",
    "allow",
    covered,
    "Reminder to Arjun Nair, cleaning at 10:30 tomorrow",
    50 * MIN,
    reminders.id,
  );
  decision(
    "whatsapp.send",
    "send",
    "allow",
    covered,
    "Reminder to Leela Thomas, check-up at 12:00",
    70 * MIN,
    reminders.id,
  );
  decision(
    "objects.archive",
    "delete",
    "deny",
    '"Never delete customer records" does not allow it.',
    "Archive the record for Farhan Qureshi",
    4 * HOUR,
  );
  decision(
    "content.generate",
    "spend",
    "ask",
    "No standing permission covers this yet.",
    "Spend ₹1,180.00 on 12 clinic photos for the new website",
    6 * MIN,
  );
  db.close();
  return { workspace: ws.id, approvals };
}
