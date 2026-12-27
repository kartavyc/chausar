import type { SequenceState, StepState, ReplyKind, OutreachRecipient } from "@/contracts";
import { CircleSlash, Clock } from "lucide-react";
import { t } from "@/i18n";
import { type StateWords, nice } from "@/kit";

/** Everything outreach announces. Its screens follow all of it, so a stop shows wherever it matters. */
export const TOPICS = [
  "outreach",
  "outreach_sequences",
  "outreach_steps",
  "outreach_replies",
  "consent",
  "suppression",
];

export const SEQUENCE = {
  needs_approval: ["needs", "Read and approve"],
  active: ["quiet", "Scheduled", Clock],
  paused: ["quiet", "Paused"],
  attention: ["needs", "Needs you"],
  finished: ["done", "All sent"],
  replied: ["done", "They answered"],
  stopped: ["quiet", "Stopped", CircleSlash],
  bounced: ["trouble", "Came back"],
} satisfies Record<SequenceState, StateWords[string]>;

export const STEP = {
  draft: ["quiet", "Not approved yet"],
  approved: ["quiet", "Approved", Clock],
  sending: ["working", "Sending"],
  sent: ["done", "Sent"],
  uncertain: ["needs", "Please check"],
  skipped: ["quiet", "Left out", CircleSlash],
  cancelled: ["quiet", "Not sent", CircleSlash],
  bounced: ["trouble", "Came back"],
} satisfies Record<StepState, StateWords[string]>;

export const REPLY: Record<ReplyKind, string> = {
  reply: "They answered",
  stop: "Asked us to stop",
  complaint: "Complained",
  bounce: "Came back undelivered",
  auto: "Automatic answer",
};

/** A name when there is one. The address always stands beside it, because that is where it goes. */
export const nameOf = (r: OutreachRecipient) => r.name?.trim() || r.address;

/** Chat accounts are kept as `telegram:702`; a person reads "702 (Telegram)". */
export function addressOf(value: string): string {
  const chat = /^([a-z][a-z0-9_]*):(.+)$/.exec(value);
  return chat?.[1] && chat[2] ? `${chat[2]} (${nice(chat[1])})` : value;
}

/** What a yes or a no is about. `messages` and `*` are refusals of everything. */
export const purposeOf = (purpose: string) =>
  purpose === "*" ? t("Any contact") : purpose === "messages" ? t("All messages") : nice(purpose);

/** Where consent was given. A message in the inbox is recorded by its id, which says nothing to a person. */
export const sourceOf = (source: string) =>
  source.startsWith("inbox:") ? t("A message in the inbox") : nice(source);
