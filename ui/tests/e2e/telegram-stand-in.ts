import { createServer } from "node:http";
import { closeLocal, listenLocal } from "./loopback";

/** Local loopback Telegram Bot API stand-in supporting both direct and group chats dynamically. */
export async function telegramStandIn(voice?: Buffer) {
  const updates: { update_id: number; message: Record<string, unknown> }[] = [];
  const sent: unknown[] = [];
  let downloads = 0;
  let nextId = 0;
  const server = createServer((req, res) => {
    let body = "";
    req.on("data", (chunk: Buffer) => (body += chunk.toString("utf8")));
    req.on("end", () => {
      const method = (req.url ?? "").split("/").pop() ?? "";
      const ok = (result: unknown) => {
        res.setHeader("content-type", "application/json");
        res.end(JSON.stringify({ ok: true, result }));
      };
      const input = body ? (JSON.parse(body) as { offset?: number }) : {};
      if (method === "getMe")
        return ok({ id: 42, is_bot: true, first_name: "Studio bot", username: "studio_bot" });
      if (method === "getUpdates") return ok(updates.filter((u) => u.update_id >= (input.offset ?? 0)));
      if (voice && method === "getFile" && "file_id" in input && input.file_id === "sample") {
        return ok({ file_path: "voice/sample.oga", file_size: voice.length });
      }
      if (voice && req.method === "GET" && req.url === "/file/bot123:fictional/voice/sample.oga") {
        downloads++;
        res.setHeader("content-type", "audio/ogg");
        return res.end(voice);
      }
      if (method === "sendMessage") {
        sent.push(input);
        return ok({ message_id: 9000 + sent.length, chat: { id: 1 }, date: Math.floor(Date.now() / 1000) });
      }
      ok(true);
    });
  });
  const port = await listenLocal(server, 0);
  return {
    url: `http://127.0.0.1:${port}`,
    sent,
    get downloads() {
      return downloads;
    },
    pushVoice() {
      if (!voice) throw new Error("No voice sample");
      const id = ++nextId;
      updates.push({
        update_id: id,
        message: {
          message_id: id,
          date: Math.floor(Date.now() / 1000),
          chat: { id: 8, type: "private" },
          from: { id: 8, first_name: "Asha" },
          voice: {
            file_id: "sample",
            file_unique_id: "sample-one",
            file_size: voice.length,
            duration: 5,
            mime_type: "audio/ogg",
          },
        },
      });
    },
    push(entry: {
      chat: number;
      from: number;
      name: string;
      text: string;
      group?: boolean;
      title?: string;
      replyTo?: number;
    }) {
      const id = ++nextId;
      updates.push({
        update_id: id,
        message: {
          message_id: id,
          date: Math.floor(Date.now() / 1000),
          text: entry.text,
          reply_to_message: updates.find((u) => u.update_id === entry.replyTo)?.message,
          chat: entry.group
            ? { id: entry.chat, type: "group", title: entry.title ?? "Neighbours" }
            : { id: entry.chat, type: "private" },
          from: { id: entry.from, first_name: entry.name },
        },
      });
      return id;
    },
    stop: () => closeLocal(server),
  };
}
