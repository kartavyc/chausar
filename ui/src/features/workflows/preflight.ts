import type { WorkflowChecked, WorkflowEdge } from "@/contracts";
import { type Def, type Step, OUT, portOf } from "./model";

type Paths = Map<string, WorkflowEdge | null>;

/** Two breadth-first walks. A step can be reached both with and without an
 * answer. Remember one shortest path of each kind, never enumerate combinations.
 * This follows drawn edges, not evaluated inputs or the timing of parallel paths. */
export function routes(def: Def, start?: string) {
  const nodes = new Map(def.nodes.map((n) => [n.id, n]));
  const starts = def.nodes.filter((n) => n.kind === "trigger");
  const outgoing = new Map<string, WorkflowEdge[]>();
  const joins = new Set<string>();
  const targets = new Set<string>();
  let broken = nodes.size !== def.nodes.length;
  for (const e of def.edges) {
    if (!nodes.has(e.from) || !nodes.has(e.to)) {
      broken = true;
      continue;
    }
    if (targets.has(e.to)) joins.add(e.to);
    targets.add(e.to);
    const edges = outgoing.get(e.from) ?? [];
    edges.push(e);
    outgoing.set(e.from, edges);
  }
  function walk(skipAnswers: boolean) {
    const seen: Paths = new Map();
    for (const n of starts) if (!start || start === n.id) seen.set(n.id, null);
    // Iterating a Map visits newly appended keys once, including in an invalid cycle.
    for (const id of seen.keys()) {
      const n = nodes.get(id)!;
      for (const e of outgoing.get(id) ?? []) {
        if (seen.has(e.to)) continue;
        if (skipAnswers && n.kind === "human") {
          // A human step emits the chosen port and 'out'. A timeout can
          // emit 'timeout' or fail. Continue on failure emits 'out' too.
          const port = portOf(e);
          if (!(
            (port === "timeout" && n.config?.deadline) ||
            (port === "error" && n.on_error === "branch") ||
            (port === OUT && n.on_error === "continue")
          ))
            continue;
        }
        seen.set(e.to, e);
      }
    }
    return seen;
  }
  const all = walk(false);
  const unanswered = walk(true);
  const steps = Array.from(all.keys(), (id) => nodes.get(id)!);
  function path(id: string) {
    const links = unanswered.has(id) ? unanswered : all;
    const trail: { step: Step; via?: WorkflowEdge }[] = [];
    let via: WorkflowEdge | undefined;
    while (links.has(id)) {
      trail.push({ step: nodes.get(id)!, via });
      via = links.get(id) ?? undefined;
      if (!via) break;
      id = via.from;
    }
    return trail.reverse();
  }
  return { starts, steps, outgoing, unanswered, joins, broken, path };
}

/** These are the engine's classifications for the exact definition. In
 * particular the fallback "admin" for an unresolved tool is not a prediction. */
export function effectOf(n: Step, checked: WorkflowChecked) {
  if (n.kind === "agent" || n.kind === "model" || n.kind === "workflow") return "dynamic";
  if (!["tool", "browser", "computer", "media", "http"].includes(n.kind)) return null;
  if (
    checked.problems.some(
      (p) =>
        p.node === n.id && ["unknown_tool", "chosen_later", "bad_settings", "owner_only"].includes(p.code),
    )
  )
    return "unknown";
  if (n.kind !== "http" && (!n.config?.tool || String(n.config.tool).includes("{{"))) return "unknown";
  if (!Object.hasOwn(checked.effects, n.id)) return "unknown";
  return checked.effects[n.id] ?? "unknown";
}
export const external = (effect: ReturnType<typeof effectOf>) =>
  effect === "send" ||
  effect === "publish" ||
  effect === "delete" ||
  effect === "spend" ||
  effect === "admin";
