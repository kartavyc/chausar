/** The limits form as typed, and what saving it would change. An emptied limit means no limit. */
import type { LimitsSave, OutreachSettings } from "@/contracts";

const numbers = [
  "daily",
  "domain_daily",
  "recipient_daily",
  "gap_days",
  "undo_minutes",
  "approval_hours",
] as const;
const optional = ["daily", "domain_daily", "recipient_daily"] as const;
const times = ["quiet_from", "quiet_to"] as const;
export type Draft = Record<(typeof numbers)[number] | (typeof times)[number], string>;

const isOptional = (k: keyof Draft) => (optional as readonly string[]).includes(k);
const isTime = (k: keyof Draft) => (times as readonly string[]).includes(k);

export const draftOf = (s: OutreachSettings): Draft =>
  Object.fromEntries([...numbers, ...times].map((k) => [k, String(s[k] ?? "")])) as Draft;

export function wrong(k: keyof Draft, v: string): boolean {
  if (isTime(k)) return v.trim() === "";
  return v.trim() === "" ? !isOptional(k) : !/^\d{1,6}$/.test(v.trim());
}

/** Only what differs, or `null` when nothing does. */
export function changes(now: OutreachSettings, d: Draft): LimitsSave | null {
  const before = draftOf(now);
  const out: LimitsSave = {};
  const clear: string[] = [];
  for (const k of numbers) {
    const v = d[k].trim();
    if (v === before[k]) continue;
    if (v === "") clear.push(k);
    else out[k] = Number(v);
  }
  for (const k of times) if (d[k] !== before[k]) out[k] = d[k];
  if (clear.length) out.clear = clear;
  return Object.keys(out).length ? out : null;
}
