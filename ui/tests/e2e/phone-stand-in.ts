/**
 * A WhatsApp number on this computer: it answers what the connector asks Meta, keeps what is sent
 * through it, and delivers what somebody writes to the engine with Meta's signature. Nothing leaves
 * the machine.
 */
import { createHmac } from "node:crypto";
import { type Server, createServer } from "node:http";

const SECRET = "stand-in-app-secret";

export type StandInPhone = {
  /** What was sent through it, in order. */
  sent: { to?: string; text?: { body: string } }[];
  /** Connect it to a workspace, and wait until it is ready. */
  connect(call: (op: string, input: object) => Promise<unknown>, engine: string): Promise<string>;
  /** Somebody writes to the number. */
  writes(from: string, name: string, text: string, replyTo?: string): Promise<string>;
  stop(): Promise<void>;
};

export async function standInPhone(): Promise<StandInPhone> {
  const sent: StandInPhone["sent"] = [];
  let hook = "";
  let n = 0;
  const srv: Server = createServer((req, res) => {
    let raw = "";
    req.on("data", (d: Buffer) => (raw += d.toString("utf8")));
    req.on("end", () => {
      let out: unknown = {
        id: "1550",
        verified_name: "Switch desk (invented)",
        display_phone_number: "+44 20 7946 0000",
      };
      if (req.url?.includes("/message_templates")) {
        const body = [
          { type: "BODY", text: "Hello {{1}}, there is an update on your job search." },
          { type: "BUTTONS", buttons: [{ type: "QUICK_REPLY", text: "Show me" }] },
        ];
        out = {
          data: [
            {
              id: "1",
              name: "news_ready",
              language: "en",
              status: "APPROVED",
              category: "UTILITY",
              components: body,
            },
            {
              id: "2",
              name: "not_yet",
              language: "en",
              status: "PENDING",
              category: "UTILITY",
              components: body,
            },
          ],
        };
      } else if (req.method === "POST" && req.url?.endsWith("/messages")) {
        sent.push(JSON.parse(raw) as StandInPhone["sent"][number]);
        out = { messaging_product: "whatsapp", messages: [{ id: `wamid.out${sent.length}` }] };
      }
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify(out));
    });
  });
  const port = await new Promise<number>((r) =>
    srv.listen(0, "127.0.0.1", () => {
      const a = srv.address();
      r(typeof a === "object" && a ? a.port : 0);
    }),
  );
  return {
    sent,
    async connect(call, engine) {
      const base_url = `http://127.0.0.1:${port}`;
      const { connection_id: id } = (await call("connections.start", {
        connector: "whatsapp",
        config: { base_url, phone_number_id: "1550", business_account_id: "9001" },
        values: { token: "stand-in-token", app_secret: SECRET, verify_token: "stand-in phrase" },
      })) as { connection_id: string };
      for (let i = 0; i < 100; i++) {
        const c = (await call("connections.get", { id })) as { state: string };
        if (c.state === "ready") break;
        await new Promise((r) => setTimeout(r, 200));
      }
      hook = `${engine}/hooks/connect/whatsapp/${id}`;
      return id;
    },
    async writes(from, name, text, replyTo) {
      const id = `wamid.in${++n}`;
      const wa = from.replace(/\D/g, "");
      const value = {
        messaging_product: "whatsapp",
        metadata: { display_phone_number: "442079460000", phone_number_id: "1550" },
        contacts: [{ profile: { name }, wa_id: wa }],
        messages: [
          {
            from: wa,
            id,
            context: replyTo ? { id: replyTo, from: wa } : undefined,
            timestamp: String(Math.floor(Date.now() / 1000)),
            type: "text",
            text: { body: text },
          },
        ],
      };
      const body = JSON.stringify({
        object: "whatsapp_business_account",
        entry: [{ id: "9001", changes: [{ field: "messages", value }] }],
      });
      const signature = `sha256=${createHmac("sha256", SECRET).update(body).digest("hex")}`;
      const r = await fetch(hook, {
        method: "POST",
        headers: { "content-type": "application/json", "x-hub-signature-256": signature },
        body,
      });
      if (!r.ok) throw new Error(`The engine refused the message: ${r.status}`);
      return id;
    },
    stop: () =>
      new Promise((r) => {
        srv.closeAllConnections();
        srv.close(() => r());
      }),
  };
}
