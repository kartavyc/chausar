import type { Message } from "@/engine";
import { cleanName } from "@/features/agents/names";
import { t } from "@/i18n";

// Only the engine can associate a receipt label with a visible message. Older
// files may have kept an opaque writer key after losing the name for good.
export function messageAuthor(m: Message, current: (sender: Message["sender"]) => string) {
  if (m.sender.kind !== "person" || !m.sender.device_id.startsWith("author_")) return current(m.sender);
  const author = m.historical_author;
  const name = cleanName(author?.name);
  return author && name && Number.isSafeInteger(author.number) && author.number > 0
    ? t("Earlier writer {n} · {name}", { n: author.number, name })
    : t("Earlier writer · name unavailable");
}
