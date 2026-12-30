/**
 * A mailbox on this computer that speaks just enough IMAP and SMTP for the mail connector: it
 * signs in, lists its folders, hands over what is in INBOX and keeps everything sent to it. Nothing
 * leaves the machine. Connect it with `plain: true`, which the connector allows only to this computer.
 */
import { type Server, type Socket, createServer } from "node:net";

export type Sent = { from: string; to: string[]; data: string };

export type StandInMail = {
  smtp: number;
  imap: number;
  /** Everything sent through it, in order. */
  sent: Sent[];
  /** Put a message in INBOX, as if someone wrote. */
  receive(raw: string): void;
  /** What the connection form takes, for one address on it. */
  values(address: string): Record<string, string>;
  stop(): Promise<void>;
};

const PASSWORD = "stand-in-app-password";

function lines(open: Set<Socket>, s: Socket, on: (line: string) => void) {
  open.add(s);
  s.on("close", () => open.delete(s));
  let buf = "";
  s.on("data", (d) => {
    buf += d.toString("utf8");
    let i: number;
    while ((i = buf.indexOf("\r\n")) >= 0) {
      const line = buf.slice(0, i);
      buf = buf.slice(i + 2);
      on(line);
    }
  });
  s.on("error", () => {});
}

export function smtpSink(
  open: Set<Socket>,
  password: string,
  afterData?: Promise<"confirm" | "disconnect">,
  refuseRecipient = false,
) {
  const sent: Sent[] = [];
  const smtp = createServer((s) => {
    s.write("220 stand-in ESMTP\r\n");
    let from = "";
    let to: string[] = [];
    let data: string[] | null = null;
    lines(open, s, (line) => {
      if (data) {
        if (line === ".") {
          sent.push({ from, to, data: data.map((l) => (l.startsWith("..") ? l.slice(1) : l)).join("\r\n") });
          data = null;
          from = "";
          to = [];
          // The mailbox has kept the message even if its final reply never reaches the sender.
          if (afterData)
            void afterData.then((reply) => {
              if (reply === "disconnect") s.destroy();
              else s.write("250 kept\r\n");
            });
          else s.write("250 kept\r\n");
        } else data.push(line);
        return;
      }
      const cmd = line.toUpperCase();
      if (cmd.startsWith("EHLO") || cmd.startsWith("HELO")) s.write("250-stand-in\r\n250 AUTH PLAIN\r\n");
      else if (cmd.startsWith("AUTH PLAIN")) {
        const t = Buffer.from(line.slice(11).trim(), "base64").toString("utf8").split("\0");
        s.write(t[2] === password ? "235 ok\r\n" : "535 refused\r\n");
      } else if (cmd.startsWith("MAIL FROM:")) {
        from = line.slice(10).replace(/[<>]/g, "").trim();
        s.write("250 ok\r\n");
      } else if (cmd.startsWith("RCPT TO:")) {
        if (refuseRecipient) {
          s.write("550 No such recipient\r\n");
          return;
        }
        to.push(line.slice(8).replace(/[<>]/g, "").trim());
        s.write("250 ok\r\n");
      } else if (cmd === "DATA") {
        data = [];
        s.write("354 go on\r\n");
      } else if (cmd === "QUIT") {
        s.write("221 bye\r\n");
        s.end();
      } else s.write("250 ok\r\n");
    });
  });
  return { smtp, sent };
}

export async function standInMail(
  afterData?: Promise<"confirm" | "disconnect">,
  refuseRecipient = false,
): Promise<StandInMail> {
  const open = new Set<Socket>();
  const { smtp, sent } = smtpSink(open, PASSWORD, afterData, refuseRecipient);
  const inbox: { raw: string; received: string }[] = [];
  const imap = createServer((s) => {
    s.write("* OK stand-in ready\r\n");
    let folder = "INBOX";
    lines(open, s, (line) => {
      const at = line.indexOf(" ");
      const tag = line.slice(0, at);
      const cmd = line.slice(at + 1);
      let out = "";
      if (cmd.startsWith("LOGIN")) {
        if (!cmd.includes(`"${PASSWORD}"`)) {
          s.write(`${tag} NO [AUTHENTICATIONFAILED] refused\r\n`);
          return;
        }
      } else if (cmd.startsWith("LIST"))
        out += '* LIST (\\HasNoChildren) "/" INBOX\r\n* LIST (\\HasNoChildren \\Sent) "/" "Sent"\r\n';
      else if (cmd.startsWith("EXAMINE ") || cmd.startsWith("SELECT ")) {
        folder = cmd.split(" ").slice(1).join(" ").replace(/"/g, "");
        const n = folder === "INBOX" ? inbox.length : 0;
        out += `* ${n} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT ${n + 1}] ok\r\n`;
      } else if (cmd.startsWith("UID SEARCH")) {
        const id = cmd.split(" ").pop()?.replace(/"/g, "") ?? "";
        const hit = folder !== "INBOX" && sent.some((m) => m.data.includes(id));
        out += hit ? "* SEARCH 1\r\n" : "* SEARCH\r\n";
      } else if (cmd.startsWith("UID FETCH ")) {
        const wanted = (cmd.split(" ")[2] ?? "1").split(",").flatMap((part) => {
          const [a, b = a] = part.split(":");
          const last = b === "*" ? inbox.length : Number(b);
          return inbox.map((_, i) => i + 1).filter((uid) => uid >= Number(a) && uid <= last);
        });
        for (const uid of wanted) {
          const { raw: m, received } = inbox[uid - 1]!;
          if (cmd.includes("RFC822.SIZE"))
            out += `* ${uid} FETCH (UID ${uid} RFC822.SIZE ${Buffer.byteLength(m)})\r\n`;
          else
            out += `* ${uid} FETCH (UID ${uid} INTERNALDATE "${received}" BODY[] {${Buffer.byteLength(m)}}\r\n${m})\r\n`;
        }
      }
      s.write(`${out}${tag} OK done\r\n`);
      if (cmd === "LOGOUT") s.end();
    });
  });
  const listen = (srv: Server) =>
    new Promise<number>((r) =>
      srv.listen(0, "127.0.0.1", () => {
        const a = srv.address();
        r(typeof a === "object" && a ? a.port : 0);
      }),
    );
  const [sp, ip] = [await listen(smtp), await listen(imap)];
  return {
    smtp: sp,
    imap: ip,
    sent,
    receive: (raw) => {
      const received = new Date()
        .toUTCString()
        .slice(5)
        .replace(/^(\d{2}) (\w{3}) (\d{4}) /, "$1-$2-$3 ")
        .replace("GMT", "+0000");
      inbox.push({ raw: raw.replace(/\r?\n/g, "\r\n"), received });
    },
    values: (address) => ({
      address,
      imap_host: "127.0.0.1",
      imap_port: String(ip),
      smtp_host: "127.0.0.1",
      smtp_port: String(sp),
      password: PASSWORD,
    }),
    async stop() {
      for (const s of open) s.destroy();
      for (const srv of [smtp, imap]) await new Promise<void>((r) => srv.close(() => r()));
    },
  };
}
