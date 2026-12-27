import type { Effect } from "@/contracts";
import { t } from "@/i18n";

/** What an agent may do with a tool, in the words the approval rules use. */
export function effectWords(e: Effect): string {
  switch (e) {
    case "read":
    case "fetch":
      return t("Reads, without asking");
    case "write":
      return t("Changes Chausar's own records");
    case "act":
      return t("Runs on this computer");
    case "delete":
      return t("Removes something, asks first");
    case "send":
      return t("Sends or changes something outside, asks first");
    case "publish":
      return t("Makes something public, asks first");
    case "spend":
      return t("Spends money, asks first");
    default:
      return t("Changes settings, asks first");
  }
}

/** The services most people already use, first: mail, calendar, WhatsApp, sheets, payments. The
 * rest keep the engine's order after them. */
const familiar = [
  "gmail",
  "outlook",
  "email",
  "gcal",
  "google_calendar",
  "outlook_calendar",
  "whatsapp",
  "whatsapp_device",
  "sheets",
  "google_sheets",
  "razorpay",
  "stripe",
  "instagram",
  "facebook_page",
  "telegram",
];
export function familiarFirst<T extends { id: string }>(list: T[]): T[] {
  const rank = (c: T) => {
    const i = familiar.indexOf(c.id);
    return i < 0 ? familiar.length : i;
  };
  return list
    .map((c, i) => [c, i] as const)
    .sort((a, b) => rank(a[0]) - rank(b[0]) || a[1] - b[1])
    .map(([c]) => c);
}
