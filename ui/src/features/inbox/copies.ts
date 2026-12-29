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
    if (seen.size > 50) return t("Use at most 50 addresses, including To.");
  }
}

// Only an engine-saved outgoing letter carries this review. Never use
// incoming headers or address lists from the thread for a new message.
export function savedCopies(draft: InboxMessage) {
  if (draft.direction !== "out" || draft.author !== "owner") return;
  const meta = draft.meta as {
    owner_cc?: { addresses?: unknown; mailbox_updated_at?: unknown; reply_source?: unknown };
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
    return {
      addresses: cc.addresses,
      mailbox_updated_at: cc.mailbox_updated_at,
      ...(typeof cc.reply_source === "string" && { reply_source: cc.reply_source }),
      review: meta.cc_review,
    };
  }
}

// Only the addresses inserted by the toggle belong to it. An address already
// typed by the owner (including a different spelling of its case) stays put.
export type ReplyCc = { value: string; added: string[]; source: string; updated: number };
type Source = { source: string; mailbox_updated_at: number };

const entries = (value: string) => value.split(/[,;]/).map((part) => part.trim());
const lower = (address: string) => address.toLowerCase();

export function editCc(previous: ReplyCc | undefined, value: string, offer: Source): ReplyCc | undefined {
  if (!value) return;
  const present = new Set(entries(value).map(lower));
  const added = previous?.added.filter((address) => present.has(lower(address))) ?? [];
  return { value, added, source: offer.source, updated: offer.mailbox_updated_at };
}

export function typedOnly(cc: ReplyCc) {
  if (!cc.added.length) return cc.value;
  const added = new Set(cc.added.map(lower));
  return entries(cc.value)
    .filter((address) => !added.delete(lower(address)))
    .join(", ");
}

export function replyAll(cc: ReplyCc | undefined, candidates: string[]) {
  const value = cc?.value ?? "";
  const present = new Set(entries(value).map(lower));
  const missing = candidates.filter((address) => !present.has(lower(address)));
  const on = candidates.length > 0 && missing.length === 0;
  return {
    on,
    toggle(offer: Source): ReplyCc | undefined {
      if (on && cc) return editCc(undefined, typedOnly(cc), offer);
      const added = [...(cc?.added ?? []), ...missing];
      return {
        value: [value, ...missing].filter(Boolean).join(", "),
        added,
        source: offer.source,
        updated: offer.mailbox_updated_at,
      };
    },
  };
}
