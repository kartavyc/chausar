/**
 * An agent's name is chosen by whoever made the agent, perhaps another agent. Shown as it is, it
 * could pass for the owner ("You"), for Chausar itself, or hide what follows it with line breaks and
 * right-to-left marks. Every screen shows it through here.
 */
import type { Agent } from "@/contracts";
import { t } from "@/i18n";

/** Longer than any real name; past it a name is pushing everything else out of sight. */
const LONGEST = 40;

/** Text someone else wrote, on one line and reading in the order it is written. */
export function cleanText(text: string | null | undefined): string {
  return (
    (text ?? "")
      // Direction marks, embeddings, overrides and isolates; zero-width and joining marks that hide.
      .replace(/[\u061c\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff\u180e\u115f\u1160\u3164\uffa0]/g, "")
      // oxlint-disable-next-line no-control-regex
      .replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g, " ")
      .replace(/\s+/g, " ")
      .trim()
  );
}

/**
 * The name with nothing that changes how the text around it reads: no line breaks, no direction
 * marks or overrides, no invisible characters, no control codes, and not too long.
 */
export function cleanName(name: string | null | undefined): string {
  const chars = [...new Intl.Segmenter().segment(cleanText(name))].map((s) => s.segment);
  if (chars.length <= LONGEST) return chars.join("");
  return `${chars
    .slice(0, LONGEST - 1)
    .join("")
    .trimEnd()}\u2026`;
}

/** Letters that look like Latin ones in other scripts, enough to tell "Сhausar" from "Chausar". */
const lookalike: Record<string, string> = {
  а: "a",
  в: "b",
  е: "e",
  к: "k",
  м: "m",
  н: "h",
  о: "o",
  р: "p",
  с: "c",
  т: "t",
  у: "y",
  х: "x",
  і: "i",
  ј: "j",
  ѕ: "s",
  ԁ: "d",
  ӏ: "l",
  ο: "o",
  α: "a",
  ν: "v",
  υ: "u",
  ι: "i",
  κ: "k",
  ρ: "p",
  τ: "t",
  χ: "x",
  ε: "e",
  ս: "u",
  օ: "o",
  "0": "o",
  "1": "l",
  "3": "e",
  "5": "s",
  "|": "l",
};
/** What a name looks like at a glance: one case, no spaces or marks, look-alike letters made Latin. */
export function skeleton(name: string): string {
  return [...name.normalize("NFKC").toLocaleLowerCase()]
    .map((c) => lookalike[c] ?? c)
    .join("")
    .normalize("NFKD")
    .replace(/[\p{M}\p{P}\p{S}\p{Z}\s]/gu, "");
}

/** Who else appears on these screens: the owner, Chausar itself, and the words for the rest. */
function taken(): Set<string> {
  return new Set(
    [
      "Chausar",
      "चौसर",
      "You",
      "Me",
      "Owner",
      "System",
      t("You"),
      t("An agent"),
      t("A workflow"),
      t("Someone on another device"),
      "आप",
      "मैं",
      "मालिक",
    ].map(skeleton),
  );
}

/** A name that could be taken for the owner or for Chausar itself, unless it is Chausar's own lead. */
export function passesFor(name: string, lead = false): boolean {
  const s = skeleton(name);
  return !s || (taken().has(s) && !(lead && name === "Chausar"));
}

/**
 * The name to show. One that could pass for someone else says it is an agent's, as does every name
 * where a decision is asked for (`always`).
 */
export function agentName(
  a: { name?: string | null; lead?: boolean } | undefined,
  { always = false }: { always?: boolean } = {},
): string {
  const name = cleanName(a?.name);
  if (!skeleton(name)) return t("An agent");
  return always || passesFor(name, a?.lead) ? t("{name} (agent)", { name }) : name;
}

/** Compare the names people actually see, including archived teammates.
 * Only show full IDs if the short ones cannot tell namesakes apart. */
export function agentLabels(team: Agent[], { always = false } = {}) {
  const labels = new Map<string, string>();
  const groups = new Map<string, Agent[]>();
  for (const agent of team) {
    const name = agentName(agent, { always });
    labels.set(agent.id, name);
    const key = skeleton(name);
    const group = groups.get(key) ?? [];
    group.push(agent);
    groups.set(key, group);
  }
  for (const group of groups.values()) {
    if (group.length < 2) continue;
    const unique = new Set(group.map((a) => a.id.slice(-6))).size === group.length;
    for (const a of group) {
      labels.set(
        a.id,
        [labels.get(a.id), cleanName(a.role), unique ? a.id.slice(-6) : a.id].filter(Boolean).join(" · "),
      );
    }
  }
  return labels;
}
