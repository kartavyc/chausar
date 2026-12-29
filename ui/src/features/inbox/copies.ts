import type { InboxMessage } from "@/contracts";
import { t } from "@/i18n";

export function copyWarning(to: string, cc: string) {
  if (!cc.trim()) return;
  const seen = new Set([to.trim().toLowerCase()]);
  for (const item of cc.split(/[,;]/)) {
    const address = item.trim().toLowerCase();
    if (!/^[^@\s<>]+@[^@\s<>]+$/.test(address)) return t("Check each Cc address.");
    if (seen.has(address)) return t("Enter each email address only once.");
    seen.add(address);
  }
}

// Only an engine-saved outgoing letter carries this review. Never use
// incoming headers or address lists from the thread for a new message.
export function savedCopies(draft: InboxMessage) {
  if (draft.direction !== "out" || draft.author !== "owner") return;
  const meta = draft.meta as {
    owner_cc?: { addresses?: unknown; mailbox_updated_at?: unknown };
    cc_review?: unknown;
  } | null;
  const cc = meta?.owner_cc;
  if (
    typeof cc?.addresses === "string" &&
    cc.addresses.trim() &&
    typeof cc.mailbox_updated_at === "number" &&
    typeof meta?.cc_review === "string" &&
    meta.cc_review
  ) {
    return { addresses: cc.addresses, mailbox_updated_at: cc.mailbox_updated_at, review: meta.cc_review };
  }
}
