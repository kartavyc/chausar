import type { Effect } from "@/contracts";
import type { Agent, Autonomy } from "@/engine";
import { t } from "@/i18n";

export const autonomyNotice = () =>
  t(
    "These choices govern Chausar’s tools. Some AI programs can use their own tools to read or change files and run commands without a prompt from Chausar.",
  );

/** How far an agent goes alone, from the least to the most. The engine enforces these, not the words. */
export const autonomy: Record<Autonomy, { title: string; about: string }> = {
  suggest: {
    title: "Only suggests",
    about: "Looks things up and tells you what it would do. Changes nothing.",
  },
  prepare: {
    title: "Prepares, then asks",
    about:
      "Does the work here. Asks before anything is sent, published, paid or deleted, unless a standing permission covers it.",
  },
  within_limits: {
    title: "Acts where you allowed it",
    about:
      "Checked exactly like Prepares, then asks. It is also told to go ahead where a standing permission covers it.",
  },
  autonomous: {
    title: "Runs it alone",
    about: "Sends and publishes by itself. Still asks before paying, deleting or getting new permissions.",
  },
};
export const autonomyOptions = () =>
  (Object.keys(autonomy) as Autonomy[]).map((value) => ({
    value,
    label: t(autonomy[value].title),
    hint: t(autonomy[value].about),
  }));

export const about = (a: Agent) => a.description || a.role || "";

/**
 * What a level lets an agent do without asking, exactly as `by_level` in crates/kernel/src/policy.rs.
 * Standing permissions come on top at every level; they never cover changing permissions.
 */
export function levelAllows(level: Autonomy): Effect[] {
  const alone: Effect[] = ["read", "fetch"];
  if (level !== "suggest") alone.push("write", "act");
  if (level === "autonomous") alone.push("send", "publish");
  return alone;
}
export const everyEffect: Effect[] = [
  "read",
  "fetch",
  "write",
  "act",
  "send",
  "publish",
  "delete",
  "spend",
  "admin",
];
