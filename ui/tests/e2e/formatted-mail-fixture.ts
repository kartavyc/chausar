import { createServer, type Server, type Socket } from "node:net";
import { createInterface } from "node:readline";
import type { Stage } from "./fixtures";
import { twoPages } from "./mail-organization-fixture";
import { smtpSink } from "./mail-stand-in";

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
<img src="cid:stamp%40shop.invalid" alt="Shop stamp" onload="window.print()">
<img src="cid:stamp@shop.invalid"><img src="cid:missing@shop.invalid">`,
).toString("base64");
// A 24 by 12 RGB stamp with a white centre.
const png =
  "iVBORw0KGgoAAAANSUhEUgAAABgAAAAMCAIAAAD3UuoiAAAAH0lEQVR4nGPQ31ZDFcQwFAz6TwQYNWiwGTT40hF5CACr1wEffNcf1QAAAABJRU5ErkJggg==";

const pdf = twoPages();

function letter(uid: number, subject: string, text: string, formatted: boolean, headers: string[] = []) {
  const id = `<order-${uid}@shop.invalid>`;
  const plain = ["Content-Type: text/plain; charset=utf-8", "Content-Transfer-Encoding: 8bit", "", text];
  const raw = [
    "From: Shop <orders@shop.invalid>",
    "To: " + address,
    ...headers,
    "Subject: " + subject,
    "Message-ID: " + id,
    `Date: Mon, 28 Dec 2026 12:0${uid}:00 +0000`,
    "MIME-Version: 1.0",
    ...(formatted
      ? [
          'Content-Type: multipart/mixed; boundary="bundle"',
          "",
          "--bundle",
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
          "--bundle",
          "Content-Type: application/pdf",
          'Content-Disposition: attachment; filename="invoice.pdf"',
          "Content-Transfer-Encoding: base64",
          "",
          pdf,
          "--bundle--",
        ]
      : plain),
    "",
  ].join("\r\n");
  const body = `("text" "plain" ("charset" "UTF-8") NIL NIL "8bit" ${Buffer.byteLength(text)} 1)`;
  const tree = formatted
    ? `(((${body}("text" "html" ("charset" "UTF-8") NIL NIL "base64" ${html.length} 1) "alternative")` +
      `("image" "png" NIL "<stamp@shop.invalid>" NIL "base64" ${png.length} NIL ("inline" NIL)) "related")` +
      `("application" "pdf" NIL NIL NIL "base64" ${pdf.length} NIL ("attachment" ("filename" "invoice.pdf"))) "mixed")`
    : body;
  const sections = new Map([["metadata", ""]]);
  if (formatted) {
    sections.set("1.1.2", html);
    sections.set("1.2", png);
  }
  return { uid, subject, text, id, raw, tree, sections, formatted };
}

export const invoice = letter(1, "Order invoice", "Please pay 450 rupees by Friday.", true);
export const collection = letter(2, "Collection time", "Collect the boxes at noon.", false);
export const quote = letter(1, "Order quote", "Can we pack two boxes?", false, ["Cc: early@shop.invalid"]);
export const revised = letter(2, "Final invoice", "बिल ₹450 का है। Please pay by Friday.", true, [
  "In-Reply-To: <billing@shop.invalid>",
  "References: " + quote.id + " <billing@shop.invalid>",
  "Cc: clerk@shop.invalid, omitted@shop.invalid",
  "Bcc: private@shop.invalid",
  "Reply-To: elsewhere@shop.invalid",
]);
const literal = (value: string) => `{${Buffer.byteLength(value)}}\r\n${value}`;

// For a reply the server keeps DATA but drops its acknowledgement. Sent can
// prove the exact message later. The sink records any repeated submission.
export async function formattedMailbox(mode: "read" | "reply" = "read") {
  const letters = mode === "reply" ? [quote, revised] : [invoice, collection];
  const reads: string[] = [];
  const unexpected: string[] = [];
  const sockets = new Set<Socket>();
  let arrived = false;
  let synced = false;
  const state = { changeStamp: false, visibleInSent: false };
  const { smtp, sent } =
    mode === "reply"
      ? smtpSink(sockets, password, Promise.resolve("disconnect"))
      : {
          sent: [],
          smtp: createServer((socket) => {
            unexpected.push("SMTP connection");
            socket.destroy();
          }),
        };
  const server = createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    socket.on("error", () => socket.destroy());
    socket.write("* OK local mailbox\r\n");
    let selected = false;
    let checking = false;
    createInterface({ input: socket }).on("line", (line) => {
      const [tag, ...words] = line.split(" ");
      const cmd = words.join(" ");
      const ok = (rows = "") => socket.write(rows + tag + " OK done\r\n");
      if (cmd === `LOGIN "${address}" "${password}"`) return ok();
      if (cmd === "LOGOUT") return socket.end(`* BYE\r\n${tag} OK done\r\n`);
      if (mode === "reply" && cmd === 'LIST "" "*"') return ok('* LIST (\\Sent) "/" "Sent"\r\n');
      if (mode === "reply" && cmd === 'EXAMINE "Sent"') {
        checking = true;
        return ok("* OK [UIDVALIDITY 8] current\r\n");
      }
      if (checking) {
        const id = /^Message-ID: (<[^>]+>)/im.exec(sent[0]?.data ?? "")?.[1];
        if (id && cmd === `UID SEARCH HEADER Message-ID "${id}"`) {
          reads.push("Sent:search");
          return ok(state.visibleInSent ? "* SEARCH 9\r\n" : "* SEARCH\r\n");
        }
        if (
          id &&
          state.visibleInSent &&
          cmd === "UID FETCH 9 (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"
        ) {
          reads.push("Sent:header");
          const header = literal("Message-ID: " + id + "\r\n\r\n");
          return ok(`* 1 FETCH (UID 9 FLAGS () BODY[HEADER.FIELDS (MESSAGE-ID)] ${header})\r\n`);
        }
      }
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
          letters
            .map(({ uid, raw }) => `* ${uid} FETCH (UID ${uid} RFC822.SIZE ${Buffer.byteLength(raw)})\r\n`)
            .join(""),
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
        if (
          selected &&
          mail.formatted &&
          cmd === `UID FETCH ${mail.uid} (UID FLAGS BODY.PEEK[2]<0.${pdf.length + 1}>)`
        ) {
          reads.push(`${mail.uid}:2`);
          return ok(`* ${mail.uid} FETCH (UID ${mail.uid} FLAGS () BODY[2]<0> ${literal(pdf)})\r\n`);
        }
        for (const [part, data] of mail.sections) {
          const peek = data ? `BODY.PEEK[${part}]<0.${data.length + 1}> ` : "";
          const meta = "BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)]<0.8193> BODYSTRUCTURE";
          if (!selected || cmd !== `UID FETCH ${mail.uid} (UID FLAGS ${peek}${meta})`) continue;
          reads.push(`${mail.uid}:${part}`);
          const body = data ? `BODY[${part}]<0> ${literal(data)} ` : "";
          const header = literal("Message-ID: " + mail.id + "\r\n\r\n");
          const tree =
            state.changeStamp && part === "1.2" ? mail.tree.replace("stamp@", "other@") : mail.tree;
          return ok(
            `* ${mail.uid} FETCH (UID ${mail.uid} FLAGS () ${body}BODY[HEADER.FIELDS (MESSAGE-ID)]<0> ${header} BODYSTRUCTURE ${tree})\r\n`,
          );
        }
      }
      unexpected.push(cmd.startsWith("LOGIN ") ? "bad login" : cmd);
      socket.write(`${tag} BAD unsupported command\r\n`);
    });
  });
  const imapPort = await listen(server);
  const smtpPort = await listen(smtp);
  return {
    reads,
    sent,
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
