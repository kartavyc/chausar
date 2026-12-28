import type { Connection } from "@/contracts";
import { t } from "@/i18n";

/** The Google services Chausar signs in to directly, each with its own sign-in and permission. */
export const googleServices = [
  { id: "gmail", name: "Gmail" },
  { id: "gcal", name: "Google Calendar" },
  { id: "sheets", name: "Google Sheets" },
] as const;
export type GoogleService = (typeof googleServices)[number]["id"];
export const isGoogle = (id: string): id is GoogleService => googleServices.some((s) => s.id === id);

const auth = "https://www.googleapis.com/auth/";

/** What Google says it granted, which can be less than was asked for: people can untick
 * permissions on its consent screen. `unknown` when nothing was recorded. */
export type Grant = "full" | "partial" | "none" | "unknown";

export function googleGrant(service: GoogleService, scopes: readonly string[]): Grant {
  if (!scopes.length) return "unknown";
  const has = (...any: string[]) => any.some((s) => scopes.includes(s));
  if (service === "gmail") return has(auth + "gmail.modify", "https://mail.google.com/") ? "full" : "none";
  if (service === "sheets") return has(auth + "spreadsheets") ? "full" : "none";
  // Calendar asks for two: one to change events, one to see calendars and busy times.
  if (has(auth + "calendar")) return "full";
  const events = has(auth + "calendar.events");
  const read = has(auth + "calendar.readonly");
  return events && read ? "full" : events || read ? "partial" : "none";
}

export type GoogleIdentity = { key: string; name: string; connections: Connection[] };

/** Accounts grouped by who signed in. A sign-in that never finished belongs to nobody yet. */
export function googleIdentities(all: readonly Connection[]) {
  const people = new Map<string, GoogleIdentity>();
  const unfinished: Connection[] = [];
  for (const c of all) {
    if (!isGoogle(c.connector) || c.state === "removed") continue;
    const email = c.account?.email?.trim().toLowerCase();
    const key = email || c.account?.id;
    if (!key) {
      unfinished.push(c);
      continue;
    }
    const person = people.get(key) ?? { key, name: c.account?.email ?? c.account!.name, connections: [] };
    person.connections.push(c);
    people.set(key, person);
  }
  return {
    identities: [...people.values()].sort((a, b) => a.name.localeCompare(b.name)),
    unfinished,
  };
}

export const grantLabel = (grant: Grant) =>
  ({
    full: t("Permission granted"),
    partial: t("Partly allowed"),
    none: t("Permission not granted"),
    unknown: t("Permission not confirmed"),
  })[grant];

/** What the owner can do about a permission that is missing or unrecorded. */
export function grantNote(service: GoogleService, grant: Grant): string | null {
  if (grant === "full") return null;
  if (grant === "unknown")
    return t("Chausar has no record of what Google allowed. Sign in again to confirm it.");
  if (service === "gmail")
    return t(
      "Google did not allow reading and sending Gmail. Sign in again and keep that permission ticked.",
    );
  if (service === "sheets")
    return t("Google did not allow spreadsheet access. Sign in again and keep that permission ticked.");
  return grant === "partial"
    ? t("Google allowed only part of Calendar access. Sign in again and keep both permissions ticked.")
    : t("Google did not allow Calendar access. Sign in again and keep both permissions ticked.");
}
