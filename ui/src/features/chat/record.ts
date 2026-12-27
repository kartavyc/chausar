import { historyLabel } from "./history-label";
import type { Conversation, Message, Part, useCall } from "@/engine";
import { t } from "@/i18n";
import { paidWords } from "./paid-media";

/** Only identify the provider and model recorded on this reply. A default can change later. */
export function replySource(m: Message) {
  if (m.sender.kind !== "agent") return "";
  const p = m.provenance;
  return [...new Set([p?.provider, p?.model].filter(Boolean))].join(" · ");
}

function words(p: Part): string {
  switch (p.type) {
    case "imported_turn":
      return historyLabel(p.source, p.speaker) + "\n" + p.text;
    case "text":
    case "web_excerpt":
    case "note":
      return p.text;
    case "file":
      return t("Attached file: {name}", { name: p.name });
    case "question":
      return [p.text, p.answer].filter(Boolean).join("\n");
    case "plan":
      return p.steps.map((s) => (s.state === "done" ? "[x] " : "[ ] ") + s.text).join("\n");
    case "paid_media":
      return paidWords(p.media);
    case "error":
      return p.error.message;
    // The transcript omits internal reasoning, raw tool data and interactive cards.
    default:
      return "";
  }
}

const heading = (s: string) => s.replace(/\s+/g, " ").replace(/[\\`*_{}[\]()<>#!|~]/g, "\\$&");
type Name = (sender: Message["sender"]) => string;

function entry(m: Message, name: Name) {
  const body = m.parts.map(words).filter(Boolean).join("\n\n");
  if (!body) return "";
  const line = [name(m.sender), replySource(m), new Date(m.created_at).toISOString()]
    .filter(Boolean)
    .join(" · ");
  // Literal blocks prevent a message from embedding remote images or HTML in a Markdown viewer.
  const literal = body.replace(/\r\n?/g, "\n").replace(/^/gm, "    ");
  return "## " + heading(line) + "\n\n" + literal + "\n\n";
}

/** Read older pages too, stopping at the newest message that existed at the start. */
export async function downloadChat(c: Conversation, call: ReturnType<typeof useCall>, name: Name) {
  const pages: string[] = [];
  const limit = 100;
  let before: string | undefined;
  for (;;) {
    const page = await call("messages.list", { conversation_id: c.id, limit, before });
    before = page.at(-1)?.id;
    pages.push(
      page
        .reverse()
        .map((m) => entry(m, name))
        .join(""),
    );
    if (page.length < limit) break;
  }
  const title = c.title || t("Conversation");
  const file = new Blob(["# " + heading(title) + "\n\n", ...pages.reverse()], {
    type: "text/markdown;charset=utf-8",
  });
  const href = URL.createObjectURL(file);
  const stem = title
    .replace(/[^\p{L}\p{N}\p{M} -]+/gu, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 60);
  Object.assign(document.createElement("a"), { href, download: (stem || t("Conversation")) + ".md" }).click();
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
}
