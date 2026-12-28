import type { Event } from "@/contracts";
import { t } from "@/i18n";
import { cleanText } from "@/features/agents/names";

/** Names for the kinds of record that appear in the log. Anything new reads from its topic. */
const things: Record<string, string> = {
  workspaces: "workspace",
  approvals: "request",
  policies: "standing permission",
  receipts: "outside action",
  jobs: "background work",
  settings: "setting",
  agents: "agent",
  conversations: "conversation",
  messages: "message",
  runs: "piece of work",
  tasks: "task",
  objects: "record",
  workflows: "workflow",
  routines: "routine",
  files: "file",
  connections: "connection",
  providers: "AI connection",
};
const verbs: Record<string, string> = {
  created: "New {thing}",
  updated: "Changed a {thing}",
  deleted: "Removed a {thing}",
  archived: "Archived a {thing}",
  restored: "Restored a {thing}",
  linked: "Linked a {thing}",
  received: "New {thing} came in",
};

/** Kinds of record that are how the engine keeps itself, not anything anyone did or needs to know. */
const machinery = new Set(["jobs", "usage", "skill_versions"]);
/** Whether a person would want to read this line in the log. The engine setting itself up, counting
 * use, or deciding a briefing had nothing to say is not news; the same kinds by a person or agent are. */
export function worthShowing(e: Event): boolean {
  if (machinery.has(e.topic)) return false;
  const system = e.actor === "system" || e.actor.startsWith("system:");
  const to = (e.data as Data | null)?.to;
  if (e.topic === "briefing_sends" && to === "nothing") return false;
  if (system && e.topic === "skills") return false;
  return true;
}

type Data = { to?: string; state?: string; name?: string; title?: string; summary?: string; text?: string };
/** One event as a short sentence, with the name of the thing when the log has it. */
export function sentence(e: Event): { text: string; about?: string } {
  const data = (e.data ?? {}) as Data;
  const thing = t(things[e.topic] ?? e.topic.replaceAll("_", " ").replace(/s$/, ""));
  // Names and titles here were written by agents too: one line, in the order they are written.
  const about = cleanText(data.name ?? data.title ?? data.summary ?? data.text) || undefined;
  if (e.kind === "state") {
    const state = (data.to ?? data.state ?? "").replaceAll("_", " ");
    return {
      text: t("{thing} is now {state}", {
        thing: thing.charAt(0).toUpperCase() + thing.slice(1),
        state: t(state),
      }),
      about,
    };
  }
  const verb = verbs[e.kind];
  return { text: verb ? t(verb, { thing }) : `${thing}: ${e.kind.replaceAll("_", " ")}`, about };
}
/** `owner`, `agent:agt_1`, `workflow:wf_1`, `system:jobs`. */
export function by(actor: string): string {
  const [kind] = actor.split(":");
  return kind === "owner"
    ? t("You")
    : kind === "agent"
      ? t("An agent")
      : kind === "workflow"
        ? t("A workflow")
        : "Chausar";
}
