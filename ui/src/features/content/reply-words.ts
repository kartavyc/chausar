import type { Message } from "@/contracts";

// Never turn a tool result, hidden reasoning, chart payload, or imported
// transcript into copy. Link destinations are omitted, even on selection.
export function replyWords(m: Message) {
  if (m.sender.kind !== "agent" || m.state !== "complete" || m.parts.some((p) => p.type === "imported_turn"))
    return "";
  const lines: string[] = [];
  let length = 0;
  for (const p of m.parts) {
    if (p.type !== "text") continue;
    length += p.text.length;
    if (length > 64_000) return "";
    let fence = "";
    for (const line of p.text.split(/\r?\n/)) {
      const mark = /^\s*(`{3,}|~{3,})/.exec(line)?.[1];
      if (mark) {
        if (!fence) fence = mark;
        else if (mark.startsWith(fence)) fence = "";
        continue;
      }
      if (fence || /^\s*(?:\||<|!\[|\[.*?\]:)/.test(line)) continue;
      const copy = line
        .replace(/^\s*(?:#{1,6}|[-*>]|\d+[.)])\s+/, "")
        .replace(/!?\[([^\][\n]+)\]\([^)]*\)/g, "$1")
        .replace(/\*\*|__|`/g, "")
        .replace(/[\u200b\u202a-\u202e\u2066-\u2069]/g, "")
        .trim();
      if (copy) lines.push(copy);
    }
  }
  return lines.join("\n");
}
