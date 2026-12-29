import { EngineError, type Conversation, type Message, type useCall } from "@/engine";
import { t } from "@/i18n";
import { recordPassage, recordReply, recordSection, recordTitle, type RecordNames } from "./record-markdown";
import { readLinkedRecordCards, type RecordCardAccess } from "./record-linked-cards";

/** Leave out raw IDs when an account is gone or unavailable to this reader. */
export function replyLabels(accounts: readonly { id: string; name: string }[]) {
  return new Map(accounts.filter((p) => p.id !== p.name).map((p) => [p.id, p.name]));
}

/** Only identify the provider and model recorded on this reply. A default can change later. */
export function replySource(m: Message, labels?: ReadonlyMap<string, string>) {
  if (m.sender.kind !== "agent") return "";
  const p = m.provenance;
  const provider = labels ? labels.get(p?.provider ?? "") : p?.provider;
  return [...new Set([provider, p?.model].filter(Boolean))].join(" · ");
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

/** Verify a fixed prefix of the transcript. New posts may arrive between page reads. */
export async function downloadChat(
  chat: Chat,
  call: Call,
  names: RecordNames,
  signal: AbortSignal,
  labels: ReadonlyMap<string, string> = new Map(),
  cardAccess: RecordCardAccess = {},
) {
  const title = recordTitle(chat.title);
  const readCards =
    cardAccess.tasks || cardAccess.products ? readLinkedRecordCards(call, signal, cardAccess) : undefined;
  const encoder = new TextEncoder();
  let bytes = encoder.encode(title).length;
  const sections: NonNullable<ReturnType<typeof recordSection>>[] = [];
  const byId = new Map<string, (typeof sections)[number]>();
  const pending = new Map<string, (typeof sections)[number]["passages"]>();
  let before: string | undefined;
  let previousSeq = Infinity;
  let count = 0;
  signal.throwIfAborted();
  const start = await call("messages.record_revision", { conversation_id: chat.id }, signal);
  signal.throwIfAborted();
  for (;;) {
    const page = await call("messages.list", { conversation_id: chat.id, limit: pageSize, before }, signal);
    signal.throwIfAborted();
    for (const m of page) {
      if (m.workspace_id !== chat.workspace_id || m.conversation_id !== chat.id || !(m.seq < previousSeq))
        changed();
      previousSeq = m.seq;
      if (m.seq > start.through) continue;
      if (++count > maxMessages) tooLong();
      for (const passage of pending.get(m.id) ?? []) {
        passage.text = recordPassage(m, passage.quote);
        bytes += encoder.encode(passage.text).length;
        if (bytes > maxBytes) tooLong();
      }
      pending.delete(m.id);
      const cards = await readCards?.(m);
      signal.throwIfAborted();
      const section = recordSection(m, names, replySource(m, labels), cards);
      if (!section) continue;
      for (const passage of section.passages) {
        bytes += encoder.encode(passage.comment).length;
        const key = passage.quote.message_id;
        const list = pending.get(key) ?? [];
        list.push(passage);
        pending.set(key, list);
      }
      bytes += encoder.encode(section.heading).length + encoder.encode(section.body).length;
      if (bytes > maxBytes) tooLong();
      sections.push(section);
      byId.set(m.id, section);
    }
    if (page.length < pageSize) break;
    before = page.at(-1)!.id;
  }
  if (count !== start.count) changed();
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
    for (const passage of section.passages) {
      const label = passage.text ? t("Quoted passages") : t("Original passage unavailable");
      const line = `**${label}**\n\n`;
      bytes += encoder.encode(line).length;
      if (bytes > maxBytes) tooLong();
      chunks.push(line, passage.text, passage.comment);
    }
    chunks.push(section.body);
  }

  // A conversation read rechecks its current audience and effective agent grant. Check the
  // message operation as well before handing any of the buffered pages to the desktop.
  const latest = await call("conversations.get", { id: chat.id }, signal);
  signal.throwIfAborted();
  if (latest.id !== chat.id || latest.workspace_id !== chat.workspace_id || latest.title !== chat.title)
    changed();
  if (latest.agent_access === "view" || latest.agent_access === "none") {
    throw new EngineError({
      code: "denied",
      message: t("You no longer have access to download this conversation."),
    });
  }
  const end = await call(
    "messages.record_revision",
    { conversation_id: chat.id, through: start.through },
    signal,
  );
  signal.throwIfAborted();
  if (end.revision !== start.revision || end.count !== count || end.through !== start.through) changed();
  const file = new Blob(chunks, { type: "text/markdown;charset=utf-8" });
  const href = URL.createObjectURL(file);
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
  Object.assign(document.createElement("a"), { href, download: recordFilename(chat.title) }).click();
}
