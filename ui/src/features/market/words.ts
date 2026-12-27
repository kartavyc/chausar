import type { SuggestionKind } from "@/contracts";
import type { Output } from "@/engine";
import { t } from "@/i18n";
import type { Tone } from "@/kit/status";

export type Found = Output<"market.search">;
export type Listing = Found["items"][number];
export type Detail = Output<"market.get">;
export type Installed = Output<"market.installation">;
export type Kind = Listing["kind"];
export type Health = NonNullable<Listing["installed"]>["health"];

/** A playbook's choice as a person reads it. Playbooks name their choices in code (`by_days`,
 * `cgst_sgst`); the questions mention those names, so the words stay close to them. */
export function optionLabel(o: string): string {
  switch (o) {
    case "full":
      return t("Full month");
    case "by_days":
      return t("By days");
    case "none":
      return t("None");
    case "igst":
      return "IGST";
    case "cgst_sgst":
      return t("CGST and SGST");
    case "monday":
      return t("Monday");
    case "tuesday":
      return t("Tuesday");
    case "wednesday":
      return t("Wednesday");
    case "thursday":
      return t("Thursday");
    case "friday":
      return t("Friday");
    case "saturday":
      return t("Saturday");
    case "sunday":
      return t("Sunday");
  }
  const words = o.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The kinds in the order people look for them. */
export const kinds: Kind[] = [
  "playbook",
  "agent",
  "skill",
  "workflow",
  "dashboard",
  "mcp",
  "connection",
  "creative",
];

export function kindName(k: Kind | string): string {
  switch (k) {
    case "playbook":
      return t("Business playbook");
    case "agent":
      return t("Agent");
    case "skill":
      return t("Skill");
    case "workflow":
      return t("Workflow");
    case "dashboard":
      return t("Dashboard");
    case "mcp":
      return t("Tool server");
    case "connection":
      return t("Connection");
    case "creative":
      return t("Creative tool");
    default:
      return k;
  }
}

export function kindPlural(k: Kind | string): string {
  switch (k) {
    case "playbook":
      return t("Business playbooks");
    case "agent":
      return t("Agents");
    case "skill":
      return t("Skills");
    case "workflow":
      return t("Workflows");
    case "dashboard":
      return t("Dashboards");
    case "mcp":
      return t("Tool servers");
    case "connection":
      return t("Connections");
    case "creative":
      return t("Creative tools");
    default:
      return k;
  }
}

export function healthTone(h: Health): Tone {
  return h.state === "working" ? "done" : h.state === "needs_you" ? "needs" : "trouble";
}

export function healthWord(h: Health): string {
  return h.state === "working" ? t("Working") : h.state === "needs_you" ? t("Needs you") : t("Broken");
}

/** Who made it, in plain words, never hiding that it is unknown. */
export function madeBy(x: Pick<Listing, "identity" | "publisher">): string {
  switch (x.identity.kind) {
    case "built_in":
      return t("Comes with Chausar");
    case "signed":
      return t("By {name}, signature checked", { name: x.publisher.name });
    case "broken":
      return t("Signature does not match its files");
    default:
      return t("Unknown publisher: not signed");
  }
}

/** Parse the panel id `kind/id@source`. */
export function parseRef(ref: string): { kind: Kind; id: string; source?: string } {
  const [left, source] = ref.split("@");
  const [kind, ...rest] = (left ?? "").split("/");
  return { kind: kind as Kind, id: rest.join("/"), source: source || undefined };
}

/** Unlike an ordinary marketplace link, a suggestion cannot follow an update or
 * silently resolve a same-named package from an added source. */
export function parseSuggestion(reference: string) {
  const m = /^(skill|workflow|dashboard|mcp)\/([a-z0-9-]+)@chausar~([a-f0-9]{64})$/.exec(reference);
  if (!m) return null;
  return { kind: m[1] as SuggestionKind, id: m[2]!, source: "chausar", content: m[3]! };
}
export function sameSuggestion(s: NonNullable<ReturnType<typeof parseSuggestion>>, d: Detail) {
  return (
    d.kind === s.kind &&
    d.id === s.id &&
    d.source.id === s.source &&
    d.source.kind === "chausar" &&
    d.identity.kind === "built_in" &&
    d.publisher.id === "chausar" &&
    d.install_via === "market" &&
    d.content === s.content
  );
}
