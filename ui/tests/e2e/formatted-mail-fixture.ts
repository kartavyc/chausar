import { createServer, type Server, type Socket } from "node:net";
import { createInterface } from "node:readline";
import type { Stage } from "./fixtures";

const address = "desk@example.invalid";
const password = "loopback-test-only";
const html = Buffer.from(
  `<head><style>@import "https://tracker.invalid/style";</style></head>
<h2>बिल &amp; सामान</h2><p>Total <b>₹450</b> <i>due Friday</i></p>
<blockquote>Two boxes</blockquote>
<a href="https://tracker.invalid/open" onclick="window.print()">View order</a>
<form><input>Private form</form><script>window.print()</script>
<iframe src="https://tracker.invalid/frame"></iframe>
<img src="https://tracker.invalid/pixel"><img src="data:image/svg+xml,unused">
<img src="cid:stamp@shop.invalid" alt="Shop stamp" onload="window.print()">
<img src="cid:stamp@shop.invalid"><img src="cid:missing@shop.invalid">`,
).toString("base64");
// A 24 by 12 RGB stamp with a white centre.
const png =
  "iVBORw0KGgoAAAANSUhEUgAAABgAAAAMCAIAAAD3UuoiAAAAH0lEQVR4nGPQ31ZDFcQwFAz6TwQYNWiwGTT40hF5CACr1wEffNcf1QAAAABJRU5ErkJggg==";

function letter(uid: number, subject: string, text: string, formatted: boolean) {
  const id = `<order-${uid}@shop.invalid>`;
  const plain = ["Content-Type: text/plain; charset=utf-8", "", text];
  const raw = [
    "From: Shop <orders@shop.invalid>",
    "To: " + address,
    "Subject: " + subject,
    "Message-ID: " + id,
    "Date: Mon, 28 Dec 2026 12:00:00 +0000",
    "MIME-Version: 1.0",
    ...(formatted
      ? [
          'Content-Type: multipart/related; boundary="order"',
          "",
          "--order",
          'Content-Type: multipart/alternative; boundary="details"',
          "",
          "--details",
          ...plain,
          "--details",
          "Content-Type: text/html; charset=utf-8",
          "Content-Transfer-Encoding: base64",
          "",
          html,
          "--details--",
          "--order",
          "Content-Type: image/png",
          "Content-ID: <stamp@shop.invalid>",
          "Content-Disposition: inline",
          "Content-Transfer-Encoding: base64",
          "",
          png,
          "--order--",
        ]
      : plain),
    "",
  ].join("\r\n");
  const body = `("text" "plain" ("charset" "UTF-8") NIL NIL "7bit" ${text.length} 1)`;
  const tree = formatted
    ? `((${body}("text" "html" ("charset" "UTF-8") NIL NIL "base64" ${html.length} 1) "alternative")` +
      `("image" "png" NIL "<stamp@shop.invalid>" NIL "base64" ${png.length} NIL ("inline" NIL)) "related")`
    : body;
  const sections = new Map([["metadata", ""]]);
  if (formatted) {
    sections.set("1.2", html);
    sections.set("2", png);
  }
  return { uid, subject, text, id, raw, tree, sections };
}

export const invoice = letter(1, "Order invoice", "Please pay 450 rupees by Friday.", true);
export const collection = letter(2, "Collection time", "Collect the boxes at noon.", false);
const letters = [invoice, collection];
const literal = (value: string) => `{${Buffer.byteLength(value)}}\r\n${value}`;

// Accept only the initial sync and bounded, read-only preview commands. Every section
// must ask the server to return the Message-ID and MIME structure again.
export async function formattedMailbox() {
  const reads: string[] = [];
  const unexpected: string[] = [];
  const sockets = new Set<Socket>();
  let arrived = false;
  let synced = false;
  const state = { changeStamp: false };
  const server = createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    socket.on("error", () => socket.destroy());
    socket.write("* OK local mailbox\r\n");
    let selected = false;
    createInterface({ input: socket }).on("line", (line) => {
      const [tag, ...words] = line.split(" ");
      const cmd = words.join(" ");
      const ok = (rows = "") => socket.write(rows + tag + " OK done\r\n");
      if (cmd === `LOGIN "${address}" "${password}"`) return ok();
      if (cmd === "LOGOUT") return socket.end(`* BYE\r\n${tag} OK done\r\n`);
      if (cmd === "EXAMINE INBOX" || cmd === 'EXAMINE "INBOX"') {
        selected = true;
        // The first poll records UIDNEXT. Both letters arrive immediately afterwards.
        const count = arrived ? letters.length : 0;
        arrived = true;
        return ok(
          `* ${count} EXISTS\r\n* OK [UIDVALIDITY 7] current\r\n* OK [UIDNEXT ${count + 1}] next\r\n`,
        );
      }
      if (selected && cmd === "UID FETCH 1:2 (UID RFC822.SIZE)")
        return ok(
          letters.map(({ uid, raw }) => `* ${uid} FETCH (UID ${uid} RFC822.SIZE ${raw.length})\r\n`).join(""),
        );
      if (selected && !synced && /^UID FETCH 1,2 \(UID INTERNALDATE BODY\.PEEK\[\]<0\.\d+>\)$/.test(cmd)) {
        synced = true;
        return ok(
          letters
            .map(
              ({ uid, raw }) =>
                `* ${uid} FETCH (UID ${uid} INTERNALDATE "28-Dec-2026 12:00:00 +0000" BODY[]<0> ${literal(raw)})\r\n`,
            )
            .join(""),
        );
      }
      for (const mail of letters) {
        for (const [part, data] of mail.sections) {
          const peek = data ? `BODY.PEEK[${part}]<0.${data.length + 1}> ` : "";
          const meta = "BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)]<0.8193> BODYSTRUCTURE";
          if (!selected || cmd !== `UID FETCH ${mail.uid} (UID FLAGS ${peek}${meta})`) continue;
          reads.push(`${mail.uid}:${part}`);
          const body = data ? `BODY[${part}]<0> ${literal(data)} ` : "";
          const header = literal("Message-ID: " + mail.id + "\r\n\r\n");
          const tree = state.changeStamp && part === "2" ? mail.tree.replace("stamp@", "other@") : mail.tree;
          return ok(
            `* ${mail.uid} FETCH (UID ${mail.uid} FLAGS () ${body}BODY[HEADER.FIELDS (MESSAGE-ID)]<0> ${header} BODYSTRUCTURE ${tree})\r\n`,
          );
        }
      }
      unexpected.push(cmd.startsWith("LOGIN ") ? "bad login" : cmd);
      socket.write(`${tag} BAD unsupported command\r\n`);
    });
  });
  const smtp = createServer((socket) => {
    unexpected.push("SMTP connection");
    socket.destroy();
  });
  const imapPort = await listen(server);
  const smtpPort = await listen(smtp);
  return {
    reads,
    unexpected,
    state,
    async connect(app: Stage, workspace: string) {
      const result = (await app.call(
        "connections.start",
        {
          connector: "mail",
          config: { plain: true, poll_seconds: 5 },
          values: {
            address,
            password,
            imap_host: "127.0.0.1",
            imap_port: String(imapPort),
            smtp_host: "127.0.0.1",
            smtp_port: String(smtpPort),
          },
        },
        workspace,
      )) as { connection_id: string };
      return result.connection_id;
    },
    async stop() {
      for (const socket of sockets) socket.destroy();
      for (const listener of [server, smtp])
        await new Promise<void>((resolve, reject) =>
          listener.close((err) => (err ? reject(err) : resolve())),
        );
    },
  };
}

async function listen(server: Server) {
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const endpoint = server.address();
  if (!endpoint || typeof endpoint === "string") throw new Error("Missing mailbox port");
  return endpoint.port;
}
