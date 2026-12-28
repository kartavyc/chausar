import { t } from "@/i18n";
import { type DataPortType, type WorkflowEdge, inputTypes, outputTypes } from "./data-ports";
import type { Config, Def, Step } from "./model";

export type Port = { id: string; label: string };
export const IN = "in";
export const OUT = "out";
export const canEnter = (step: Step) => step.kind !== "trigger";

export const portOf = (e: WorkflowEdge) => e.port ?? OUT;
export const edgeId = (e: WorkflowEdge) => `${e.from}:${portOf(e)}>${e.to}`;
export const edge = (from: string, port: string, to: string, type?: DataPortType | null): WorkflowEdge => ({
  from,
  ...(port === OUT ? {} : { port }),
  to,
  ...(type == null ? {} : { type }),
});
export const same = (a: WorkflowEdge, b: WorkflowEdge) => edgeId(a) === edgeId(b);
const sameConnection = (a: WorkflowEdge, b: WorkflowEdge) =>
  same(a, b) && (a.type ?? null) === (b.type ?? null);
const list = <T>(v: unknown) => (Array.isArray(v) ? (v as T[]) : []);

/** The ways out of a step, including the ordinary approval path accepted by the engine. */
export function waysOut(n: Step): Port[] {
  const c = (n.config ?? {}) as Config;
  const named = (v: unknown) =>
    list<{ id: string; label?: string }>(v)
      .filter((x) => typeof x?.id === "string" && x.id.length > 0)
      .map((x) => ({ id: x.id, label: x.label || x.id }));
  let out: Port[];
  switch (n.kind) {
    case "end":
      out = [];
      break;
    case "condition":
      out = [
        { id: "yes", label: t("Yes") },
        { id: "no", label: t("No") },
      ];
      break;
    case "switch":
      out = [...named(c.cases), { id: "other", label: t("Anything else") }];
      break;
    case "each":
      out = [
        { id: "item", label: t("For each") },
        { id: "done", label: t("After all") },
      ];
      break;
    case "human":
      out = named(c.choices);
      if (!out.some((p) => p.id === OUT))
        out.push({ id: OUT, label: out.length ? t("After any answer") : "" });
      if (c.deadline != null) out = [...out, { id: "timeout", label: t("No answer") }];
      break;
    case "wait":
      out = [{ id: OUT, label: "" }];
      if (c.event != null && c.timeout != null) out = [...out, { id: "timeout", label: t("Nothing came") }];
      break;
    default:
      out = [{ id: OUT, label: "" }];
  }
  return n.on_error === "branch" ? [...out, { id: "error", label: t("If it fails") }] : out;
}

export function endpointIssue(
  from: Step | undefined,
  to: Step | undefined,
  line: WorkflowEdge,
  inputs?: Def["inputs"],
) {
  if (!from || !to) return "missing_step";
  if (!canEnter(to)) return "no_input";
  const port = portOf(line);
  if (!waysOut(from).some((p) => p.id === port)) return "no_output";
  if (line.type == null) return;
  if (!outputTypes(from, port, inputs).includes(line.type)) return "source_data";
  if (!inputTypes(to).includes(line.type)) return "target_data";
}

export function connectionIssue(def: Def, next: WorkflowEdge, old?: WorkflowEdge) {
  if (old && !def.edges.some((e) => sameConnection(e, old))) return "changed";
  const from = def.nodes.find((n) => n.id === next.from);
  const to = def.nodes.find((n) => n.id === next.to);
  const issue = endpointIssue(from, to, next, def.inputs);
  if (issue) return issue;
  if (next.from === next.to) return "circle";
  const without = old ? def.edges.filter((e) => !same(e, old)) : def.edges;
  if (without.some((e) => same(e, next))) return "duplicate";
  const lines = [...without, next];
  const graph = loopPaths(def.nodes, lines);
  const seen = new Set<string>();
  const pending = graph.returns(next) ? [] : [next.to];
  while (pending.length) {
    const id = pending.pop()!;
    if (id === next.from) return "circle";
    if (seen.has(id)) continue;
    seen.add(id);
    for (const e of graph.outgoing.get(id) ?? []) if (!graph.returns(e)) pending.push(e.to);
  }
  const crossing = lines.filter(graph.crosses);
  if (crossing.length) {
    // A typed line can pull the destination of a different line into a Repeat.
    const before = loopPaths(def.nodes, old?.type || next.type != null ? without : def.edges);
    if (crossing.some((e) => e === next || !before.crosses(e))) return "crosses_loop";
  }
}

/** Follow the Repeat item's paths to find the body. A line back to that Repeat closes a round. */
function loopPaths(nodes: Step[], edges: WorkflowEdge[]) {
  const ids = new Set(nodes.map((n) => n.id));
  const outgoing = new Map<string, WorkflowEdge[]>();
  for (const e of edges) {
    if (!ids.has(e.from) || !ids.has(e.to)) continue;
    const list = outgoing.get(e.from) ?? [];
    list.push(e);
    outgoing.set(e.from, list);
  }
  const bodies = new Map<string, Set<string>>();
  const scope = new Map<string, string>();
  for (const { id, kind } of nodes) {
    if (kind !== "each") continue;
    const body = new Set<string>();
    const pending = (outgoing.get(id) ?? []).filter((e) => portOf(e) === "item").map((e) => e.to);
    while (pending.length) {
      const at = pending.pop()!;
      if (at === id || body.has(at)) continue;
      body.add(at);
      for (const e of outgoing.get(at) ?? []) pending.push(e.to);
    }
    bodies.set(id, body);
    for (const step of body) {
      const existing = scope.get(step);
      if (!existing || body.size < bodies.get(existing)!.size) scope.set(step, id);
    }
  }
  const returns = (e: WorkflowEdge) => bodies.get(e.to)?.has(e.from) ?? false;
  const crosses = (e: WorkflowEdge) => {
    if (!ids.has(e.from) || !ids.has(e.to)) return false;
    const target = scope.get(e.to);
    return portOf(e) === "item" && bodies.has(e.from)
      ? target !== e.from
      : !returns(e) && scope.get(e.from) !== target;
  };
  return { outgoing, returns, crosses };
}

export const canConnect = (def: Def, from: string, to: string, port: string) =>
  !connectionIssue(def, edge(from, port, to));

export function connect(
  def: Def,
  from: string,
  port: string,
  to: string,
  old?: WorkflowEdge,
  type = old?.type,
): Def {
  const next = edge(from, port, to, type);
  if (old && sameConnection(next, old)) return def;
  if (connectionIssue(def, next, old)) return def;
  const at = old ? def.edges.findIndex((e) => sameConnection(e, old)) : -1;
  const edges = old
    ? def.edges.flatMap((e, i) => (i === at ? [next] : same(e, old) ? [] : [e]))
    : [...def.edges, next];
  return { ...def, edges };
}

export const disconnect = (def: Def, gone: WorkflowEdge): Def => ({
  ...def,
  edges: def.edges.filter((e) => !same(e, gone)),
});
