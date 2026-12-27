import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Stage } from "./fixtures";

export function mailbox(app: Stage, ws: string, id: string) {
  // No OAuth secrets exist. The fake mailbox cannot send and points to loopback.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    const now = Date.now();
    db.prepare(
      "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,created_at,updated_at,account,last_ok_at) VALUES (?,?,'gmail','Work','oauth','ready','[]',?,?,?,?,?)",
    ).run(
      id,
      ws,
      JSON.stringify({ base_url: app.url }),
      now,
      now,
      JSON.stringify({ name: "Office", id: "office", email: "office@example.invalid" }),
      now,
    );
  } finally {
    db.close();
  }
}
