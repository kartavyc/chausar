/**
 * Who had a hand in a version, a run or a routine, in words. An agent is always named as an agent,
 * and never with a name that could be read as the owner or as Chausar.
 */
import type { WorkflowHand } from "@/contracts";
import { t, tn } from "@/i18n";

type Lookup = { agent: (id: string) => string | undefined };

/** Words that stand for the owner or for Chausar, in English and Hindi. */
const TAKEN = new Set([
  "you",
  "your",
  "yours",
  "yourself",
  "me",
  "myself",
  "i",
  "owner",
  "chausar",
  "system",
  "admin",
  "administrator",
  "आप",
  "आपने",
  "मैं",
  "मालिक",
  "सिस्टम",
  "चौसर",
]);

/** An agent's name as it may be shown, or nothing when it could be mistaken for the owner or Chausar. */
export function fairName(name: string | undefined): string | undefined {
  const plain = name
    ?.normalize("NFKC")
    .replace(/[\p{C}\p{Z}]+/gu, " ")
    .trim();
  if (!plain) return undefined;
  const words = plain.toLowerCase().split(/[^\p{L}\p{M}\p{N}]+/u);
  if (words.some((w) => TAKEN.has(w))) return undefined;
  return plain.length > 40 ? `${plain.slice(0, 39).trim()}…` : plain;
}

/** One person or agent, in words. */
export function whoOf(who: string, names: Lookup): string {
  const [kind, id = ""] = who.split(/:(.*)/s);
  switch (kind) {
    case "agent": {
      const name = fairName(names.agent(id));
      return name ? t("{name}, an agent", { name }) : t("an agent");
    }
    case "person":
      return t("another person");
    case "import":
      return t("an imported file");
    case "playbook":
      return t("a playbook");
    case "workflow":
      return t("another workflow");
    default:
      return t("someone not known");
  }
}

/** Agents first, by name where a name may be shown, then everyone else. */
function listOf(hands: WorkflowHand[], names: Lookup): string {
  const agents = [...new Set(hands.filter((h) => h.who.startsWith("agent:")).map((h) => h.who))];
  const named = agents.map((who) => fairName(names.agent(who.slice(6)))).filter((n): n is string => !!n);
  const [a = "", b = ""] = named;
  const ofAgents = !agents.length
    ? []
    : agents.length === 1
      ? [named.length ? t("{name}, an agent", { name: a }) : t("an agent")]
      : named.length === agents.length && agents.length === 2
        ? [t("{a} and {b}, agents", { a, b })]
        : named.length
          ? [tn(agents.length - 1, "{a} and one other agent", "{a} and {n} other agents", { a })]
          : [t("{n} agents", { n: agents.length })];
  const rest = [...new Set(hands.filter((h) => !h.who.startsWith("agent:")).map((h) => whoOf(h.who, names)))];
  const all = [...ofAgents, ...rest];
  return all.length === 1
    ? (all[0] ?? "")
    : t("{a} and {b}", { a: all.slice(0, -1).join(", "), b: all.at(-1) ?? "" });
}

/** A list that did not come is somebody not known, never the owner. */
const known = (hands: WorkflowHand[] | undefined): WorkflowHand[] =>
  hands ?? [{ who: "unknown", part: "wrote", autonomy: "suggest" }];

/** Whether someone other than the owner wrote or changed what it does. */
export const notOwners = (hands: WorkflowHand[] | undefined) => known(hands).some((h) => h.part === "wrote");

/** Who wrote, changed, fed or started it, in one or two short sentences. */
export function handsLine(given: WorkflowHand[] | undefined, names: Lookup): string {
  const hands = known(given);
  if (!hands.length) return t("Written by you");
  const of = (part: WorkflowHand["part"]) => hands.filter((h) => h.part === part);
  const out: string[] = [];
  if (of("wrote").length) out.push(t("Changed by {who}", { who: listOf(of("wrote"), names) }));
  if (of("gave").length) out.push(t("With words from {who}", { who: listOf(of("gave"), names) }));
  if (of("started").length) out.push(t("Started by {who}", { who: listOf(of("started"), names) }));
  return sentences(out);
}

/** Short sentences one after another, each ended as the reader's language ends one. */
export const sentences = (parts: (string | undefined | null | false)[]): string =>
  parts
    .filter((p): p is string => !!p)
    .reduce((a, b) => (a ? t("{a}. {b}", { a: a.replace(/[.।]$/, ""), b }) : b), "");
