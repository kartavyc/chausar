/**
 * Inbox, Calendar and Connections with something in them, for the pictures: a Telegram stand-in
 * served here (nothing leaves this computer), three invented people who write to it, a reply, a
 * draft, a waiting follow-up and a few events on the local calendar.
 */
import { type Server, createServer } from "node:http";
import { DatabaseSync } from "node:sqlite";

type Call = (op: string, input?: unknown, workspace?: string) => Promise<unknown>;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

export async function standIn(quiet = false): Promise<{ url: string; server: Server; sent: unknown[] }> {
  const now = Math.floor(Date.now() / 1000);
  const person = (id: number, name: string, texts: [number, string][]) =>
    texts.map(([ago, text], i) => ({
      update_id: id * 100 + i,
      message: {
        message_id: id * 100 + i,
        date: now - ago,
        text,
        chat: { id, type: "private" },
        from: { id, first_name: name },
      },
    }));
  const updates = [
    ...person(5001, "Meera Iyer", [
      [90 * 60, "Hi! Can I move my cleaning from Thursday to Friday morning?"],
      [80 * 60, "Also, do you take UPI for the bill?"],
    ]),
    ...person(5002, "रोहन शर्मा", [[26 * 3600, "नमस्ते, क्या शनिवार को दोपहर में समय मिल सकता है?"]]),
    ...person(5003, "Dr. Faisal Qureshi from the Pune Dental Supplies Association of Western India", [
      [
        3 * 86400,
        "Your order of 40 boxes of composite resin shipped this morning. Tracking and the full invoice, with the amended delivery window and the warehouse contact, are in the attached message.",
      ],
    ]),
  ];
  const sent: unknown[] = [];
  const server = createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      const method = (req.url ?? "").split("/").pop() ?? "";
      const ok = (result: unknown) => {
        res.setHeader("content-type", "application/json");
        res.end(JSON.stringify({ ok: true, result }));
      };
      const input = body ? (JSON.parse(body) as { offset?: number }) : {};
      if (method === "getMe")
        return ok({ id: 42, is_bot: true, first_name: "Studio bot", username: "kaveri_studio_bot" });
      if (method === "getUpdates")
        return ok(quiet ? [] : updates.filter((u) => u.update_id >= (input.offset ?? 0)));
      if (method === "sendMessage") {
        sent.push(input);
        return ok({ message_id: 9000 + sent.length, chat: { id: 1 }, date: Math.floor(Date.now() / 1000) });
      }
      ok(true);
    });
  });
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const addr = server.address();
  return { url: `http://127.0.0.1:${typeof addr === "object" && addr ? addr.port : 0}`, server, sent };
}

/**
 * A fabric order that a workflow moved from Kaveri Textiles to Tarang Silks, and a message about it
 * from Kaveri's account that was refused. An agent's change cannot be made from here, so the row
 * the owner's change wrote is relabelled in the throwaway database, in the shape the kernel writes.
 */
export async function seedMoved(call: Call, ws: string, home: string, connection: string, kaveri: string) {
  await call(
    "objects.type_save",
    {
      name: "od_order",
      title: "Order",
      plural: "Orders",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text" },
        { key: "client", title: "Client", kind: "relation", relation: { type: "od_client" } },
      ],
    },
    ws,
  );
  const tarang = (await call(
    "objects.create",
    { type: "od_client", fields: { name: "Tarang Silks" } },
    ws,
  )) as {
    id: string;
  };
  const order = (await call(
    "objects.create",
    { type: "od_order", fields: { name: "Order 114, fabric", client: kaveri } },
    ws,
  )) as { id: string; version: number };
  await call("objects.update", { id: order.id, version: order.version, fields: { client: tarang.id } }, ws);
  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare("UPDATE object_changes SET actor=? WHERE object_id=? AND kind='updated'").run(
    "workflow:wf_import",
    order.id,
  );
  db.close();
  await call(
    "inbox.draft",
    {
      to: "5001",
      channel: "telegram",
      text: "Your order is on its way.",
      from: { connection_id: connection },
      about: order.id,
      key: "look-moved",
    },
    ws,
  ).catch(() => {});
  return { order: order.id, tarang: tarang.id };
}

/** `stop` closes the stand-in; `meera` is the id of the conversation with replies, a draft and a follow-up. */
export async function seedConnect(
  call: Call,
  ws: string,
  home?: string,
): Promise<{ stop: () => void; meera: string; mcp: string; order: string }> {
  const fake = await standIn();
  const step = (await call(
    "connections.start",
    {
      connector: "telegram",
      config: { base_url: fake.url, long_poll_seconds: 0, poll_seconds: 2, timeout_seconds: 2 },
    },
    ws,
  )) as { connection_id: string };
  await call("connections.finish", { connection_id: step.connection_id, values: { token: "123:t" } }, ws);
  // Two clients, one account each: one stays theirs, the other's client is removed.
  await call(
    "objects.type_save",
    {
      name: "od_client",
      title: "Client",
      plural: "Clients",
      title_field: "name",
      fields: [{ key: "name", title: "Name", kind: "text" }],
    },
    ws,
  );
  const kaveri = (await call(
    "objects.create",
    { type: "od_client", fields: { name: "Kaveri Textiles" } },
    ws,
  )) as { id: string };
  const ananya = (await call(
    "objects.create",
    { type: "od_client", fields: { name: "Ananya Looms" } },
    ws,
  )) as { id: string };
  const fake2 = await standIn(true);
  const step2 = (await call(
    "connections.start",
    {
      connector: "telegram",
      label: "Looms desk",
      config: { base_url: fake2.url, long_poll_seconds: 0, poll_seconds: 2, timeout_seconds: 2 },
    },
    ws,
  )) as { connection_id: string };
  await call("connections.finish", { connection_id: step2.connection_id, values: { token: "456:t" } }, ws);
  await call(
    "connections.belongs",
    { id: step2.connection_id, to: { type: "od_client", id: ananya.id } },
    ws,
  );
  await call("objects.archive", { id: ananya.id }, ws);
  // Tool servers: a program that answers, one that does not, an address not tried, one switched off.
  const stub = new URL("./mcp-stub.mjs", import.meta.url).pathname;
  const notes = (await call(
    "mcp.add",
    { name: "notes", transport: { kind: "stdio", command: process.execPath, args: [stub] } },
    ws,
  )) as { id: string };
  await call("mcp.test", { id: notes.id }, ws).catch(() => {});
  await call("mcp.classify", { id: notes.id, tool: "search_notes", effect: "read" }, ws).catch(() => {});
  const broken = (await call(
    "mcp.add",
    {
      name: "ledger",
      transport: { kind: "stdio", command: process.execPath, args: ["-e", "process.exit(1)"] },
    },
    ws,
  )) as { id: string };
  await call("mcp.test", { id: broken.id }, ws).catch(() => {});
  await call(
    "mcp.add",
    { name: "calendar", transport: { kind: "http", url: "https://tools.example.com/mcp" } },
    ws,
  );
  const off = (await call(
    "mcp.add",
    { name: "archive", transport: { kind: "stdio", command: process.execPath, args: [stub] } },
    ws,
  )) as { id: string };
  await call("mcp.set_enabled", { id: off.id, enabled: false }, ws);
  let threads: { id: string; person_name: string }[] = [];
  for (let i = 0; i < 100 && threads.length < 3; i++) {
    await new Promise((r) => setTimeout(r, 200));
    threads = (await call("inbox.threads", {}, ws)) as typeof threads;
  }
  const meera = threads.find((t) => t.person_name === "Meera Iyer");
  if (meera) {
    await call(
      "inbox.send",
      { thread_id: meera.id, text: "Friday at 10 works. UPI is fine.", key: "look-1" },
      ws,
    );
    await call(
      "inbox.draft",
      { thread_id: meera.id, text: "See you Friday at 10, Meera.", key: "look-2" },
      ws,
    );
    await call(
      "inbox.follow_up",
      { thread_id: meera.id, text: "Do you still need Friday?", after_hours: 24 },
      ws,
    );
  }
  // Said after the replies: outreach's guard refuses a reply from a client's mailbox (reported).
  await call("connections.belongs", { id: step.connection_id, to: { type: "od_client", id: kaveri.id } }, ws);
  const moved = home
    ? await seedMoved(call, ws, home, step.connection_id, kaveri.id)
    : { order: "", tarang: "" };
  const midnight = new Date();
  midnight.setHours(0, 0, 0, 0);
  const day = (n: number, hour: number) => midnight.getTime() + n * DAY + hour * HOUR;
  const book = (key: string, title: string, start: number, minutes: number, extra: object = {}) =>
    call("calendar.book", { title, start_at: start, duration_minutes: minutes, key, ...extra }, ws);
  await book("look-c1", "Cleaning: Meera Iyer", day(1, 10), 45, { location: "Chair 2" });
  await book("look-c2", "रोहन शर्मा: जाँच", day(2, 12), 30);
  await book(
    "look-c3",
    "Supplier call about composite resin delivery and the amended invoice",
    day(0, 15),
    60,
  );
  await book("look-c4", "Team lunch", day(3, 13), 60);
  await book("look-c5", "Closed for the festival", day(5, 0), 24 * 60, { all_day: true });
  await book("look-c6", "Root canal, long appointment", day(8, 9), 120, { allow_conflict: true });
  return {
    stop: () => {
      fake.server.close();
      fake2.server.close();
    },
    meera: meera?.id ?? "",
    mcp: notes.id,
    order: moved.order,
  };
}
