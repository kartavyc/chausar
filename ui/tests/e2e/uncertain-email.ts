import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { InboxMessage } from "../../src/contracts";
import type { Stage } from "./fixtures";

// Keep the real route, recipient, and original account. Only the lost response
// is staged in this throwaway home. No send operation is needed.
export async function lostEmail(app: Stage, ws: string, channel: string, account: string) {
  const m = (await app.call(
    "inbox.draft",
    {
      channel,
      to: "candidate@example.test",
      subject: "Interview time",
      text: "Let’s meet at the agreed time.",
      key: "fixture",
    },
    ws,
  )) as InboxMessage;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    const now = Date.now(),
      rfc = "<" + m.id + "@example.invalid>",
      receipt = "receipt_" + m.id;
    db.prepare(
      `INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at) VALUES(?,?,?,?,?,?,'uncertain',1,?,?)`,
    ).run(
      receipt,
      ws,
      channel + ".send",
      channel + ".send:inbox:" + account + ":" + m.id,
      "Interview time",
      JSON.stringify({ message_id: rfc, to: "candidate@example.test", subject: m.subject, text: m.text }),
      now,
      now,
    );
    db.prepare("UPDATE inbox_outbox SET state='uncertain', receipt_id=? WHERE id=?").run(receipt, m.id);
    db.prepare("UPDATE inbox_messages SET meta=json_set(meta,'$.message_id',?) WHERE id=?").run(rfc, m.id);
  } finally {
    db.close();
  }
  return m;
}
