import { execFile } from "node:child_process";
import { fileURLToPath } from "node:url";
import { createServer, type Socket } from "node:net";
import { expect, type Stage } from "./fixtures";
import { standInMail } from "./mail-stand-in";

// Use the normal SMTP sink, but give IMAP a separate, persistent Drafts folder.
// UIDs differ from sequence numbers and another client's deleted mail must survive.
export async function draftMailbox() {
  const mail = await standInMail();
  const address = "desk@stationery.test";
  const values = mail.values(address);
  const inbox = new Map<number, string>();
  const drafts = new Map([[9, "Unrelated draft"]]);
  const deleted = new Set([9]);
  const commands: string[] = [];
  const sockets = new Set<Socket>();
  let next = 11;
  let loseReply = false;

  const server = createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    socket.on("error", () => socket.destroy());
    socket.write("* OK local IMAP ready\r\n");
    let selected = "";
    let writable = false;
    let buffer = Buffer.alloc(0);
    let append: { tag: string; size: number } | undefined;
    socket.on("data", (chunk) => {
      buffer = Buffer.concat([buffer, Buffer.from(chunk)]);
      while (buffer.length) {
        // A literal can span packets, contain CRLF and end mid-packet.
        if (append) {
          const { tag, size } = append;
          if (buffer.length < size + 2) return;
          if (buffer.toString("ascii", size, size + 2) !== "\r\n") return socket.destroy();
          const uid = next++;
          drafts.set(uid, buffer.toString("utf8", 0, size));
          buffer = buffer.subarray(size + 2);
          append = undefined;
          if (loseReply) {
            loseReply = false;
            return socket.destroy();
          }
          socket.write(`${tag} OK [APPENDUID 18 ${uid}] saved\r\n`);
          continue;
        }
        const end = buffer.indexOf("\r\n");
        if (end < 0) return;
        const line = buffer.toString("utf8", 0, end);
        buffer = buffer.subarray(end + 2);
        const space = line.indexOf(" ");
        const tag = line.slice(0, space);
        const cmd = line.slice(space + 1);
        const send = (rows = "", status = "OK done") => socket.write(`${rows}${tag} ${status}\r\n`);
        if (cmd.startsWith("LOGIN ")) {
          send("", cmd.includes(`"${values.password}"`) ? "OK signed in" : "NO refused");
          continue;
        }
        commands.push(cmd);
        const uid = Number(cmd.split(" ")[2]);
        const literal = /^APPEND "Work Drafts" \(\\Draft \\Seen\) \{(\d+)\}$/.exec(cmd);
        if (cmd === "CAPABILITY") send("* CAPABILITY IMAP4rev1 UIDPLUS SPECIAL-USE\r\n");
        else if (cmd.startsWith("LIST "))
          send('* LIST () "/" INBOX\r\n* LIST (\\Drafts) "/" "Work Drafts"\r\n');
        else if (/^(EXAMINE|SELECT) /.test(cmd)) {
          selected = cmd.slice(cmd.indexOf(" ") + 1).replaceAll('"', "");
          writable = cmd.startsWith("SELECT ");
          const incoming = selected === "INBOX";
          if (!incoming && selected !== "Work Drafts") {
            send("", "NO unknown folder");
            continue;
          }
          send(
            `* ${incoming ? inbox.size : drafts.size} EXISTS\r\n` +
              `* OK [UIDVALIDITY ${incoming ? 7 : 18}] current\r\n` +
              `* OK [UIDNEXT ${incoming ? inbox.size + 1 : next}] next\r\n`,
            writable ? "OK [READ-WRITE] selected" : "OK [READ-ONLY] examined",
          );
        } else if (selected === "INBOX" && cmd.startsWith("UID FETCH ")) {
          const ranges = cmd
            .split(" ")[2]!
            .split(",")
            .map((set) => set.split(":").map(Number));
          let rows = "";
          for (const [id, raw] of inbox) {
            if (!ranges.some(([a, b = a]) => id >= a! && id <= b!)) continue;
            const bytes = Buffer.byteLength(raw);
            const field = cmd.includes("RFC822.SIZE")
              ? `RFC822.SIZE ${bytes}`
              : `INTERNALDATE "28-Dec-2026 12:00:00 +0000" BODY[]<0> {${bytes}}\r\n${raw}`;
            rows += `* ${id} FETCH (UID ${id} ${field})\r\n`;
          }
          send(rows);
        } else if (cmd === "LOGOUT") {
          send("* BYE closing\r\n");
          socket.end();
        } else if (selected !== "Work Drafts") send("", "BAD unexpected command");
        else if (literal) {
          append = { tag, size: Number(literal[1]) };
          socket.write("+ ready\r\n");
        } else if (cmd === `UID FETCH ${uid} (UID FLAGS BODY.PEEK[])`) {
          const raw = drafts.get(uid);
          const seq = [...drafts.keys()].indexOf(uid) + 1;
          const flags = deleted.has(uid) ? "\\Deleted" : "\\Draft \\Seen";
          send(
            raw
              ? `* ${seq} FETCH (UID ${uid} FLAGS (${flags}) BODY[] {${Buffer.byteLength(raw)}}\r\n${raw})\r\n`
              : "",
          );
        } else if (writable && cmd === `UID STORE ${uid} +FLAGS.SILENT (\\Deleted)`) {
          if (drafts.has(uid)) deleted.add(uid);
          send();
        } else if (writable && cmd === `UID EXPUNGE ${uid}`) {
          const seq = [...drafts.keys()].indexOf(uid) + 1;
          send(deleted.delete(uid) && drafts.delete(uid) ? `* ${seq} EXPUNGE\r\n` : "");
        } else if (cmd === "UID SEARCH UNDELETED DRAFT" || cmd.startsWith("UID SEARCH HEADER Message-ID ")) {
          const hits = [...drafts].filter(([id, raw]) => {
            if (cmd === "UID SEARCH UNDELETED DRAFT") return !deleted.has(id);
            const needle = cmd.slice('UID SEARCH HEADER Message-ID "'.length, -1);
            return raw
              .split("\r\n\r\n")[0]!
              .split("\r\n")
              .some((line) => /^Message-ID:/i.test(line) && line.includes(needle));
          });
          send("* SEARCH" + hits.map(([id]) => " " + id).join("") + "\r\n");
        } else if (cmd.startsWith("UID SEARCH UID ")) {
          const wanted = Number(cmd.split(" ")[3]);
          send(drafts.has(wanted) ? `* SEARCH ${wanted}\r\n` : "* SEARCH\r\n");
        } else send("", "BAD unexpected command");
      }
    });
  });
  const port = await new Promise<number>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const bound = server.address();
      if (bound && typeof bound === "object") resolve(bound.port);
    });
  });

  return {
    address,
    drafts,
    sent: mail.sent,
    // A new client process for every visit. It receives no fixture state or Chausar data.
    async visit(action: "read" | "append" | "remove" = "read", uid?: string) {
      const path = fileURLToPath(new URL("./imap-editor.py", import.meta.url));
      return new Promise<{ uid: string; id: string; digest: string }[]>((resolve, reject) => {
        const child = execFile("python3", ["-I", "-B", path], { timeout: 10_000 }, (error, stdout) => {
          if (error) return reject(error);
          try {
            resolve(JSON.parse(stdout));
          } catch (err) {
            reject(err);
          }
        });
        child.stdin!.end(JSON.stringify([port, address, values.password, action, uid]));
      });
    },
    loseNextAppendReply() {
      loseReply = true;
    },
    writes: () =>
      commands
        .filter((cmd) => !/^(CAPABILITY|LIST|EXAMINE|SELECT|UID FETCH|UID SEARCH|LOGOUT)\b/.test(cmd))
        .map((cmd) => cmd.replace(/ \{\d+\}$/, "")),
    async connect(app: Stage, ws: string) {
      const { connection_id: id } = (await app.call(
        "connections.start",
        {
          connector: "mail",
          config: { plain: true, poll_seconds: 5 },
          values: { ...values, imap_port: String(port) },
        },
        ws,
      )) as { connection_id: string };
      await expect.poll(() => commands.includes("EXAMINE INBOX")).toBe(true);
      return id;
    },
    receive(subject: string, id: string, body: string, root?: string) {
      inbox.set(
        inbox.size + 1,
        [
          "From: office@school.test",
          "To: " + address,
          "Subject: " + subject,
          "Message-ID: " + id,
          ...(root ? ["References: " + root, "In-Reply-To: " + root] : []),
          "Date: " + new Date().toUTCString(),
          "",
          body,
          "",
        ].join("\r\n"),
      );
    },
    async stop() {
      for (const socket of sockets) socket.destroy();
      await new Promise<void>((resolve) => server.close(() => resolve()));
      await mail.stop();
    },
  };
}
