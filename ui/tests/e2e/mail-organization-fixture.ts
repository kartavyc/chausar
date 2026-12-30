import { createServer, type Socket } from "node:net";
import type { InboxMessage, ThreadRow } from "../../src/contracts";
import { expect, type Stage } from "./fixtures";

const archive = "Projects/Work &AMk-";
const parent = "Projects";
const quote = (value: string) => JSON.stringify(value);
const password = "loopback-test-only";

type Mail = {
  part?: string;
  filename: string;
  subtype: string;
  subject: string;
  id: string;
  raw: string;
  flags: Set<string>;
};

export async function organizationMailbox(address: string, destination = archive) {
  const inbox = new Map<number, Mail>();
  const filed = new Map<number, Mail>();
  const managed = new Map<string, number>();
  /** Message counts for managed folders. A folder that is not listed here is empty. */
  const held = new Map<string, number>();
  const commands: string[] = [];
  const sockets = new Set<Socket>();
  const state = { validity: 7, dropStore: false, dropMove: false, dropDelete: false, listDestination: true };
  let nextInbox = 1;
  let nextFiled = 21;
  const server = createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    socket.on("error", () => socket.destroy());
    socket.write("* OK test IMAP ready\r\n");
    let input = "";
    let selected = "";
    let signedIn = false;
    socket.setEncoding("utf8").on("data", (chunk: string) => {
      input += chunk;
      while (input.includes("\r\n") && !socket.destroyed) {
        const end = input.indexOf("\r\n");
        const line = input.slice(0, end);
        input = input.slice(end + 2);
        const split = line.indexOf(" ");
        const tag = line.slice(0, split);
        const cmd = line.slice(split + 1);
        const send = (rows = "", status = "OK done") => socket.write(rows + tag + " " + status + "\r\n");
        if (cmd.startsWith("LOGIN ")) {
          signedIn = cmd === "LOGIN " + quote(address) + " " + quote(password);
          send("", signedIn ? "OK logged in" : "NO bad login");
          continue;
        }
        if (!signedIn) {
          send("", "BAD sign in first");
          continue;
        }
        const box = selected === "INBOX" ? inbox : filed;
        const available = state.listDestination;
        commands.push(cmd);
        if (cmd === "CAPABILITY") {
          send("* CAPABILITY IMAP4rev1 UIDPLUS MOVE\r\n");
        } else if (cmd === 'LIST "" "*"') {
          send(
            '* LIST (\\Inbox) "/" INBOX\r\n' +
              '* LIST (\\Noselect) "/" ' +
              quote(parent) +
              "\r\n" +
              (available ? '* LIST (\\HasNoChildren) "/" ' + quote(destination) + "\r\n" : "") +
              [...managed.keys()]
                .map((name) => '* LIST (\\HasNoChildren) "/" ' + quote(name) + "\r\n")
                .join(""),
          );
        } else if (cmd === 'LIST "" ""') {
          send('* LIST (\\Noselect) "/" ""\r\n');
        } else if (cmd.startsWith('LIST "" ')) {
          send(
            available && cmd === 'LIST "" ' + quote(destination)
              ? '* LIST (\\HasNoChildren) "/" ' + quote(destination) + "\r\n"
              : "",
          );
        } else if (/^(EXAMINE|SELECT) /.test(cmd)) {
          selected = cmd.slice(cmd.indexOf(" ") + 1);
          if (selected.startsWith('"')) selected = JSON.parse(selected) as string;
          if (selected !== "INBOX" && !(available && selected === destination) && !managed.has(selected)) {
            send("", "NO unavailable");
            continue;
          }
          const source = selected === "INBOX";
          send(
            "* " +
              (source ? inbox.size : managed.has(selected) ? (held.get(selected) ?? 0) : filed.size) +
              " EXISTS\r\n" +
              "* OK [UIDVALIDITY " +
              (source ? state.validity : (managed.get(selected) ?? 18)) +
              "] current\r\n" +
              "* OK [UIDNEXT " +
              (source ? nextInbox : nextFiled) +
              "] next\r\n",
          );
        } else if (/^CREATE "[A-Za-z ]+"$/.test(cmd)) {
          const name = cmd.slice(8, -1);
          if (managed.has(name)) send("", "NO exists");
          else {
            managed.set(name, 30 + managed.size);
            send();
          }
        } else if (/^RENAME "[A-Za-z ]+" "[A-Za-z ]+"$/.test(cmd)) {
          const [from, to] = cmd.slice(8, -1).split('" "') as [string, string];
          const validity = managed.get(from);
          if (!validity || managed.has(to)) send("", "NO unavailable");
          else {
            managed.delete(from);
            managed.set(to, validity);
            send();
          }
        } else if (/^DELETE "[A-Za-z ]+"$/.test(cmd)) {
          // Lose the connection without deleting. The client cannot tell which side of the change failed.
          if (state.dropDelete) socket.destroy();
          // Like a real server, this also deletes a folder with mail. The client must refuse first.
          else if (managed.delete(cmd.slice(8, -1))) send();
          else send("", "NO unavailable");
        } else if (cmd.startsWith("UID FETCH ") && selected) {
          const set = cmd.split(" ")[2]!;
          const wanted = [...box].filter(([uid]) =>
            set.split(",").some((part) => {
              const [start, end = start] = part.split(":");
              return uid >= Number(start) && uid <= Number(end);
            }),
          );
          const rows = wanted.map(([uid, mail]) => {
            const prefix = "* " + uid + " FETCH (UID " + uid;
            if (cmd.includes("RFC822.SIZE"))
              return prefix + " RFC822.SIZE " + Buffer.byteLength(mail.raw) + ")\r\n";
            const body = (name: string, raw: string) =>
              name + " {" + Buffer.byteLength(raw) + "}\r\n" + raw + ")\r\n";
            if (mail.part && cmd.includes("BODYSTRUCTURE")) {
              const header = "Message-ID: " + mail.id + "\r\n\r\n";
              const structure =
                '(("text" "plain" NIL NIL NIL "7bit" 12 1)("application" ' +
                quote(mail.subtype) +
                ' NIL NIL NIL "base64" ' +
                mail.part.length +
                ' NIL ("attachment" ("filename" ' +
                quote(mail.filename) +
                ')) NIL) "mixed")';
              return (
                prefix +
                " FLAGS () BODY[HEADER.FIELDS (MESSAGE-ID)]<0> {" +
                header.length +
                "}\r\n" +
                header +
                " BODYSTRUCTURE " +
                structure +
                ")\r\n"
              );
            }
            if (mail.part && cmd.includes("BODY.PEEK[2]"))
              return prefix + " FLAGS () " + body("BODY[2]<0>", mail.part);
            if (cmd.includes("HEADER.FIELDS (MESSAGE-ID)"))
              return (
                prefix +
                " FLAGS (" +
                [...mail.flags].join(" ") +
                ") " +
                body("BODY[HEADER.FIELDS (MESSAGE-ID)]", "Message-ID: " + mail.id + "\r\n\r\n")
              );
            return prefix + ' INTERNALDATE "28-Dec-2026 12:00:00 +0000" ' + body("BODY[]<0>", mail.raw);
          });
          send(rows.join(""));
        } else if (cmd.startsWith("UID STORE ") && (selected === "INBOX" || selected === destination)) {
          const [, , uid, flags] = cmd.split(" ");
          const mail = box.get(Number(uid));
          if (!mail || !/^[+-]FLAGS\.SILENT$/.test(flags ?? "") || !cmd.endsWith(" (\\Seen)")) {
            send("", "BAD unknown flag change");
            continue;
          }
          if (flags === "+FLAGS.SILENT") mail.flags.add("\\Seen");
          else mail.flags.delete("\\Seen");
          if (state.dropStore) socket.destroy();
          else send();
        } else if (cmd.startsWith("UID MOVE ") && selected === "INBOX") {
          const [, , uid] = cmd.split(" ");
          const mail = inbox.get(Number(uid));
          if (!mail || !available || cmd !== "UID MOVE " + uid + " " + quote(destination)) {
            send("", "NO wrong destination");
            continue;
          }
          const newUid = nextFiled++;
          filed.set(newUid, mail);
          inbox.delete(Number(uid));
          if (state.dropMove) socket.destroy();
          else send("", "OK [COPYUID 18 " + uid + " " + newUid + "] moved");
        } else if (cmd.startsWith("UID SEARCH UID ") && selected) {
          const hits = cmd
            .slice("UID SEARCH UID ".length)
            .split(",")
            .filter((uid) => box.has(Number(uid)));
          send("* SEARCH" + hits.map((uid) => " " + uid).join("") + "\r\n");
        } else if (cmd === "LOGOUT") {
          send("* BYE closing\r\n");
          socket.end();
        } else {
          send("", "BAD unexpected command");
        }
      }
    });
  });
  const port = await new Promise<number>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const endpoint = server.address();
      if (endpoint && typeof endpoint !== "string") resolve(endpoint.port);
    });
  });
  return {
    address,
    destination,
    inbox,
    filed,
    managed,
    held,
    commands,
    state,
    receive(subject: string, replyTo?: string, part?: string, filename = "proof.pdf") {
      const subtype = filename.endsWith(".pdf") ? "pdf" : "octet-stream";
      const uid = nextInbox++;
      const id = "<mail-" + uid + "@sender.example.invalid>";
      const raw = [
        "From: Orders <orders@sender.example.invalid>",
        "To: " + address,
        "Subject: " + subject,
        "Message-ID: " + id,
        ...(replyTo ? ["References: " + replyTo, "In-Reply-To: " + replyTo] : []),
        "Date: Mon, 28 Dec 2026 12:00:00 +0000",
        ...(part ? ['Content-Type: multipart/mixed; boundary="fixture"', "", "--fixture"] : []),
        "Content-Type: text/plain; charset=utf-8",
        "",
        "Details for " + subject,
        ...(part
          ? [
              "--fixture",
              "Content-Type: application/" + subtype,
              "Content-Disposition: attachment; filename=" + quote(filename),
              "Content-Transfer-Encoding: base64",
              "",
              part,
              "--fixture--",
            ]
          : []),
        "",
      ].join("\r\n");
      inbox.set(uid, { id, subject, raw, part, filename, subtype, flags: new Set(["\\Flagged"]) });
      return { uid, id };
    },
    async connect(app: Stage, workspace: string) {
      const { connection_id: connection } = (await app.call(
        "connections.start",
        {
          connector: "mail",
          config: { plain: true, poll_seconds: 5 },
          values: {
            address,
            imap_host: "127.0.0.1",
            imap_port: String(port),
            smtp_host: "127.0.0.1",
            smtp_port: "1",
            password,
          },
        },
        workspace,
      )) as { connection_id: string };
      // Wait for the first poll's baseline before adding messages.
      await expect
        .poll(() => app.call("connections.get", { id: connection }, workspace))
        .toMatchObject({
          last_ok_at: expect.any(Number),
        });
      // Sign-in can also write last_ok_at. The first EXAMINE is the baseline.
      await expect.poll(() => commands.includes("EXAMINE INBOX")).toBe(true);
      return connection;
    },
    async stop() {
      for (const socket of sockets) socket.destroy();
      await new Promise<void>((resolve, reject) => server.close((err) => (err ? reject(err) : resolve())));
    },
  };
}

export async function filedEmail(app: Stage, workspace: string, connection: string, subject: string) {
  const list = () =>
    app.call("inbox.threads", { connection_id: connection }, workspace) as Promise<ThreadRow[]>;
  await expect
    .poll(async () => (await list()).some((thread) => thread.subject === subject), { timeout: 16_000 })
    .toBe(true);
  const thread = (await list()).find((item) => item.subject === subject)!;
  const view = (await app.call("inbox.thread", { id: thread.id }, workspace)) as { messages: InboxMessage[] };
  return { thread, message: view.messages.find((message) => message.subject === subject)! };
}

export function twoPages() {
  let doc = "%PDF-1.4\n";
  const entries: string[] = [];
  for (const body of [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Resources << >> >>",
  ]) {
    entries.push(String(doc.length).padStart(10, "0") + " 00000 n \n");
    doc += entries.length + " 0 obj\n" + body + "\nendobj\n";
  }
  const start = doc.length;
  doc +=
    "xref\n0 5\n0000000000 65535 f \n" +
    entries.join("") +
    "trailer\n<< /Root 1 0 R /Size 5 >>\nstartxref\n" +
    start +
    "\n%%EOF\n";
  return Buffer.from(doc).toString("base64");
}
