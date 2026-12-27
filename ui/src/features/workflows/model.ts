/**
 * Changing a workflow, without any screen: every function takes a definition and gives a new one.
 * The engine decides whether the result is right; this only keeps the drawing in one piece.
 */
import type { NodeKind, WorkflowDefinition, WorkflowEdge, WorkflowNode } from "@/contracts";
import { t } from "@/i18n";

/** The engine always sends both lists and every position; only what it accepts may leave them out. */
export type Def = Omit<WorkflowDefinition, "nodes" | "edges"> & { nodes: Step[]; edges: WorkflowEdge[] };
export type Step = Omit<WorkflowNode, "position"> & { position?: Spot };
export type Config = Record<string, unknown>;
export const defOf = (d: WorkflowDefinition): Def =>
  separateStacked({
    ...d,
    nodes: (d.nodes ?? []) as Step[],
    edges: d.edges ?? [],
  });
export type Port = { id: string; label: string };
export type Spot = { x: number; y: number };
export const OUT = "out";
export const WIDTH = 240;
export const ACROSS = 300;
export const DOWN = 140;

export const portOf = (e: WorkflowEdge) => e.port ?? OUT;
export const edgeId = (e: WorkflowEdge) => `${e.from}:${portOf(e)}>${e.to}`;
const edge = (from: string, port: string, to: string): WorkflowEdge =>
  port === OUT ? { from, to } : { from, port, to };
const same = (a: WorkflowEdge, b: WorkflowEdge) => edgeId(a) === edgeId(b);
const list = <T>(v: unknown) => (Array.isArray(v) ? (v as T[]) : []);

/** The ways out of a step, in the order they are drawn. The engine has the same rule in `def::ports`. */
export function waysOut(n: Step): Port[] {
  const c = (n.config ?? {}) as Config;
  const named = (v: unknown) =>
    list<{ id: string; label?: string }>(v).map((x) => ({ id: x.id, label: x.label || x.id }));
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
      if (!out.length) out = [{ id: OUT, label: "" }];
      if (c.deadline) out = [...out, { id: "timeout", label: t("No answer") }];
      break;
    case "wait":
      out = [{ id: OUT, label: "" }];
      if (c.event && c.timeout) out = [...out, { id: "timeout", label: t("Nothing came") }];
      break;
    default:
      out = [{ id: OUT, label: "" }];
  }
  return n.on_error === "branch" ? [...out, { id: "error", label: t("If it fails") }] : out;
}

/**
 * The engine fills missing positions with (0,0). Reserve each distinct location
 * first, then place only the cards hidden under another card. This is the
 * editor's initial copy. Opening a workflow never writes a new version.
 */
function separateStacked(def: Def): Def {
  const at = (n: Step) => n.position ?? { x: 0, y: 0 };
  const occupied = new Map<string, Step>();
  const stacked = new Set<Step>();
  for (const n of def.nodes) {
    const { x, y } = at(n);
    const key = x + "," + y;
    const first = occupied.get(key);
    if (!first) occupied.set(key, n);
    else if (n.kind === "trigger" && first.kind !== "trigger") {
      occupied.set(key, n);
      stacked.add(first);
    } else stacked.add(n);
  }
  if (!stacked.size) return def;
  const before = new Map<string, string[]>();
  for (const { from, to } of def.edges) {
    const inputs = before.get(to) ?? [];
    inputs.push(from);
    before.set(to, inputs);
  }
  const placed = new Map<string, Spot>();
  // Include room for extra output handles and the live work status.
  const height = (n: Step) => 100 + 24 * waysOut(n).length;
  const taken = Array.from(occupied.values(), (n) => {
    placed.set(n.id, at(n));
    return { ...at(n), height: height(n) };
  });
  const moved = new Map<string, Spot>();
  while (stacked.size) {
    // Prefer flow order. A malformed cycle or missing edge still gets a usable drawing.
    const n =
      Array.from(stacked).find((s) => before.get(s.id)?.every((id) => placed.has(id)) ?? true) ??
      stacked.values().next().value!;
    stacked.delete(n);
    const parents = (before.get(n.id) ?? []).map((id) => placed.get(id)).filter((p): p is Spot => !!p);
    const parent = parents.toSorted((a, b) => b.x - a.x)[0];
    const pos = parent ? { x: parent.x + ACROSS, y: parent.y } : { ...at(n) };
    const h = height(n);
    const column = taken.filter((p) => Math.abs(p.x - pos.x) < WIDTH).sort((a, b) => a.y - b.y);
    for (const p of column) {
      if (pos.y + h <= p.y) break;
      if (pos.y < p.y + p.height) pos.y = p.y + Math.max(DOWN, p.height + 16);
    }
    placed.set(n.id, pos);
    moved.set(n.id, pos);
    taken.push({ ...pos, height: h });
  }
  return move(def, moved);
}

/** The engine fills in and drops empty parts, so compare what is said and not how it is written. */
export function sameDef(a: Def, b: Def): boolean {
  const told = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(told);
    if (!v || typeof v !== "object") return v;
    const kept = Object.entries(v)
      .map(([k, x]) => [k, told(x)] as const)
      .filter(
        ([, x]) =>
          x !== null &&
          x !== undefined &&
          x !== "" &&
          !(typeof x === "object" && !Object.keys(x as object).length),
      )
      .toSorted(([x], [y]) => (x < y ? -1 : 1));
    return Object.fromEntries(kept);
  };
  return a === b || JSON.stringify(told(a)) === JSON.stringify(told(b));
}

export const find = (def: Def, id: string | null | undefined) => def.nodes.find((n) => n.id === id);

/** A short id from a title: `Get open invoices` is `get_open_invoices`, or `get_open_invoices_2`. */
export function freshId(taken: Iterable<string>, title: string, fallback = "step"): string {
  const used = new Set(taken);
  let base = title
    .normalize("NFKD")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^[_0-9]+|_+$/g, "")
    .slice(0, 32);
  base ||= fallback;
  let id = base;
  for (let n = 2; used.has(id); n++) id = `${base}_${n}`;
  return id;
}

/** Is there a way from one step to another? */
export function leadsTo(def: Def, from: string, to: string): boolean {
  const seen = new Set<string>();
  const look = [from];
  while (look.length) {
    const id = look.pop() as string;
    if (id === to) return true;
    if (seen.has(id)) continue;
    seen.add(id);
    for (const e of def.edges) if (e.from === id) look.push(e.to);
  }
  return false;
}
export function canConnect(def: Def, from: string, to: string, port: string): boolean {
  const [a, b] = [find(def, from), find(def, to)];
  return Boolean(
    a &&
    b &&
    a.kind !== "end" &&
    b.kind !== "trigger" &&
    waysOut(a).some((p) => p.id === port) &&
    !leadsTo(def, to, from),
  );
}
export function connect(def: Def, from: string, port: string, to: string): Def {
  const e = edge(from, port, to);
  if (!canConnect(def, from, to, port) || def.edges.some((x) => same(x, e))) return def;
  return { ...def, edges: [...def.edges, e] };
}
export const disconnect = (def: Def, gone: WorkflowEdge): Def => ({
  ...def,
  edges: def.edges.filter((e) => !same(e, gone)),
});

/** The first free place at or under a spot. */
export function freeSpot(def: Def, want: Spot): Spot {
  const spot = { ...want };
  const taken = (s: Spot) =>
    def.nodes.some(
      (n) => Math.abs((n.position?.x ?? 0) - s.x) < WIDTH && Math.abs((n.position?.y ?? 0) - s.y) < 90,
    );
  while (taken(spot)) spot.y += DOWN;
  return spot;
}

export type Place =
  | { after: string; port: string }
  | { on: WorkflowEdge; via?: string }
  | { at: Spot }
  /** Somewhere sensible: after the last step that leads nowhere. */
  | null;

export type NewStep = { kind: NodeKind; title: string; config: Config; existing?: Step };

/** A loose card belongs to this exact draft. Moving one never clones its settings or ID. */
export function looseSteps(def: Def): Step[] {
  const joined = new Set(def.edges.flatMap((e) => [e.from, e.to]));
  return def.nodes.filter((n) => !joined.has(n.id) && n.kind !== "trigger" && n.kind !== "end");
}

export function outlets(step: NewStep) {
  return waysOut(step.existing ?? { id: "", ...step });
}

/** Aligned single paths read down the page. Leave branches and merges on
 * the normal left/right handles, where every outlet has a visible label. */
export function verticalLinks(def: Def) {
  const incoming = new Map<string, number>();
  const outgoing = new Map<string, number>();
  const steps = new Map(def.nodes.map((n) => [n.id, n]));
  for (const e of def.edges) {
    incoming.set(e.to, (incoming.get(e.to) ?? 0) + 1);
    outgoing.set(e.from, (outgoing.get(e.from) ?? 0) + 1);
  }
  const down = new Set<string>();
  const top = new Set<string>();
  for (const e of def.edges) {
    if (incoming.get(e.to) !== 1 || outgoing.get(e.from) !== 1 || portOf(e) !== OUT) continue;
    const from = steps.get(e.from);
    const to = steps.get(e.to);
    if (!from?.position || !to?.position || waysOut(from).length !== 1) continue;
    if (Math.abs(from.position.x - to.position.x) > 32 || to.position.y - from.position.y < 100) continue;
    down.add(from.id);
    top.add(to.id);
  }
  return { down, top };
}

/** Put a step in and join it up. Gives the new definition and the step's id. */
export function addStep(def: Def, step: NewStep, place: Place): { def: Def; id: string } {
  const unchanged = { def, id: "" };
  const old = step.existing;
  if (old && (!place || !("on" in place) || !looseSteps(def).includes(old))) return unchanged;
  const id =
    old?.id ??
    freshId(
      def.nodes.map((n) => n.id),
      step.title,
      step.kind,
    );
  let where = place;
  if (!where && step.kind !== "trigger") {
    const open = def.nodes
      .flatMap((n) => waysOut(n).map((p) => ({ n, p })))
      .filter(({ n, p }) => p.id !== "error" && !def.edges.some((e) => e.from === n.id && portOf(e) === p.id))
      .toSorted((a, b) => (b.n.position?.x ?? 0) - (a.n.position?.x ?? 0))[0];
    if (open) where = { after: open.n.id, port: open.p.id };
  }
  const make = (position: Spot): Step => ({
    id,
    kind: step.kind,
    title: step.title,
    config: structuredClone(step.config) as Step["config"],
    position,
  });
  if (where && "on" in where) {
    const cut = where.on;
    const target = find(def, cut.to);
    const from = find(def, cut.from);
    // A removed edge or a step that cannot continue must leave the draft intact.
    // In particular never guess which answer should continue to the original target.
    const ports = outlets(step);
    const out = where.via ?? (ports.length === 1 ? ports[0]?.id : undefined);
    if (
      !from ||
      !target ||
      (old ?? step).kind === "trigger" ||
      (old ?? step).kind === "end" ||
      !out ||
      !ports.some((p) => p.id === out) ||
      !canConnect(def, from.id, target.id, portOf(cut)) ||
      def.edges.filter((e) => same(e, cut)).length !== 1
    )
      return unchanged;
    const vertical = verticalLinks(def).down.has(cut.from);
    const origin = from?.position ?? { x: 0, y: 0 };
    const end = target?.position ?? { x: 0, y: 0 };
    const spot = vertical ? { x: origin.x, y: origin.y + DOWN } : { x: origin.x + ACROSS, y: end.y };
    // Only move descendants and only as far along this path as needed.
    const shift = vertical
      ? Math.max(0, spot.y + Math.max(DOWN, 100 + ports.length * 24) - end.y)
      : Math.max(0, spot.x + ACROSS - end.x);
    const nodes = def.nodes.map((n) =>
      shift && leadsTo(def, cut.to, n.id)
        ? {
            ...n,
            position: {
              x: (n.position?.x ?? 0) + (vertical ? 0 : shift),
              y: (n.position?.y ?? 0) + (vertical ? shift : 0),
            },
          }
        : n,
    );
    const node = old ? { ...old, position: spot } : make(spot);
    const edges = def.edges.flatMap((e) =>
      same(e, cut) ? [edge(cut.from, portOf(cut), id), edge(id, out, cut.to)] : [e],
    );
    const placed = old ? nodes.map((n) => (n.id === id ? node : n)) : [...nodes, node];
    return { def: separateStacked({ ...def, nodes: placed, edges }), id };
  }
  if (where && "after" in where) {
    const from = find(def, where.after);
    const n = Math.max(
      0,
      from ? waysOut(from).findIndex((p) => p.id === (where as { port: string }).port) : 0,
    );
    const spot = freeSpot(def, {
      x: (from?.position?.x ?? 0) + ACROSS,
      y: (from?.position?.y ?? 0) + n * DOWN,
    });
    const next = { ...def, nodes: [...def.nodes, make(spot)] };
    return { def: connect(next, where.after, where.port, id), id };
  }
  const spot = where && "at" in where ? where.at : freeSpot(def, { x: 0, y: 0 });
  return { def: { ...def, nodes: [...def.nodes, make(spot)] }, id };
}

/** Take steps out. A step between two others leaves them joined. */
export function remove(def: Def, ids: Iterable<string>): Def {
  let next = def;
  for (const id of ids) {
    const into = next.edges.filter((e) => e.to === id);
    const out = next.edges.filter((e) => e.from === id);
    const heal = out.length === 1 && into.length > 0;
    next = {
      ...next,
      nodes: next.nodes.filter((n) => n.id !== id),
      edges: next.edges.filter((e) => e.from !== id && e.to !== id),
    };
    if (heal) for (const e of into) next = connect(next, e.from, portOf(e), (out[0] as WorkflowEdge).to);
  }
  return next;
}

/** Change a step. Lines from ways out that no longer exist go, or move to the ordinary way out. */
export function patch(def: Def, id: string, change: Partial<Step>): Def {
  const old = find(def, id);
  if (!old) return def;
  const now = { ...old, ...change };
  const before = waysOut(old);
  const ways = waysOut(now);
  let edges = def.edges;
  if (before.map((p) => p.id).join() !== ways.map((p) => p.id).join()) {
    const has = new Set(ways.map((p) => p.id));
    const plain = (ps: Port[]) => ps.find((p) => p.id !== "error" && p.id !== "timeout")?.id;
    const [was, is] = [plain(before), plain(ways)];
    // Between one way on and several, the first takes over from the only one.
    const moves = was === OUT || is === OUT;
    edges = edges.flatMap((e) => {
      if (e.from !== id || has.has(portOf(e))) return [e];
      return moves && portOf(e) === was && is ? [edge(id, is, e.to)] : [];
    });
  }
  return { ...def, nodes: def.nodes.map((n) => (n.id === id ? now : n)), edges };
}
export const configure = (def: Def, id: string, change: Config): Def => {
  const n = find(def, id);
  if (!n) return def;
  const config = { ...(n.config as Config), ...change };
  // A different mailbox can have the same label ID. Preserve the requirement for
  // a folder until the owner explicitly chooses a new one or removes the filter.
  if (
    config.on === "message" &&
    "mailbox" in change &&
    !("folder_id" in change) &&
    config.folder_id !== undefined
  )
    config.folder_id = "";
  for (const k of Object.keys(config)) if (config[k] === undefined) delete config[k];
  return patch(def, id, { config: config as Step["config"] });
};
export const move = (def: Def, spots: Map<string, Spot>): Def => ({
  ...def,
  nodes: def.nodes.map((n) => {
    const position = spots.get(n.id);
    return position ? { ...n, position } : n;
  }),
});

// --- copy and paste ------------------------------------------------------------------------------

export type Clip = { chausar: "steps"; nodes: Step[]; edges: WorkflowEdge[] };
export function copy(def: Def, ids: Iterable<string>): Clip {
  const taken = new Set(ids);
  return {
    chausar: "steps",
    nodes: def.nodes.filter((n) => taken.has(n.id)),
    edges: def.edges.filter((e) => taken.has(e.from) && taken.has(e.to)),
  };
}
export function readClip(text: string): Clip | null {
  if (!text.includes('"chausar"')) return null;
  try {
    const v = JSON.parse(text) as Clip;
    return v.chausar === "steps" && Array.isArray(v.nodes) && Array.isArray(v.edges) ? v : null;
  } catch {
    return null;
  }
}
/** Pasted steps get new ids, and what they take from each other follows. */
/** One step lands a little beside itself, several land below what was copied. */
function beside(clip: Clip): Spot {
  if (clip.nodes.length < 2) return { x: 40, y: 60 };
  const ys = clip.nodes.map((n) => n.position?.y ?? 0);
  return { x: 0, y: Math.max(...ys) - Math.min(...ys) + 160 };
}
export function paste(def: Def, clip: Clip, by: Spot = beside(clip)): { def: Def; ids: string[] } {
  const ids = new Map<string, string>();
  const taken = new Set(def.nodes.map((n) => n.id));
  for (const n of clip.nodes) {
    const id = freshId(taken, n.id.replace(/_\d+$/, ""), n.kind);
    taken.add(id);
    ids.set(n.id, id);
  }
  const nodes = clip.nodes.map((n) => ({
    ...n,
    id: ids.get(n.id) as string,
    config: readdress(n.config, ids) as Step["config"],
    position: { x: (n.position?.x ?? 0) + by.x, y: (n.position?.y ?? 0) + by.y },
  }));
  const edges = clip.edges.map((e) => edge(ids.get(e.from) as string, portOf(e), ids.get(e.to) as string));
  return {
    def: { ...def, nodes: [...def.nodes, ...nodes], edges: [...def.edges, ...edges] },
    ids: [...ids.values()],
  };
}
/** `nodes.old.output` becomes `nodes.new.output`, inside `{{ }}` and in bare expressions. */
function readdress(v: unknown, ids: Map<string, string>): unknown {
  if (typeof v === "string")
    return v.includes("nodes.")
      ? v.replace(/\bnodes\.([a-z0-9_]+)/g, (m, id: string) => (ids.has(id) ? `nodes.${ids.get(id)}` : m))
      : v;
  if (Array.isArray(v)) return v.map((x) => readdress(x, ids));
  if (v && typeof v === "object")
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, readdress(x, ids)]));
  return v;
}

// --- as a list -----------------------------------------------------------------------------------

export type Line =
  | { is: "step"; step: Step }
  /** One of several ways on, with what is down it. */
  | { is: "branch"; from: string; port: Port; lines: Line[]; together?: boolean }
  /** The path joins a step that is already further up or down the list. */
  | { is: "onward"; to: Step }
  /** Nothing is here yet. */
  | { is: "open"; from: string; port: string };

/** The same workflow as an indented list, for reading and for working without a canvas. */
export function outline(def: Def): Line[] {
  const order = sorted(def);
  const rank = new Map(order.map((n, i) => [n.id, i]));
  const shown = new Set<string>();
  const next = (id: string, port: string) =>
    def.edges
      .filter((e) => e.from === id && portOf(e) === port)
      .map((e) => e.to)
      .filter((to) => rank.has(to))
      .toSorted((a, b) => (rank.get(a) ?? 0) - (rank.get(b) ?? 0));
  // Where a step goes on to when all is well. The steps of a loop come back to it by themselves.
  const onward = new Map<string, string[]>();
  for (const e of def.edges) {
    if (portOf(e) === "error" || (portOf(e) === "item" && find(def, e.from)?.kind === "each")) continue;
    if (rank.has(e.to)) onward.set(e.from, [...(onward.get(e.from) ?? []), e.to]);
  }
  /** Whether every way on from `start` comes through `gate`. */
  const through = (start: string, gate: string) => {
    const seen = new Set<string>();
    const look = [start];
    let met = false;
    while (look.length) {
      const x = look.pop() as string;
      if (x === gate) met = true;
      if (x === gate || seen.has(x)) continue;
      seen.add(x);
      const to = onward.get(x);
      if (!to) return false;
      look.push(...to);
    }
    return met;
  };
  /** Where paths come together again: the first step that all of them come through. */
  const meeting = (starts: string[]): string | undefined => {
    if (starts.length < 2) return undefined;
    return order.find((n) => starts.every((x) => through(x, n.id)))?.id;
  };
  const walk = (start: string | undefined, stop: Set<string>): Line[] => {
    const out: Line[] = [];
    let at = start;
    while (at && !stop.has(at)) {
      const step = find(def, at);
      if (!step) break;
      if (shown.has(at)) {
        out.push({ is: "onward", to: step });
        return out;
      }
      shown.add(at);
      out.push({ is: "step", step });
      const ways = waysOut(step);
      if (step.kind === "each") {
        const inside = { id: "item", label: t("For each") };
        const from = next(step.id, "item");
        const after = next(step.id, "done");
        const halt = new Set([...stop, ...after]);
        out.push({
          is: "branch",
          from: step.id,
          port: inside,
          lines: from.length
            ? side(step.id, "item", from, halt)
            : [{ is: "open", from: step.id, port: "item" }],
        });
        fails(step, ways, halt, out);
        if (after.length > 1) {
          out.push(...side(step.id, "done", after, stop));
          return out;
        }
        at = after[0];
        if (!at) out.push({ is: "open", from: step.id, port: "done" });
        continue;
      }
      const main = ways.filter((p) => p.id !== "error");
      if (main.length === 1) {
        const port = (main[0] as Port).id;
        const to = next(step.id, port);
        const meet = meeting(to);
        const halt = meet ? new Set([...stop, meet]) : stop;
        fails(step, ways, halt, out);
        if (to.length > 1) {
          for (const [i, x] of to.entries())
            out.push({
              is: "branch",
              from: step.id,
              port: { id: port, label: t("Path {n}", { n: i + 1 }) },
              together: true,
              lines: walk(x, halt),
            });
          at = meet;
          continue;
        }
        at = to[0];
        if (!at) out.push({ is: "open", from: step.id, port });
        continue;
      }
      if (!main.length) {
        fails(step, ways, stop, out);
        return out;
      }
      const all = main.flatMap((p) => next(step.id, p.id));
      const meet = meeting([...new Set(all)]) ?? (new Set(all).size === 1 ? all[0] : undefined);
      const halt = meet ? new Set([...stop, meet]) : stop;
      for (const p of main) {
        const to = next(step.id, p.id);
        const straight = meet && to.length === 1 && to[0] === meet;
        out.push({
          is: "branch",
          from: step.id,
          port: p,
          lines: !to.length
            ? [{ is: "open", from: step.id, port: p.id }]
            : straight
              ? []
              : side(step.id, p.id, to, halt),
        });
      }
      fails(step, ways, halt, out);
      at = meet;
    }
    if (at && stop.has(at) && shown.has(at)) {
      const to = find(def, at);
      if (to) out.push({ is: "onward", to });
    }
    return out;
  };
  const side = (from: string, port: string, to: string[], stop: Set<string>): Line[] => {
    if (to.length === 1) return walk(to[0], stop);
    const meet = meeting(to);
    const halt = meet ? new Set([...stop, meet]) : stop;
    const out: Line[] = to.map((x, i) => ({
      is: "branch",
      from,
      port: { id: port, label: t("Path {n}", { n: i + 1 }) },
      together: true,
      lines: walk(x, halt),
    }));
    if (meet && !stop.has(meet)) out.push(...walk(meet, stop));
    return out;
  };
  const fails = (step: Step, ways: Port[], stop: Set<string>, out: Line[]) => {
    const p = ways.find((w) => w.id === "error");
    if (!p) return;
    const to = next(step.id, "error");
    out.push({
      is: "branch",
      from: step.id,
      port: p,
      lines: to.length ? side(step.id, "error", to, stop) : [{ is: "open", from: step.id, port: "error" }],
    });
  };
  const none = new Set<string>();
  const out: Line[] = [];
  for (const n of order) {
    // Starts first, then anything nothing leads to, so that no step is ever missing from the list.
    if (n.kind === "trigger" && !shown.has(n.id)) out.push(...walk(n.id, none));
  }
  for (const n of order) if (!shown.has(n.id)) out.push(...walk(n.id, none));
  return out;
}

/** Earlier steps first. Steps in a circle come last. */
export function sorted(def: Def): Step[] {
  const left = new Map(def.nodes.map((n) => [n.id, def.edges.filter((e) => e.to === n.id).length]));
  const out: Step[] = [];
  const ready = def.nodes.filter((n) => !left.get(n.id));
  while (ready.length) {
    const n = ready.shift() as Step;
    out.push(n);
    for (const e of def.edges.filter((x) => x.from === n.id)) {
      const v = (left.get(e.to) ?? 0) - 1;
      left.set(e.to, v);
      const to = v === 0 ? find(def, e.to) : undefined;
      if (to) ready.push(to);
    }
  }
  return [...out, ...def.nodes.filter((n) => !out.includes(n))];
}
