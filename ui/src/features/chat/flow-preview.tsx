/** A small, deliberately closed flowchart grammar. User input is only ever
 * React text, never SVG markup, attributes, CSS, selectors or links. */
import { useMemo } from "react";
import { t } from "@/i18n";

type Shape = "box" | "round" | "pill" | "choice" | "circle";
type Step = { id: string; text: string; shape?: Shape };
type Link = { from: Step; to: Step; label: string };
type Graph = { steps: Step[]; links: Link[]; horizontal: boolean; reverse: boolean };
const pairs: [string, string, Shape][] = [
  ["([", "])", "pill"],
  ["((", "))", "circle"],
  ["[", "]", "box"],
  ["(", ")", "round"],
  ["{", "}", "choice"],
];
const directions = /^(?:graph|flowchart)\s+(TD|TB|BT|LR|RL)$/;
const names = /^[\p{L}\p{N}_][\p{L}\p{N}\p{M}_]*(?:-[\p{L}\p{N}\p{M}_]+)*/u;
const reserved = /^(?:click|subgraph|style|linkStyle|classDef|class|direction|accTitle|accDescr)$/i;
function label(s: string, limit: number) {
  s = s.trim();
  if (s.startsWith('"') && s.endsWith('"')) s = s.slice(1, -1).trim();
  if (!s || s.length > limit || /[<>"`|]|%%|[\u202a-\u202e\u2066-\u2069]/u.test(s)) return null;
  return s;
}

function parse(source: string): Graph | null {
  if (source.length > 6000 || source.includes("%%{")) return null;
  const rows = source
    .split(/\r?\n/)
    .map((x) => x.trim())
    .filter((x) => !x.startsWith("%%"))
    .flatMap((x) => x.split(";"))
    .map((x) => x.trim())
    .filter(Boolean);
  const direction = directions.exec(rows.shift() ?? "")?.[1];
  if (!direction || rows.length > 72) return null;
  const steps = new Map<string, Step>();
  const links: Link[] = [];
  let rest = "";
  const node = (): Step | null => {
    const id = names.exec(rest)?.[0];
    if (!id || id === "end" || reserved.test(id) || id.length > 48) return null;
    rest = rest.slice(id.length).trimStart();
    const step: Step = steps.get(id) ?? { id, text: id };
    const pair = pairs.find(([open]) => rest.startsWith(open));
    if (pair) {
      const [open, close, shape] = pair;
      const end = rest.indexOf(close, open.length);
      if (end < 0) return null;
      const text = label(rest.slice(open.length, end), 96);
      if (!text || (step.shape && (step.text !== text || step.shape !== shape))) return null;
      step.shape = shape;
      step.text = text;
      rest = rest.slice(end + close.length).trimStart();
    }
    steps.set(id, step);
    return steps.size > 24 ? null : step;
  };
  for (const row of rows) {
    rest = row;
    let from = node();
    if (!from) return null;
    while (rest) {
      let caption = "";
      if (rest.startsWith("-->")) {
        rest = rest.slice(3).trimStart();
        if (rest.startsWith("|")) {
          const end = rest.indexOf("|", 1);
          if (end < 0) return null;
          caption = label(rest.slice(1, end), 24) ?? "";
          if (!caption) return null;
          rest = rest.slice(end + 1).trimStart();
        }
      } else if (rest.startsWith("-- ")) {
        const end = rest.indexOf("-->", 3);
        if (end < 0) return null;
        caption = label(rest.slice(3, end), 24) ?? "";
        if (!caption) return null;
        rest = rest.slice(end + 3).trimStart();
      } else return null;
      const to = node();
      if (!to || links.length >= 36 || links.some((e) => e.from === from && e.to === to)) return null;
      links.push({ from, to, label: caption });
      from = to;
    }
  }
  if (!steps.size) return null;
  return {
    steps: [...steps.values()],
    links,
    horizontal: direction === "LR" || direction === "RL",
    reverse: direction === "RL" || direction === "BT",
  };
}

// Approximate text width without requiring a DOM, fonts or a measuring canvas.
function width(s: string) {
  return Array.from(s).reduce(
    (w, c) =>
      w +
      (/\p{M}/u.test(c) ? 0 : /[\silt.,:]/.test(c) ? 4 : /[a-z0-9]/.test(c) ? 8 : /[A-Z]/.test(c) ? 10 : 14),
    0,
  );
}

function wrap(s: string) {
  const lines: string[] = [];
  let line = "";
  for (const word of s.split(/\s+/)) {
    if (line && width(line + " " + word) > 135) {
      lines.push(line);
      line = "";
    }
    if (line) line += " ";
    for (const letter of word) {
      if (width(line + letter) > 135) {
        lines.push(line);
        line = "";
      }
      line += letter;
    }
  }
  return [...lines, line];
}

function box(step: Step) {
  const lines = wrap(step.text);
  const text = Math.max(...lines.map(width));
  const height = lines.length * 18;
  const circle = Math.ceil(Math.hypot(text, height)) + 24;
  const [w, h] =
    step.shape === "choice"
      ? [Math.max(120, text * 2 + 24), height * 2 + 36]
      : step.shape === "circle"
        ? [circle, circle]
        : [Math.max(96, text + 38), height + 26];
  return { step, lines, w, h, rank: 0, mid: 0, side: 0 };
}

// Rank steps by dependency, preserving declaration order within a rank.
// A cycle closes via an outside lane, never by drawing through another step.
function layout(graph: Graph) {
  const { steps, links, horizontal, reverse } = graph;
  const cells = new Map(steps.map((step) => [step, box(step)]));
  const order: Step[] = [];
  const active = new Set<Step>();
  const returns = new Set<Link>();
  function visit(step: Step) {
    if (order.includes(step)) return;
    active.add(step);
    for (const e of links)
      if (e.from === step) {
        if (active.has(e.to)) returns.add(e);
        else visit(e.to);
      }
    active.delete(step);
    order.push(step);
  }
  steps.forEach(visit);
  for (const step of order.reverse()) {
    for (const e of links)
      if (e.from === step && !returns.has(e)) {
        const to = cells.get(e.to)!;
        to.rank = Math.max(to.rank, cells.get(step)!.rank + 1);
      }
  }
  const nodes = [...cells.values()];
  const breadth = (n: (typeof nodes)[number]) => (horizontal ? n.h : n.w);
  const depth = (n: (typeof nodes)[number]) => (horizontal ? n.w : n.h);
  const slot = (e: Link) => (!e.label ? 12 : horizontal ? 28 : width(e.label) + 20);
  const ranks = Array.from({ length: Math.max(...nodes.map((n) => n.rank)) + 1 }, (_, rank) => {
    const row = nodes.filter((n) => n.rank === rank);
    const size = Math.max(...row.map(depth));
    const span = row.reduce((total, n) => total + breadth(n), 0) + 24 * (row.length - 1);
    const outgoing = links.filter(
      (e) => cells.get(e.from)!.rank === rank && cells.get(e.to)!.rank === rank + 1,
    );
    const needed = outgoing.reduce((total, e) => total + slot(e), 0);
    return { row, size, span, outgoing, needed, at: 0 };
  });
  const span = Math.max(...ranks.map((r) => Math.max(r.span, r.needed)));
  let main = 0;
  for (const [i, rank] of ranks.entries()) {
    rank.at = main;
    let side = (span - rank.span) / 2;
    for (const n of rank.row) {
      n.mid = main + rank.size / 2;
      n.side = side + breadth(n) / 2;
      side += breadth(n) + 24;
    }
    main += rank.size;
    if (i < ranks.length - 1) {
      const labels = rank.outgoing.filter((e) => e.label);
      main += labels.length ? (horizontal ? Math.max(...labels.map((e) => width(e.label))) + 48 : 70) : 46;
    }
  }
  // Branch labels stay on their own path, including long labels on narrow forks.
  const centre = (e: Link) => (cells.get(e.from)!.side + cells.get(e.to)!.side) / 2;
  const bend = new Map<Link, number>();
  for (const rank of ranks) {
    if (!rank.outgoing.some((e) => e.label)) continue;
    let left = 0,
      remaining = rank.needed;
    for (const e of rank.outgoing.sort((a, b) => centre(a) - centre(b))) {
      const half = slot(e) / 2;
      const pos = Math.max(left + half, Math.min(centre(e), span - remaining + half));
      bend.set(e, pos);
      left = pos + half;
      remaining -= half * 2;
    }
  }
  const pad = 28;
  const xy = (p: number, q: number) => {
    const m = pad + (reverse ? main - p : p);
    return horizontal ? { x: m, y: q + pad } : { x: q + pad, y: m };
  };
  const point = (p: number, q: number) => {
    const { x, y } = xy(p, q);
    return x + "," + y;
  };
  let across = span;
  const arrows = links.map((e) => {
    const from = cells.get(e.from)!;
    const to = cells.get(e.to)!;
    const a = from.mid + depth(from) / 2,
      b = to.mid - depth(to) / 2;
    const u = from.side,
      v = to.side;
    const tip = [point(b - 1, v), point(b - 9, v - 4), point(b - 9, v + 4)].join(" ");
    const w = width(e.label) + 16;
    if (to.rank === from.rank + 1) {
      const layer = ranks[from.rank]!;
      const mid = (layer.at + layer.size + ranks[to.rank]!.at) / 2;
      const q = bend.get(e) ?? centre(e);
      const path =
        "M" +
        point(a, u) +
        " Q" +
        point(mid, u) +
        " " +
        point(mid, q) +
        " Q" +
        point(mid, v) +
        " " +
        point(b - 6, v);
      return { e, path, tip, w, ...xy(mid, q) };
    }
    const layer = ranks[from.rank]!;
    const out = layer.at + layer.size + 15;
    const into = ranks[to.rank]!.at - 15;
    const lane = !e.label ? 24 : horizontal ? 36 : w + 22;
    const q = across + lane / 2 + 8;
    across += lane;
    const path =
      "M" +
      [point(a, u), point(out, u), point(out, q), point(into, q), point(into, v), point(b - 6, v)].join(" L");
    return { e, path, tip, w, ...xy((out + into) / 2, q) };
  });
  const w = (horizontal ? main : across) + pad * 2;
  const h = (horizontal ? across : main) + pad * 2;
  return { nodes, arrows, w, h, xy };
}

export function FlowPreview({ source }: { source: string }) {
  const diagram = useMemo(() => {
    const graph = parse(source);
    return graph ? layout(graph) : null;
  }, [source]);
  if (!diagram)
    return (
      <p className="p-4 text-sm text-fg2">
        {t("This diagram needs a different layout. Open Source to read it.")}
      </p>
    );
  const { w, h, nodes, arrows, xy } = diagram;
  return (
    <div
      role="region"
      aria-label={t("Flow diagram")}
      tabIndex={0}
      className="max-h-[28rem] min-w-0 max-w-full overflow-auto overscroll-contain rounded-md bg-bg"
    >
      <svg
        width={w}
        height={h}
        viewBox={"0 0 " + w + " " + h}
        aria-hidden="true"
        className="mx-auto block max-w-none"
        fontSize={14}
        textAnchor="middle"
      >
        {arrows.map(({ path, tip }, i) => (
          <g key={i} fill="var(--mute)">
            <path d={path} fill="none" stroke="var(--mute)" strokeWidth={1.5} strokeLinejoin="round" />
            <polygon points={tip} />
          </g>
        ))}
        {arrows.map(
          ({ e, w, x, y }, i) =>
            e.label && (
              <g key={i} transform={"translate(" + x + " " + y + ")"}>
                <rect x={-w / 2} y={-11} width={w} height={22} rx={6} fill="var(--bg)" />
                <text y={4} fill="var(--fg2)" fontSize={12}>
                  {e.label}
                </text>
              </g>
            ),
        )}
        {nodes.map(({ step, lines, w, h, mid, side }) => {
          const { x, y } = xy(mid, side);
          const choice = step.shape === "choice";
          const start = step.shape === "pill";
          const r = step.shape === "round" ? 12 : start || step.shape === "circle" ? h / 2 : 6;
          return (
            <g
              key={step.id}
              transform={"translate(" + x + " " + y + ")"}
              fill={choice || start ? "var(--accent-soft)" : "var(--surface)"}
              stroke={choice || start ? "var(--accent-text)" : "var(--line-strong)"}
            >
              {choice ? (
                <path d={"M0 " + -h / 2 + " L" + w / 2 + " 0 L0 " + h / 2 + " L" + -w / 2 + " 0Z"} />
              ) : (
                <rect width={w} height={h} x={-w / 2} y={-h / 2} rx={r} />
              )}
              <text fill="var(--fg)" stroke="none" fontWeight={500}>
                {lines.map((line, i) => (
                  <tspan key={i} x={0} y={5 + (i - (lines.length - 1) / 2) * 18}>
                    {line}
                  </tspan>
                ))}
              </text>
            </g>
          );
        })}
      </svg>
      <ul className="sr-only">
        {nodes.map(({ step }) => (
          <li key={step.id}>{step.text}</li>
        ))}
        {arrows.map(({ e }, i) => (
          <li key={i}>
            {e.label && e.label + " · "}
            {t("{from} goes to {to}", { from: e.from.text, to: e.to.text })}
          </li>
        ))}
      </ul>
    </div>
  );
}
