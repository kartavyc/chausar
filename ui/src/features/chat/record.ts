import { EngineError, type Conversation, type Message, type useCall } from "@/engine";
import { t } from "@/i18n";
import { recordReply, recordSection, recordTitle, type RecordNames } from "./record-markdown";

/** Only identify the provider and model recorded on this reply. A default can change later. */
export function replySource(m: Message) {
  if (m.sender.kind !== "agent") return "";
  const p = m.provenance;
  return [...new Set([p?.provider, p?.model].filter(Boolean))].join(" · ");
}

const pageSize = 100;
const maxMessages = 20_000;
const maxBytes = 16 * 1024 * 1024;

type Chat = Pick<Conversation, "id" | "workspace_id" | "title">;
type Call = ReturnType<typeof useCall>;

function tooLong(): never {
  throw new EngineError({
    code: "budget_exceeded",
    message: t("This conversation is too long to download."),
  });
}

function changed(): never {
  throw new EngineError({
    code: "conflict",
    message: t("The conversation changed. Open it again to download it."),
  });
}

export function recordFilename(title: string) {
  const safe = title
    .normalize("NFC")
    .replace(/[^\p{L}\p{M}\p{N}-]+/gu, " ")
    .trim();
  const stem = [...safe].slice(0, 60).join("").trimEnd();
  return (stem || t("Conversation")) + ".md";
}

/** Read newest first and page backwards from the opening page's cursor. */
export async function downloadChat(chat: Chat, call: Call, names: RecordNames, signal: AbortSignal) {
  const title = recordTitle(chat.title);
  const encoder = new TextEncoder();
  let bytes = encoder.encode(title).length;
  const sections: NonNullable<ReturnType<typeof recordSection>>[] = [];
  const byId = new Map<string, (typeof sections)[number]>();
  let before: string | undefined;
  let previousSeq = Infinity;
  let count = 0;
  signal.throwIfAborted();
  for (;;) {
    const page = await call("messages.list", { conversation_id: chat.id, limit: pageSize, before }, signal);
    signal.throwIfAborted();
    count += page.length;
    if (count > maxMessages) tooLong();
    for (const m of page) {
      if (m.workspace_id !== chat.workspace_id || m.conversation_id !== chat.id || !(m.seq < previousSeq))
        changed();
      previousSeq = m.seq;
      const section = recordSection(m, names, replySource(m));
      if (!section) continue;
      bytes += encoder.encode(section.heading).length + encoder.encode(section.body).length;
      if (bytes > maxBytes) tooLong();
      sections.push(section);
      byId.set(m.id, section);
    }
    if (page.length < pageSize) break;
    before = page.at(-1)!.id;
  }
  const chunks = [title];
  for (const section of sections.reverse()) {
    chunks.push(section.heading);
    const parent = section.replyTo ? byId.get(section.replyTo) : undefined;
    if (parent && parent.seq < section.seq) {
      const reply = recordReply(parent.label);
      bytes += encoder.encode(reply).length;
      if (bytes > maxBytes) tooLong();
      chunks.push(reply);
    }
    chunks.push(section.body);
  }

  // A conversation read rechecks its current audience and effective agent grant. Check the
  // message operation as well before handing any of the buffered pages to the desktop.
  const latest = await call("conversations.get", { id: chat.id }, signal);
  signal.throwIfAborted();
  if (latest.id !== chat.id || latest.workspace_id !== chat.workspace_id) changed();
  if (latest.agent_access === "view" || latest.agent_access === "none") {
    throw new EngineError({
      code: "denied",
      message: t("You no longer have access to download this conversation."),
    });
  }
  const lastPage = await call("messages.list", { conversation_id: chat.id, limit: 1 }, signal);
  signal.throwIfAborted();
  if (
    (count && !lastPage.length) ||
    lastPage.some((m) => m.workspace_id !== chat.workspace_id || m.conversation_id !== chat.id)
  )
    changed();
  const file = new Blob(chunks, { type: "text/markdown;charset=utf-8" });
  const href = URL.createObjectURL(file);
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
  Object.assign(document.createElement("a"), { href, download: recordFilename(chat.title) }).click();
}
